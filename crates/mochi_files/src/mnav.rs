// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::fmt;
use serde::{Deserialize, Serialize};
use crate::{MAGIC, MNAV_MAGIC};


const FORMAT_VERSION: u16 = 2;
const HEADER_LEN: usize = 34;


/// Which scene geometry the navmesh is baked from.
#[derive(mochi_reflect::Reflect, Serialize, Deserialize, Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum NavGeometrySource {
	/// Static mesh renderers.
	Meshes,
	/// Static colliders.
	Colliders,
	#[default]
	Both,
}

/// Navmesh bake settings (Recast). Distances in meters, slope in degrees.
#[derive(mochi_reflect::Reflect, Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(default)]
pub struct NavSettings {
	pub agent_radius: f32,
	pub agent_height: f32,
	/// Highest ledge an agent can step up.
	pub agent_max_climb: f32,
	pub agent_max_slope_deg: f32,
	/// Horizontal voxel size; smaller is more precise and slower to bake.
	pub cell_size: f32,
	pub cell_height: f32,
	/// Tile edge length in cells.
	pub tile_size: u32,
	/// Regions smaller than this (in cells, per side) are dropped.
	pub region_min_size: f32,
	pub region_merge_size: f32,
	pub edge_max_len: f32,
	pub edge_max_error: f32,
	/// In cells; 0 disables the height detail mesh.
	pub detail_sample_dist: f32,
	pub detail_sample_max_error: f32,
	pub source: NavGeometrySource,
	/// Keep the input geometry in the `.mnav` so tiles can be rebuilt at runtime (moving `NavObstacle`s).
	/// Turned on automatically when the scene contains obstacles.
	pub runtime_rebuild: bool,
}

impl Default for NavSettings {
	fn default() -> Self {
		Self {
			agent_radius: 0.4,
			agent_height: 1.8,
			agent_max_climb: 0.4,
			agent_max_slope_deg: 45.0,
			cell_size: 0.2,
			cell_height: 0.2,
			tile_size: 64,
			region_min_size: 8.0,
			region_merge_size: 20.0,
			edge_max_len: 12.0,
			edge_max_error: 1.3,
			detail_sample_dist: 6.0,
			detail_sample_max_error: 1.0,
			source: NavGeometrySource::Both,
			runtime_rebuild: false,
		}
	}
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct NavTile {
	pub x: i32,
	pub y: i32,
	/// Detour tile data.
	pub data: Vec<u8>,
}

/// Off-mesh connection (jump, drop, ladder) between two points on the navmesh, in world space.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq)]
pub struct NavLink {
	pub start: [f32; 3],
	pub end: [f32; 3],
	/// How far from `start`/`end` the link snaps onto the mesh.
	pub radius: f32,
	pub bidirectional: bool,
}

/// World-space triangles kept for runtime tile rebuilds.
#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
pub struct NavSourceGeometry {
	pub vertices: Vec<[f32; 3]>,
	pub triangles: Vec<[u32; 3]>,
}

/// A baked, tiled navmesh (`.mnav`).
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct NavMeshData {
	pub settings: NavSettings,
	pub origin: [f32; 3],
	pub bounds_max: [f32; 3],
	pub tiles_x: i32,
	pub tiles_z: i32,
	pub links: Vec<NavLink>,
	/// Present when `settings.runtime_rebuild` is on.
	pub geometry: Option<NavSourceGeometry>,
	/// World-space edge length of a tile.
	pub tile_world_size: f32,
	pub max_tiles: u32,
	pub max_polys_per_tile: u32,
	pub tiles: Vec<NavTile>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NavFormatError(pub String);

impl fmt::Display for NavFormatError {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		write!(f, "invalid .mnav: {}", self.0)
	}
}

impl std::error::Error for NavFormatError {}

impl NavMeshData {
	pub fn to_bytes(&self) -> Vec<u8> {
		let payload = postcard::to_stdvec(self).expect("failed to serialize NavMeshData");
		let mut out = Vec::with_capacity(HEADER_LEN + payload.len());
		out.extend_from_slice(&MAGIC);
		out.extend_from_slice(&MNAV_MAGIC);
		out.extend_from_slice(&FORMAT_VERSION.to_le_bytes());
		out.extend_from_slice(&payload);
		out
	}

	pub fn from_bytes(bytes: &[u8]) -> Result<Self, NavFormatError> {
		if bytes.len() < HEADER_LEN || bytes[0..10] != MAGIC || bytes[10..32] != MNAV_MAGIC {
			return Err(NavFormatError("not a .mnav file".into()));
		}
		let version = u16::from_le_bytes([bytes[32], bytes[33]]);
		if version != FORMAT_VERSION {
			return Err(NavFormatError(format!("format version {version}, expected {FORMAT_VERSION}")));
		}
		postcard::from_bytes(&bytes[HEADER_LEN..]).map_err(|e| NavFormatError(e.to_string()))
	}
}
