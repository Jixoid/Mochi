// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın

// Plain C surface over Recast/Detour for mochi_nav. Only POD types cross the boundary.

#include <cmath>
#include <cstring>
#include <vector>

#include "Recast.h"
#include "DetourCommon.h"
#include "DetourNavMesh.h"
#include "DetourNavMeshBuilder.h"
#include "DetourNavMeshQuery.h"


namespace {

const unsigned short WALK_FLAG = 0x01;
const int MAX_PATH_POLYS = 512;

struct Query {
	dtNavMesh* nav;
	dtNavMeshQuery* query;
	dtQueryFilter filter;
};

unsigned int g_rng = 0x9e3779b9u;

float frand() {
	g_rng ^= g_rng << 13;
	g_rng ^= g_rng >> 17;
	g_rng ^= g_rng << 5;
	return (g_rng & 0xffffff) / float(0x1000000);
}

bool tri_overlaps(const float* verts, const int* tri, const float* bmin, const float* bmax) {
	float tmin[2] = {verts[tri[0] * 3], verts[tri[0] * 3 + 2]};
	float tmax[2] = {tmin[0], tmin[1]};
	for (int k = 1; k < 3; ++k) {
		const float* v = &verts[tri[k] * 3];
		tmin[0] = std::fmin(tmin[0], v[0]);
		tmin[1] = std::fmin(tmin[1], v[2]);
		tmax[0] = std::fmax(tmax[0], v[0]);
		tmax[1] = std::fmax(tmax[1], v[2]);
	}
	return tmax[0] >= bmin[0] && tmin[0] <= bmax[0] && tmax[1] >= bmin[2] && tmin[1] <= bmax[2];
}

}  // namespace


extern "C" {

struct MnConfig {
	float cell_size;
	float cell_height;
	float agent_height;
	float agent_radius;
	float agent_max_climb;
	float agent_max_slope_deg;
	float region_min_size;
	float region_merge_size;
	float edge_max_len;
	float edge_max_error;
	float detail_sample_dist;
	float detail_sample_max_error;
	int verts_per_poly;
	int tile_size;
	float bmin[3];
	float bmax[3];
};

void mn_free(unsigned char* data) {
	dtFree(data);
}

/// Builds Detour tile data for tile (tx, ty). Returns 1 with data, 0 for an empty tile, < 0 on failure.
int mn_build_tile(const MnConfig* c, const float* verts, int nverts, const int* tris, int ntris, int tx, int ty,
                  unsigned char** out_data, int* out_size) {
	*out_data = nullptr;
	*out_size = 0;

	rcConfig cfg;
	std::memset(&cfg, 0, sizeof(cfg));
	cfg.cs = c->cell_size;
	cfg.ch = c->cell_height;
	cfg.walkableSlopeAngle = c->agent_max_slope_deg;
	cfg.walkableHeight = (int)std::ceil(c->agent_height / cfg.ch);
	cfg.walkableClimb = (int)std::floor(c->agent_max_climb / cfg.ch);
	cfg.walkableRadius = (int)std::ceil(c->agent_radius / cfg.cs);
	cfg.maxEdgeLen = (int)(c->edge_max_len / cfg.cs);
	cfg.maxSimplificationError = c->edge_max_error;
	cfg.minRegionArea = (int)rcSqr(c->region_min_size);
	cfg.mergeRegionArea = (int)rcSqr(c->region_merge_size);
	cfg.maxVertsPerPoly = c->verts_per_poly;
	cfg.tileSize = c->tile_size;
	cfg.borderSize = cfg.walkableRadius + 3;
	cfg.width = cfg.tileSize + cfg.borderSize * 2;
	cfg.height = cfg.tileSize + cfg.borderSize * 2;
	cfg.detailSampleDist = c->detail_sample_dist < 0.9f ? 0 : cfg.cs * c->detail_sample_dist;
	cfg.detailSampleMaxError = cfg.ch * c->detail_sample_max_error;

	const float tcs = cfg.tileSize * cfg.cs;
	cfg.bmin[0] = c->bmin[0] + tx * tcs;
	cfg.bmin[1] = c->bmin[1];
	cfg.bmin[2] = c->bmin[2] + ty * tcs;
	cfg.bmax[0] = c->bmin[0] + (tx + 1) * tcs;
	cfg.bmax[1] = c->bmax[1];
	cfg.bmax[2] = c->bmin[2] + (ty + 1) * tcs;
	cfg.bmin[0] -= cfg.borderSize * cfg.cs;
	cfg.bmin[2] -= cfg.borderSize * cfg.cs;
	cfg.bmax[0] += cfg.borderSize * cfg.cs;
	cfg.bmax[2] += cfg.borderSize * cfg.cs;

	std::vector<int> sub;
	for (int i = 0; i < ntris; ++i) {
		if (tri_overlaps(verts, &tris[i * 3], cfg.bmin, cfg.bmax)) {
			sub.insert(sub.end(), &tris[i * 3], &tris[i * 3] + 3);
		}
	}
	const int nsub = (int)sub.size() / 3;
	if (nsub == 0) {
		return 0;
	}

	rcContext ctx(false);
	int result = -1;
	rcHeightfield* solid = rcAllocHeightfield();
	rcCompactHeightfield* chf = nullptr;
	rcContourSet* cset = nullptr;
	rcPolyMesh* pmesh = nullptr;
	rcPolyMeshDetail* dmesh = nullptr;
	std::vector<unsigned char> areas(nsub, 0);

	do {
		if (!solid || !rcCreateHeightfield(&ctx, *solid, cfg.width, cfg.height, cfg.bmin, cfg.bmax, cfg.cs, cfg.ch)) {
			result = -2;
			break;
		}
		rcMarkWalkableTriangles(&ctx, cfg.walkableSlopeAngle, verts, nverts, sub.data(), nsub, areas.data());
		if (!rcRasterizeTriangles(&ctx, verts, nverts, sub.data(), areas.data(), nsub, *solid, cfg.walkableClimb)) {
			result = -3;
			break;
		}
		rcFilterLowHangingWalkableObstacles(&ctx, cfg.walkableClimb, *solid);
		rcFilterLedgeSpans(&ctx, cfg.walkableHeight, cfg.walkableClimb, *solid);
		rcFilterWalkableLowHeightSpans(&ctx, cfg.walkableHeight, *solid);

		chf = rcAllocCompactHeightfield();
		if (!chf || !rcBuildCompactHeightfield(&ctx, cfg.walkableHeight, cfg.walkableClimb, *solid, *chf)) {
			result = -4;
			break;
		}
		rcFreeHeightField(solid);
		solid = nullptr;
		if (!rcErodeWalkableArea(&ctx, cfg.walkableRadius, *chf) || !rcBuildDistanceField(&ctx, *chf) ||
		    !rcBuildRegions(&ctx, *chf, cfg.borderSize, cfg.minRegionArea, cfg.mergeRegionArea)) {
			result = -5;
			break;
		}

		cset = rcAllocContourSet();
		if (!cset || !rcBuildContours(&ctx, *chf, cfg.maxSimplificationError, cfg.maxEdgeLen, *cset)) {
			result = -6;
			break;
		}
		if (cset->nconts == 0) {
			result = 0;
			break;
		}

		pmesh = rcAllocPolyMesh();
		dmesh = rcAllocPolyMeshDetail();
		if (!pmesh || !rcBuildPolyMesh(&ctx, *cset, cfg.maxVertsPerPoly, *pmesh) || !dmesh ||
		    !rcBuildPolyMeshDetail(&ctx, *pmesh, *chf, cfg.detailSampleDist, cfg.detailSampleMaxError, *dmesh)) {
			result = -7;
			break;
		}
		if (pmesh->nverts >= 0xffff || pmesh->npolys == 0) {
			result = pmesh->npolys == 0 ? 0 : -8;
			break;
		}

		for (int i = 0; i < pmesh->npolys; ++i) {
			if (pmesh->areas[i] == RC_WALKABLE_AREA) {
				pmesh->areas[i] = 0;
			}
			pmesh->flags[i] = WALK_FLAG;
		}

		dtNavMeshCreateParams params;
		std::memset(&params, 0, sizeof(params));
		params.verts = pmesh->verts;
		params.vertCount = pmesh->nverts;
		params.polys = pmesh->polys;
		params.polyAreas = pmesh->areas;
		params.polyFlags = pmesh->flags;
		params.polyCount = pmesh->npolys;
		params.nvp = pmesh->nvp;
		params.detailMeshes = dmesh->meshes;
		params.detailVerts = dmesh->verts;
		params.detailVertsCount = dmesh->nverts;
		params.detailTris = dmesh->tris;
		params.detailTriCount = dmesh->ntris;
		params.walkableHeight = c->agent_height;
		params.walkableRadius = c->agent_radius;
		params.walkableClimb = c->agent_max_climb;
		params.tileX = tx;
		params.tileY = ty;
		params.tileLayer = 0;
		rcVcopy(params.bmin, pmesh->bmin);
		rcVcopy(params.bmax, pmesh->bmax);
		params.cs = cfg.cs;
		params.ch = cfg.ch;
		params.buildBvTree = true;

		if (!dtCreateNavMeshData(&params, out_data, out_size)) {
			result = -9;
			break;
		}
		result = 1;
	} while (false);

	rcFreeHeightField(solid);
	rcFreeCompactHeightfield(chf);
	rcFreeContourSet(cset);
	rcFreePolyMesh(pmesh);
	rcFreePolyMeshDetail(dmesh);
	return result;
}


void* mn_navmesh_create(const float* orig, float tile_width, float tile_height, int max_tiles, int max_polys) {
	dtNavMesh* nav = dtAllocNavMesh();
	if (!nav) {
		return nullptr;
	}
	dtNavMeshParams params;
	std::memset(&params, 0, sizeof(params));
	rcVcopy(params.orig, orig);
	params.tileWidth = tile_width;
	params.tileHeight = tile_height;
	params.maxTiles = max_tiles;
	params.maxPolys = max_polys;
	if (dtStatusFailed(nav->init(&params))) {
		dtFreeNavMesh(nav);
		return nullptr;
	}
	return nav;
}

void mn_navmesh_destroy(void* nav) {
	dtFreeNavMesh(static_cast<dtNavMesh*>(nav));
}

/// Copies `data` into Detour-owned memory and adds it as a tile.
int mn_navmesh_add_tile(void* nav, const unsigned char* data, int size) {
	unsigned char* copy = static_cast<unsigned char*>(dtAlloc(size, DT_ALLOC_PERM));
	if (!copy) {
		return 0;
	}
	std::memcpy(copy, data, size);
	if (dtStatusFailed(static_cast<dtNavMesh*>(nav)->addTile(copy, size, DT_TILE_FREE_DATA, 0, nullptr))) {
		dtFree(copy);
		return 0;
	}
	return 1;
}

/// Writes polygon edges as segments (6 floats each). Returns the float count needed; writes at most `max_floats`.
int mn_navmesh_edges(const void* navp, float* out, int max_floats) {
	const dtNavMesh* nav = static_cast<const dtNavMesh*>(navp);
	int n = 0;
	for (int t = 0; t < nav->getMaxTiles(); ++t) {
		const dtMeshTile* tile = nav->getTile(t);
		if (!tile || !tile->header) {
			continue;
		}
		for (int p = 0; p < tile->header->polyCount; ++p) {
			const dtPoly& poly = tile->polys[p];
			if (poly.getType() == DT_POLYTYPE_OFFMESH_CONNECTION) {
				continue;
			}
			for (int j = 0; j < poly.vertCount; ++j) {
				const float* a = &tile->verts[poly.verts[j] * 3];
				const float* b = &tile->verts[poly.verts[(j + 1) % poly.vertCount] * 3];
				if (out && n + 6 <= max_floats) {
					std::memcpy(out + n, a, sizeof(float) * 3);
					std::memcpy(out + n + 3, b, sizeof(float) * 3);
				}
				n += 6;
			}
		}
	}
	return n;
}

int mn_navmesh_poly_count(const void* navp) {
	const dtNavMesh* nav = static_cast<const dtNavMesh*>(navp);
	int n = 0;
	for (int t = 0; t < nav->getMaxTiles(); ++t) {
		const dtMeshTile* tile = nav->getTile(t);
		if (tile && tile->header) {
			n += tile->header->polyCount;
		}
	}
	return n;
}


void* mn_query_create(void* nav, int max_nodes) {
	Query* q = new Query();
	q->nav = static_cast<dtNavMesh*>(nav);
	q->query = dtAllocNavMeshQuery();
	if (!q->query || dtStatusFailed(q->query->init(q->nav, max_nodes))) {
		dtFreeNavMeshQuery(q->query);
		delete q;
		return nullptr;
	}
	q->filter.setIncludeFlags(0xffff);
	q->filter.setExcludeFlags(0);
	return q;
}

void mn_query_destroy(void* qp) {
	Query* q = static_cast<Query*>(qp);
	if (q) {
		dtFreeNavMeshQuery(q->query);
		delete q;
	}
}

void mn_query_set_area_cost(void* qp, int area, float cost) {
	if (area >= 0 && area < DT_MAX_AREAS) {
		static_cast<Query*>(qp)->filter.setAreaCost(area, cost);
	}
}

/// Nearest point on the navmesh within `ext` (half extents). Returns 1 if found.
int mn_closest_point(void* qp, const float* pos, const float* ext, float* out) {
	Query* q = static_cast<Query*>(qp);
	dtPolyRef ref = 0;
	if (dtStatusFailed(q->query->findNearestPoly(pos, ext, &q->filter, &ref, out)) || !ref) {
		return 0;
	}
	return 1;
}

/// Straight path corners into `out` (3 floats each). Returns the corner count, or < 0 if no path exists.
/// `out_partial` is set when the end was unreachable and the path stops at the closest reachable point.
int mn_find_path(void* qp, const float* start, const float* end, const float* ext, float* out, int max_points, int* out_partial) {
	Query* q = static_cast<Query*>(qp);
	*out_partial = 0;
	dtPolyRef start_ref = 0, end_ref = 0;
	float spos[3], epos[3];
	if (dtStatusFailed(q->query->findNearestPoly(start, ext, &q->filter, &start_ref, spos)) || !start_ref) {
		return -1;
	}
	if (dtStatusFailed(q->query->findNearestPoly(end, ext, &q->filter, &end_ref, epos)) || !end_ref) {
		return -2;
	}

	dtPolyRef polys[MAX_PATH_POLYS];
	int npolys = 0;
	dtStatus st = q->query->findPath(start_ref, end_ref, spos, epos, &q->filter, polys, &npolys, MAX_PATH_POLYS);
	if (dtStatusFailed(st) || npolys == 0) {
		return -3;
	}
	if (polys[npolys - 1] != end_ref || dtStatusDetail(st, DT_PARTIAL_RESULT)) {
		*out_partial = 1;
		float closest[3];
		if (dtStatusSucceed(q->query->closestPointOnPoly(polys[npolys - 1], epos, closest, nullptr))) {
			dtVcopy(epos, closest);
		}
	}

	std::vector<unsigned char> flags(max_points);
	std::vector<dtPolyRef> refs(max_points);
	int count = 0;
	if (dtStatusFailed(q->query->findStraightPath(spos, epos, polys, npolys, out, flags.data(), refs.data(), &count, max_points, 0))) {
		return -4;
	}
	return count;
}

/// Walks the navmesh surface from `start` towards `end`. Returns 1 if a wall blocks the way (hit point and wall
/// normal written), 0 if `end` is reachable in a straight line, < 0 on failure.
int mn_raycast(void* qp, const float* start, const float* end, const float* ext, float* out_hit, float* out_normal) {
	Query* q = static_cast<Query*>(qp);
	dtPolyRef ref = 0;
	float spos[3];
	if (dtStatusFailed(q->query->findNearestPoly(start, ext, &q->filter, &ref, spos)) || !ref) {
		return -1;
	}
	float t = 0.0f;
	dtPolyRef path[MAX_PATH_POLYS];
	int npath = 0;
	if (dtStatusFailed(q->query->raycast(ref, spos, end, &q->filter, &t, out_normal, path, &npath, MAX_PATH_POLYS))) {
		return -2;
	}
	if (t > 1.0f) {
		dtVcopy(out_hit, end);
		return 0;
	}
	dtVlerp(out_hit, spos, end, t);
	return 1;
}

/// Uniformly random point on the navmesh (area-weighted). Returns 1 on success.
int mn_random_point(void* qp, unsigned int seed, float* out) {
	Query* q = static_cast<Query*>(qp);
	g_rng = seed ? seed : 0x9e3779b9u;
	dtPolyRef ref = 0;
	return dtStatusSucceed(q->query->findRandomPoint(&q->filter, frand, &ref, out)) && ref ? 1 : 0;
}

}  // extern "C"
