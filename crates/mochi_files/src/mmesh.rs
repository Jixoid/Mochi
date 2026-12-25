// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use serde::{Deserialize, Serialize};

use crate::MMESH_MAGIC;
use crate::container::{AssetFileError, Blob, BlobSlice, Loaded, Pod};
use crate::sdf::{MeshSdf, SdfGrid};


pub(crate) const FORMAT_VERSION: u16 = 2;

#[repr(C)]
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct Position {
	pub pos: [f32; 3],
}

#[repr(C)]
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct VertexAttr {
	/// (SNORM16 x 2)
	pub normal_oct: [i16; 2],
	/// (SNORM16 x 2)
	pub tangent_oct: [i16; 2],
	pub uv: [f32; 2],
	/// (RGBA8 UNORM)
	pub color: [u8; 4],
}

#[repr(C)]
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct VertexUv1 {
	pub uv1: [f32; 2],
}

#[repr(C)]
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct VertexSkin {
	/// (u16x4, max 65535)
	pub joints: [u16; 4],
	/// (UNORM8 x 4)
	pub weights: [u8; 4],
}

impl Pod for Position {}
impl Pod for VertexAttr {}
impl Pod for VertexUv1 {}
impl Pod for VertexSkin {}
impl Pod for u16 {}
impl Pod for u32 {}
impl Pod for f32 {}
impl Pod for [[f32; 4]; 3] {}


#[derive(Serialize, Deserialize, Debug, Clone, Copy, Default, PartialEq)]
pub struct Aabb3 {
	pub min: [f32; 3],
	pub max: [f32; 3],
}

impl Aabb3 {
	pub fn from_positions(positions: &[Position]) -> Self {
		let Some(first) = positions.first() else {
			return Self::default();
		};
		let mut min = first.pos;
		let mut max = first.pos;
		for p in &positions[1..] {
			for i in 0..3 {
				min[i] = min[i].min(p.pos[i]);
				max[i] = max[i].max(p.pos[i]);
			}
		}
		Self { min, max }
	}

	pub fn merge(self, other: Self) -> Self {
		Self {
			min: [
				self.min[0].min(other.min[0]),
				self.min[1].min(other.min[1]),
				self.min[2].min(other.min[2]),
			],
			max: [
				self.max[0].max(other.max[0]),
				self.max[1].max(other.max[1]),
				self.max[2].max(other.max[2]),
			],
		}
	}
}


#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub enum IndexFormat {
	U16,
	U32,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct SubmeshDesc {
	pub name: String,
	pub bounds: Aabb3,
	pub slot: u32,
	pub vertex_count: u32,
	pub index_count: u32,
	pub index_format: IndexFormat,

	/// T = Position
	pub positions: BlobSlice,
	/// T = VertexAttr
	pub attributes: BlobSlice,
	/// T = VertexUv1
	pub uv1: Option<BlobSlice>,
	/// T = GpuVertexSkin
	pub skin: Option<BlobSlice>,
	/// `u16` or `u32` index buffer
	pub indices: BlobSlice,
	/// The distance field and its cells, one byte each; skinned submeshes have none.
	pub sdf: Option<(SdfGrid, BlobSlice)>,
}


/// A material slot of a mesh and the material it uses unless an entity overrides it.
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct MaterialSlot {
	pub name: String,
	/// Cooked `.mmaterial` path; empty for the engine's default material.
	pub material: String,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct NodeDesc {
	pub name: String,
	pub parent: Option<u32>,
	pub translation: [f32; 3],
	pub rotation: [f32; 4],
	pub scale: [f32; 3],
	pub submesh_indices: Vec<u32>,
	pub skin_index: Option<u32>,
}

impl Default for NodeDesc {
	fn default() -> Self {
		Self {
			name: String::new(),
			parent: None,
			translation: [0.0, 0.0, 0.0],
			rotation: [0.0, 0.0, 0.0, 1.0],
			scale: [1.0, 1.0, 1.0],
			submesh_indices: Vec::new(),
			skin_index: None,
		}
	}
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct SkinDesc {
	pub name: String,
	pub joint_node_indices: Vec<u32>,
	/// T = Mat3x4
	pub inverse_bind_matrices: BlobSlice,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnimationPath {
	Translation,
	Rotation,
	Scale,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnimationInterpolation {
	Linear,
	Step,
	CubicSpline,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct AnimationChannelDesc {
	pub node_index: u32,
	pub path: AnimationPath,
	pub interpolation: AnimationInterpolation,
	/// `f32` time stamp
	pub timestamps: BlobSlice,
	/// `f32` keyframe data (Translation/Scale: 3*N, Rotation: 4*N)
	pub values: BlobSlice,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct AnimationDesc {
	pub name: String,
	pub duration: f32,
	pub channels: Vec<AnimationChannelDesc>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct MeshMeta {
	pub bounds: Aabb3,
	pub submeshes: Vec<SubmeshDesc>,
	pub slots: Vec<MaterialSlot>,
	pub nodes: Vec<NodeDesc>,
	pub skins: Vec<SkinDesc>,
	pub animations: Vec<AnimationDesc>,
}


pub struct SubmeshInput<'a> {
	pub name: &'a str,
	pub slot: u32,
	pub positions: &'a [Position],
	pub attributes: &'a [VertexAttr],
	pub uv1: Option<&'a [VertexUv1]>,
	pub skin: Option<&'a [VertexSkin]>,
	pub indices: &'a [u32],
}

pub struct AnimationChannelInput<'a> {
	pub node_index: u32,
	pub path: AnimationPath,
	pub interpolation: AnimationInterpolation,
	pub timestamps: &'a [f32],
	pub values: &'a [f32],
}


pub struct MeshWriter {
	blob: Blob,
	meta: MeshMeta,
	has_bounds: bool,
	codec: u16,
}

impl Default for MeshWriter {
	fn default() -> Self {
		Self::new()
	}
}

impl MeshWriter {
	pub fn new() -> Self {
		Self {
			blob: Blob::default(),
			meta: MeshMeta::default(),
			has_bounds: false,
			codec: 0,
		}
	}

	/// Records the texture codec used for the textures cooked along with this mesh.
	pub fn set_texture_codec(&mut self, codec: u16) {
		self.codec = codec;
	}

	pub fn meta(&self) -> &MeshMeta {
		&self.meta
	}

	pub fn add_slot(&mut self, name: impl Into<String>, material: impl Into<String>) -> u32 {
		self.meta.slots.push(MaterialSlot {
			name: name.into(),
			material: material.into(),
		});
		self.meta.slots.len() as u32 - 1
	}

	pub fn add_submesh(&mut self, input: SubmeshInput<'_>) -> u32 {
		let vertex_count = input.positions.len();
		assert_eq!(input.attributes.len(), vertex_count, "submesh '{}': attribute count mismatch", input.name);
		if let Some(uv1) = input.uv1 {
			assert_eq!(uv1.len(), vertex_count, "submesh '{}': uv1 count mismatch", input.name);
		}
		if let Some(skin) = input.skin {
			assert_eq!(skin.len(), vertex_count, "submesh '{}': skin count mismatch", input.name);
		}

		let bounds = Aabb3::from_positions(input.positions);
		if !input.positions.is_empty() {
			self.meta.bounds = if self.has_bounds { self.meta.bounds.merge(bounds) } else { bounds };
			self.has_bounds = true;
		}

		let positions = self.blob.push_pod(input.positions, 16);
		let attributes = self.blob.push_pod(input.attributes, 16);
		let uv1 = input.uv1.map(|s| self.blob.push_pod(s, 16));
		let skin = input.skin.map(|s| self.blob.push_pod(s, 16));
		let (index_format, indices) = if input.indices.iter().all(|&i| i <= u16::MAX as u32) {
			let packed: Vec<u16> = input.indices.iter().map(|&i| i as u16).collect();
			(IndexFormat::U16, self.blob.push_pod(&packed, 16))
		} else {
			(IndexFormat::U32, self.blob.push_pod(input.indices, 16))
		};

		let sdf = if input.skin.is_some() {
			None
		} else {
			let points: Vec<[f32; 3]> = input.positions.iter().map(|p| p.pos).collect();
			MeshSdf::build(&points, input.indices).map(|sdf| (sdf.grid, self.blob.push_bytes(&sdf.data, 16)))
		};

		self.meta.submeshes.push(SubmeshDesc {
			name: input.name.to_string(),
			bounds,
			slot: input.slot,
			vertex_count: vertex_count as u32,
			index_count: input.indices.len() as u32,
			index_format,
			positions,
			attributes,
			uv1,
			skin,
			indices,
			sdf,
		});
		self.meta.submeshes.len() as u32 - 1
	}

	pub fn add_node(&mut self, desc: NodeDesc) -> u32 {
		self.meta.nodes.push(desc);
		self.meta.nodes.len() as u32 - 1
	}

	pub fn add_skin(&mut self, name: impl Into<String>, joint_node_indices: Vec<u32>, inverse_bind_matrices: &[[[f32; 4]; 3]]) -> u32 {
		assert_eq!(joint_node_indices.len(), inverse_bind_matrices.len(), "skin joint count mismatch");
		let inverse_bind_matrices = self.blob.push_pod(inverse_bind_matrices, 16);
		self.meta.skins.push(SkinDesc {
			name: name.into(),
			joint_node_indices,
			inverse_bind_matrices,
		});
		self.meta.skins.len() as u32 - 1
	}

	pub fn add_animation(&mut self, name: impl Into<String>, duration: f32, channels: &[AnimationChannelInput<'_>]) -> u32 {
		let channels = channels
			.iter()
			.map(|ch| AnimationChannelDesc {
				node_index: ch.node_index,
				path: ch.path,
				interpolation: ch.interpolation,
				timestamps: self.blob.push_pod(ch.timestamps, 16),
				values: self.blob.push_pod(ch.values, 16),
			})
			.collect();
		self.meta.animations.push(AnimationDesc {
			name: name.into(),
			duration,
			channels,
		});
		self.meta.animations.len() as u32 - 1
	}

	pub fn save(&self) -> Vec<u8> {
		self.blob.save(&MMESH_MAGIC, FORMAT_VERSION, self.codec, &self.meta)
	}
}


pub struct MeshFile<'a> {
	loaded: Loaded<'a, MeshMeta>,
}

impl<'a> MeshFile<'a> {
	pub fn load(buffer: &'a [u8]) -> Result<Self, AssetFileError> {
		let loaded = Loaded::<MeshMeta>::load(buffer, &MMESH_MAGIC, FORMAT_VERSION)?;
		let meta = &loaded.meta;
		for sub in &meta.submeshes {
			for slice in [Some(sub.positions), Some(sub.attributes), sub.uv1, sub.skin, Some(sub.indices)].into_iter().flatten() {
				loaded.check(slice)?;
			}
			if let Some((grid, data)) = &sub.sdf {
				loaded.check(*data)?;
				if data.size as usize != grid.cell_count() {
					return Err(AssetFileError::CorruptedMeta);
				}
			}
			if sub.slot as usize >= meta.slots.len() {
				return Err(AssetFileError::CorruptedMeta);
			}
		}
		for skin in &meta.skins {
			loaded.check(skin.inverse_bind_matrices)?;
		}
		for ch in meta.animations.iter().flat_map(|a| &a.channels) {
			loaded.check(ch.timestamps)?;
			loaded.check(ch.values)?;
		}
		Ok(Self { loaded })
	}

	pub fn meta(&self) -> &MeshMeta {
		&self.loaded.meta
	}

	pub fn blob(&self, slice: BlobSlice) -> &'a [u8] {
		self.loaded.blob(slice)
	}
}
