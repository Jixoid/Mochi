// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::ffi::c_void;


/// Mirrors `MnConfig` in `shim.cpp`.
#[repr(C)]
pub(crate) struct MnConfig {
	pub cell_size: f32,
	pub cell_height: f32,
	pub agent_height: f32,
	pub agent_radius: f32,
	pub agent_max_climb: f32,
	pub agent_max_slope_deg: f32,
	pub region_min_size: f32,
	pub region_merge_size: f32,
	pub edge_max_len: f32,
	pub edge_max_error: f32,
	pub detail_sample_dist: f32,
	pub detail_sample_max_error: f32,
	pub verts_per_poly: i32,
	pub tile_size: i32,
	pub bmin: [f32; 3],
	pub bmax: [f32; 3],
}

/// Mirrors `MnAgentParams` in `shim.cpp`.
#[repr(C)]
pub(crate) struct MnAgentParams {
	pub radius: f32,
	pub height: f32,
	pub max_acceleration: f32,
	pub max_speed: f32,
	pub separation_weight: f32,
	pub avoidance_quality: i32,
}

/// Mirrors `MnAgentState` in `shim.cpp`.
#[repr(C)]
#[derive(Default)]
pub(crate) struct MnAgentState {
	pub position: [f32; 3],
	pub velocity: [f32; 3],
	pub target: [f32; 3],
	pub has_target: i32,
	pub target_failed: i32,
	pub partial: i32,
	pub on_mesh: i32,
	pub on_link: i32,
}

/// Mirrors `MnObstacle` in `shim.cpp`.
#[repr(C)]
#[derive(Copy, Clone, Debug)]
pub(crate) struct MnObstacle {
	pub kind: i32,
	pub center: [f32; 3],
	pub half: [f32; 3],
	pub yaw: f32,
}

/// Mirrors `MnLink` in `shim.cpp`.
#[repr(C)]
#[derive(Copy, Clone, Debug)]
pub(crate) struct MnLink {
	pub start: [f32; 3],
	pub end: [f32; 3],
	pub radius: f32,
	pub bidirectional: i32,
}

unsafe extern "C" {
	pub(crate) fn mn_free(data: *mut u8);

	pub(crate) fn mn_build_tile(
		config: *const MnConfig,
		verts: *const f32,
		nverts: i32,
		tris: *const i32,
		ntris: i32,
		obstacles: *const MnObstacle,
		nobstacles: i32,
		links: *const MnLink,
		nlinks: i32,
		tx: i32,
		ty: i32,
		out_data: *mut *mut u8,
		out_size: *mut i32,
	) -> i32;

	pub(crate) fn mn_navmesh_create(orig: *const f32, tile_width: f32, tile_height: f32, max_tiles: i32, max_polys: i32) -> *mut c_void;
	pub(crate) fn mn_navmesh_destroy(nav: *mut c_void);
	pub(crate) fn mn_navmesh_add_tile(nav: *mut c_void, data: *const u8, size: i32) -> i32;
	pub(crate) fn mn_navmesh_replace_tile(nav: *mut c_void, tx: i32, ty: i32, data: *const u8, size: i32) -> i32;
	pub(crate) fn mn_navmesh_links(nav: *const c_void, out: *mut f32, max_floats: i32) -> i32;
	pub(crate) fn mn_navmesh_edges(nav: *const c_void, out: *mut f32, max_floats: i32) -> i32;
	pub(crate) fn mn_navmesh_poly_count(nav: *const c_void) -> i32;

	pub(crate) fn mn_query_create(nav: *mut c_void, max_nodes: i32) -> *mut c_void;
	pub(crate) fn mn_query_destroy(query: *mut c_void);
	pub(crate) fn mn_query_set_area_cost(query: *mut c_void, area: i32, cost: f32);
	pub(crate) fn mn_closest_point(query: *mut c_void, pos: *const f32, ext: *const f32, out: *mut f32) -> i32;
	pub(crate) fn mn_find_path(
		query: *mut c_void,
		start: *const f32,
		end: *const f32,
		ext: *const f32,
		out: *mut f32,
		max_points: i32,
		out_partial: *mut i32,
	) -> i32;
	pub(crate) fn mn_raycast(query: *mut c_void, start: *const f32, end: *const f32, ext: *const f32, out_hit: *mut f32, out_normal: *mut f32) -> i32;
	pub(crate) fn mn_random_point(query: *mut c_void, seed: u32, out: *mut f32) -> i32;

	pub(crate) fn mn_crowd_create(nav: *mut c_void, max_agents: i32, max_agent_radius: f32) -> *mut c_void;
	pub(crate) fn mn_crowd_destroy(crowd: *mut c_void);
	pub(crate) fn mn_crowd_add_agent(crowd: *mut c_void, pos: *const f32, params: *const MnAgentParams) -> i32;
	pub(crate) fn mn_crowd_remove_agent(crowd: *mut c_void, idx: i32);
	pub(crate) fn mn_crowd_update_params(crowd: *mut c_void, idx: i32, params: *const MnAgentParams);
	pub(crate) fn mn_crowd_set_target(crowd: *mut c_void, idx: i32, pos: *const f32) -> i32;
	pub(crate) fn mn_crowd_reset_target(crowd: *mut c_void, idx: i32);
	pub(crate) fn mn_crowd_update(crowd: *mut c_void, dt: f32);
	pub(crate) fn mn_crowd_agent_state(crowd: *mut c_void, idx: i32, out: *mut MnAgentState) -> i32;
}
