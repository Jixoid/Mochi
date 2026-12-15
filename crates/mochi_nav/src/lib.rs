// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın

//! Navigation meshes: baking (Recast) and queries (Detour), over the vendored recastnavigation 1.6.0.


mod ffi;
mod scene;

use std::fmt;
use mochi_except::*;
pub use mochi_files::mnav::{NavGeometrySource, NavMeshData, NavSettings, NavTile};
use mochi_math::Vec3;
pub use scene::gather_scene_geometry;


/// Maximum corners returned by [`NavMesh::find_path`].
pub const MAX_PATH_POINTS: usize = 256;
const QUERY_MAX_NODES: i32 = 4096;
/// Default search box half extents when snapping positions onto the navmesh.
pub const DEFAULT_SEARCH_EXTENTS: Vec3<f32> = Vec3 { x: 2.0, y: 4.0, z: 2.0 };


#[derive(Debug, Clone, PartialEq)]
pub enum NavError {
	NoGeometry,
	TileBuild { x: i32, y: i32, code: i32 },
	Init,
	Format(String),
}

impl fmt::Display for NavError {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		match self {
			Self::NoGeometry => write!(f, "no walkable input geometry"),
			Self::TileBuild { x, y, code } => write!(f, "building navmesh tile ({x}, {y}) failed (code {code})"),
			Self::Init => write!(f, "could not initialize the Detour navmesh"),
			Self::Format(e) => write!(f, "{e}"),
		}
	}
}

impl std::error::Error for NavError {}


/// Triangle soup in world space, the input of a bake.
#[derive(Clone, Debug, Default)]
pub struct NavGeometry {
	pub vertices: Vec<[f32; 3]>,
	pub triangles: Vec<[u32; 3]>,
}

impl NavGeometry {
	pub fn is_empty(&self) -> bool {
		self.triangles.is_empty()
	}

	/// Appends triangles whose indices refer to `vertices`, after mapping each vertex through `transform`.
	pub fn append(&mut self, vertices: impl IntoIterator<Item = [f32; 3]>, triangles: impl IntoIterator<Item = [u32; 3]>) {
		let base = self.vertices.len() as u32;
		self.vertices.extend(vertices);
		self.triangles.extend(triangles.into_iter().map(|t| t.map(|i| i + base)));
	}

	/// Adds an axis-aligned-in-local-space box given its 8 world-space corners (ordered as in [`box_corners`]).
	pub fn append_box(&mut self, corners: [[f32; 3]; 8]) {
		const FACES: [[u32; 3]; 12] = [
			[0, 2, 1],
			[0, 3, 2],
			[4, 5, 6],
			[4, 6, 7],
			[0, 1, 5],
			[0, 5, 4],
			[2, 3, 7],
			[2, 7, 6],
			[1, 2, 6],
			[1, 6, 5],
			[0, 4, 7],
			[0, 7, 3],
		];
		self.append(corners, FACES);
	}

	fn bounds(&self) -> Option<([f32; 3], [f32; 3])> {
		let mut it = self.triangles.iter().flatten().map(|&i| self.vertices[i as usize]);
		let first = it.next()?;
		let (mut min, mut max) = (first, first);
		for v in it {
			for k in 0..3 {
				min[k] = min[k].min(v[k]);
				max[k] = max[k].max(v[k]);
			}
		}
		Some((min, max))
	}
}

/// Corners of a box with the given half extents, ordered bottom (-y) ring then top ring, for [`NavGeometry::append_box`].
pub fn box_corners(half: [f32; 3]) -> [[f32; 3]; 8] {
	let [x, y, z] = half;
	[
		[-x, -y, -z],
		[x, -y, -z],
		[x, -y, z],
		[-x, -y, z],
		[-x, y, -z],
		[x, y, -z],
		[x, y, z],
		[-x, y, z],
	]
}


/// Bakes a tiled navmesh from world-space triangles.
pub fn bake(geometry: &NavGeometry, settings: &NavSettings) -> Result<NavMeshData, NavError> {
	let (min, max) = geometry.bounds().ok_or(NavError::NoGeometry)?;
	let tile_size = settings.tile_size.clamp(16, 1024);
	let tile_world = tile_size as f32 * settings.cell_size;
	let tiles_x = (((max[0] - min[0]) / tile_world).ceil() as i32).max(1);
	let tiles_z = (((max[2] - min[2]) / tile_world).ceil() as i32).max(1);

	let tile_bits = ((tiles_x * tiles_z) as u32).next_power_of_two().trailing_zeros().min(14);
	let poly_bits = 22 - tile_bits;

	let config = ffi::MnConfig {
		cell_size: settings.cell_size.max(0.01),
		cell_height: settings.cell_height.max(0.01),
		agent_height: settings.agent_height,
		agent_radius: settings.agent_radius,
		agent_max_climb: settings.agent_max_climb,
		agent_max_slope_deg: settings.agent_max_slope_deg,
		region_min_size: settings.region_min_size,
		region_merge_size: settings.region_merge_size,
		edge_max_len: settings.edge_max_len,
		edge_max_error: settings.edge_max_error,
		detail_sample_dist: settings.detail_sample_dist,
		detail_sample_max_error: settings.detail_sample_max_error,
		verts_per_poly: 6,
		tile_size: tile_size as i32,
		bmin: min,
		bmax: max,
	};
	let verts: Vec<f32> = geometry.vertices.iter().flatten().copied().collect();
	let tris: Vec<i32> = geometry.triangles.iter().flatten().map(|&i| i as i32).collect();

	let mut tiles = Vec::new();
	for y in 0..tiles_z {
		for x in 0..tiles_x {
			let mut data = std::ptr::null_mut();
			let mut size = 0;
			let code = unsafe {
				ffi::mn_build_tile(
					&config,
					verts.as_ptr(),
					geometry.vertices.len() as i32,
					tris.as_ptr(),
					geometry.triangles.len() as i32,
					x,
					y,
					&mut data,
					&mut size,
				)
			};
			match code {
				1 => {
					let bytes = unsafe { std::slice::from_raw_parts(data, size as usize) }.to_vec();
					unsafe { ffi::mn_free(data) };
					tiles.push(NavTile { x, y, data: bytes });
				}
				0 => {}
				code => return Err(NavError::TileBuild { x, y, code }),
			}
		}
	}

	Ok(NavMeshData {
		settings: settings.clone(),
		origin: min,
		tile_world_size: tile_world,
		max_tiles: 1 << tile_bits,
		max_polys_per_tile: 1 << poly_bits,
		tiles,
	})
}


/// Result of [`NavMesh::find_path`].
#[derive(Clone, Debug, PartialEq)]
pub struct NavPath {
	/// Corners from the (snapped) start to the (snapped) end.
	pub points: Vec<Vec3<f32>>,
	/// The goal was unreachable; the path ends at the closest reachable point.
	pub partial: bool,
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct NavRayHit {
	pub position: Vec3<f32>,
	pub normal: Vec3<f32>,
}


/// A loaded navmesh with its query object.
pub struct NavMesh {
	nav: *mut std::ffi::c_void,
	query: *mut std::ffi::c_void,
	extents: Vec3<f32>,
	poly_count: usize,
}

// Detour objects have no thread affinity; queries need `&mut self`, so shared access is read-only.
unsafe impl Send for NavMesh {}
unsafe impl Sync for NavMesh {}

impl NavMesh {
	pub fn from_data(data: &NavMeshData) -> Result<Self, NavError> {
		let nav = unsafe {
			ffi::mn_navmesh_create(
				data.origin.as_ptr(),
				data.tile_world_size,
				data.tile_world_size,
				data.max_tiles as i32,
				data.max_polys_per_tile as i32,
			)
		};
		if nav.is_null() {
			return Err(NavError::Init);
		}
		for tile in &data.tiles {
			if unsafe { ffi::mn_navmesh_add_tile(nav, tile.data.as_ptr(), tile.data.len() as i32) } == 0 {
				mochi_warn!("Navmesh tile ({}, {}) could not be added", tile.x, tile.y);
			}
		}
		let query = unsafe { ffi::mn_query_create(nav, QUERY_MAX_NODES) };
		if query.is_null() {
			unsafe { ffi::mn_navmesh_destroy(nav) };
			return Err(NavError::Init);
		}
		let poly_count = unsafe { ffi::mn_navmesh_poly_count(nav) }.max(0) as usize;
		Ok(Self {
			nav,
			query,
			extents: DEFAULT_SEARCH_EXTENTS,
			poly_count,
		})
	}

	pub fn from_bytes(bytes: &[u8]) -> Result<Self, NavError> {
		let data = NavMeshData::from_bytes(bytes).map_err(|e| NavError::Format(e.to_string()))?;
		Self::from_data(&data)
	}

	pub fn poly_count(&self) -> usize {
		self.poly_count
	}

	/// Half extents of the box searched when snapping query points onto the mesh.
	pub fn set_search_extents(&mut self, extents: Vec3<f32>) {
		self.extents = extents;
	}

	/// Relative traversal cost of an area id (0 is the default walkable area).
	pub fn set_area_cost(&mut self, area: u8, cost: f32) {
		unsafe { ffi::mn_query_set_area_cost(self.query, area as i32, cost.max(0.0)) };
	}

	pub fn closest_point(&mut self, position: Vec3<f32>) -> Option<Vec3<f32>> {
		let mut out = [0.0f32; 3];
		let ok = unsafe { ffi::mn_closest_point(self.query, v(position).as_ptr(), v(self.extents).as_ptr(), out.as_mut_ptr()) };
		(ok == 1).then(|| vec3(out))
	}

	pub fn find_path(&mut self, start: Vec3<f32>, end: Vec3<f32>) -> Option<NavPath> {
		let mut out = vec![0.0f32; MAX_PATH_POINTS * 3];
		let mut partial = 0;
		let n = unsafe {
			ffi::mn_find_path(
				self.query,
				v(start).as_ptr(),
				v(end).as_ptr(),
				v(self.extents).as_ptr(),
				out.as_mut_ptr(),
				MAX_PATH_POINTS as i32,
				&mut partial,
			)
		};
		(n > 0).then(|| NavPath {
			points: out.as_chunks::<3>().0.iter().take(n as usize).map(|&c| vec3(c)).collect(),
			partial: partial != 0,
		})
	}

	/// Walks along the navmesh surface from `start` towards `end`; `Some` if an edge of the mesh blocks the way.
	pub fn raycast(&mut self, start: Vec3<f32>, end: Vec3<f32>) -> Option<NavRayHit> {
		let (mut hit, mut normal) = ([0.0f32; 3], [0.0f32; 3]);
		let r = unsafe {
			ffi::mn_raycast(
				self.query,
				v(start).as_ptr(),
				v(end).as_ptr(),
				v(self.extents).as_ptr(),
				hit.as_mut_ptr(),
				normal.as_mut_ptr(),
			)
		};
		(r == 1).then(|| NavRayHit {
			position: vec3(hit),
			normal: vec3(normal),
		})
	}

	/// Area-weighted random point on the mesh; the same seed gives the same point.
	pub fn random_point(&mut self, seed: u32) -> Option<Vec3<f32>> {
		let mut out = [0.0f32; 3];
		(unsafe { ffi::mn_random_point(self.query, seed, out.as_mut_ptr()) } == 1).then(|| vec3(out))
	}

	/// Polygon outlines as line segments, for debug drawing.
	pub fn edges(&self) -> Vec<[Vec3<f32>; 2]> {
		let needed = unsafe { ffi::mn_navmesh_edges(self.nav, std::ptr::null_mut(), 0) }.max(0) as usize;
		let mut buf = vec![0.0f32; needed];
		unsafe { ffi::mn_navmesh_edges(self.nav, buf.as_mut_ptr(), needed as i32) };
		buf.as_chunks::<6>()
			.0
			.iter()
			.map(|c| [Vec3::new(c[0], c[1], c[2]), Vec3::new(c[3], c[4], c[5])])
			.collect()
	}
}

impl Drop for NavMesh {
	fn drop(&mut self) {
		unsafe {
			ffi::mn_query_destroy(self.query);
			ffi::mn_navmesh_destroy(self.nav);
		}
	}
}

fn v(p: Vec3<f32>) -> [f32; 3] {
	[p.x, p.y, p.z]
}

fn vec3(a: [f32; 3]) -> Vec3<f32> {
	Vec3::new(a[0], a[1], a[2])
}
