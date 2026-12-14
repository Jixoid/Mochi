// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use serde::{Deserialize, Serialize};

use crate::{MAGIC, MASSET_MAGIC};


// Types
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


// Types
#[derive(Serialize, Deserialize, Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BlobSlice {
	pub offset: u64,
	pub size: u64,
}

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

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextureFormat {
	Rgba8Unorm,
	Rgba8Srgb,
	Rg8Unorm,
	R8Unorm,
	Bc5Unorm,
	Bc7Unorm,
	Bc7Srgb,
	Astc4x4Unorm,
	Astc4x4Srgb,
	Rgba16F,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AlphaMode {
	#[default]
	Opaque,
	Mask,
	Blend,
}


#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct SubmeshDesc {
	pub name: String,
	pub bounds: Aabb3,
	pub material_index: u32,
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
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct TextureDesc {
	pub name: String,
	pub width: u32,
	pub height: u32,
	pub format: TextureFormat,
	pub mip_levels: u32,
	pub mip_offsets: Vec<u64>,
	pub data: BlobSlice,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct MaterialDesc {
	pub name: String,
	pub base_color: [f32; 4],
	pub roughness: f32,
	pub metallic: f32,
	pub emissive: [f32; 3],
	pub alpha_mode: AlphaMode,
	pub alpha_cutoff: f32,
	pub double_sided: bool,

	/// `MAssetMeta::textures` indexs
	pub base_color_texture: Option<u32>,
	pub normal_texture: Option<u32>,
	pub metallic_roughness_texture: Option<u32>,
	pub occlusion_texture: Option<u32>,
	pub emissive_texture: Option<u32>,
	#[serde(default)]
	pub shader_asset: Option<String>,
}

impl Default for MaterialDesc {
	fn default() -> Self {
		Self {
			name: String::new(),
			base_color: [1.0, 1.0, 1.0, 1.0],
			roughness: 1.0,
			metallic: 0.0,
			emissive: [0.0, 0.0, 0.0],
			alpha_mode: AlphaMode::Opaque,
			alpha_cutoff: 0.5,
			double_sided: false,
			base_color_texture: None,
			normal_texture: None,
			metallic_roughness_texture: None,
			occlusion_texture: None,
			emissive_texture: None,
			shader_asset: None,
		}
	}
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


#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ShaderStageKind {
	Vertex,
	#[default]
	Fragment,
	Compute,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct ShaderDesc {
	pub name: String,
	pub stage: ShaderStageKind,
	pub entry: String,
	pub spirv: BlobSlice,
	#[serde(default)]
	pub dxil: BlobSlice,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct MAssetMeta {
	pub name: String,
	pub bounds: Aabb3,
	pub submeshes: Vec<SubmeshDesc>,
	pub materials: Vec<MaterialDesc>,
	pub textures: Vec<TextureDesc>,
	pub nodes: Vec<NodeDesc>,
	pub skins: Vec<SkinDesc>,
	pub animations: Vec<AnimationDesc>,
	#[serde(default)]
	pub shaders: Vec<ShaderDesc>,
}


pub struct SubmeshInput<'a> {
	pub name: &'a str,
	pub material_index: u32,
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


const HEADER_SIZE: usize = 64;
const FORMAT_VERSION: u16 = 1;

/// Bytes of the header needed by.
pub const HEADER_PROBE_SIZE: usize = 36;

/// The texture codec recorded by the cooker in the header flags, or `None` for a foreign or outdated file
pub fn cooked_texture_codec(header: &[u8]) -> Option<u16> {
	(header.len() >= HEADER_PROBE_SIZE
		&& header[0..10] == MAGIC
		&& header[10..32] == MASSET_MAGIC
		&& u16::from_le_bytes([header[32], header[33]]) == FORMAT_VERSION)
		.then(|| u16::from_le_bytes([header[34], header[35]]))
}


pub struct MAssetWriter {
	blob: Vec<u8>,
	meta: MAssetMeta,
	has_bounds: bool,
	texture_codec: u16,
}

impl MAssetWriter {
	pub fn new(name: impl Into<String>) -> Self {
		Self {
			blob: Vec::new(),
			meta: MAssetMeta {
				name: name.into(),
				..Default::default()
			},
			has_bounds: false,
			texture_codec: 0,
		}
	}

	pub fn set_texture_codec(&mut self, codec: u16) {
		self.texture_codec = codec;
	}

	pub fn meta(&self) -> &MAssetMeta {
		&self.meta
	}

	pub fn add_submesh(&mut self, input: SubmeshInput<'_>) -> u32 {
		let vertex_count = input.positions.len();
		assert_eq!(
			input.attributes.len(),
			vertex_count,
			"submesh '{}': attributes length ({}) != positions length ({})",
			input.name,
			input.attributes.len(),
			vertex_count
		);
		if let Some(uv1) = input.uv1 {
			assert_eq!(uv1.len(), vertex_count, "submesh '{}': uv1 length mismatch", input.name);
		}
		if let Some(skin) = input.skin {
			assert_eq!(skin.len(), vertex_count, "submesh '{}': skin length mismatch", input.name);
		}

		let bounds = Aabb3::from_positions(input.positions);
		if !input.positions.is_empty() {
			self.meta.bounds = if self.has_bounds {
				self.meta.bounds.merge(bounds)
			} else {
				self.has_bounds = true;
				bounds
			};
		}

		let positions = self.push_pod(input.positions, 16);
		let attributes = self.push_pod(input.attributes, 16);
		let uv1 = input.uv1.map(|s| self.push_pod(s, 16));
		let skin = input.skin.map(|s| self.push_pod(s, 16));

		let (index_format, indices) = if vertex_count <= u16::MAX as usize && input.indices.iter().all(|&i| i <= u16::MAX as u32) {
			let packed: Vec<u16> = input.indices.iter().map(|&i| i as u16).collect();
			(IndexFormat::U16, self.push_pod(&packed, 16))
		} else {
			(IndexFormat::U32, self.push_pod(input.indices, 16))
		};

		let index = self.meta.submeshes.len() as u32;
		self.meta.submeshes.push(SubmeshDesc {
			name: input.name.to_string(),
			bounds,
			material_index: input.material_index,
			vertex_count: vertex_count as u32,
			index_count: input.indices.len() as u32,
			index_format,
			positions,
			attributes,
			uv1,
			skin,
			indices,
		});
		index
	}

	pub fn add_texture(&mut self, name: impl Into<String>, width: u32, height: u32, format: TextureFormat, mips: &[&[u8]]) -> u32 {
		let aligned_file_pos = align(HEADER_SIZE + self.blob.len(), 256);
		self.blob.resize(aligned_file_pos - HEADER_SIZE, 0);

		let base_offset = aligned_file_pos as u64;
		let start_len = self.blob.len();
		let mut mip_offsets = Vec::with_capacity(mips.len());

		for mip in mips {
			mip_offsets.push((self.blob.len() - start_len) as u64);
			self.blob.extend_from_slice(mip);
		}

		let data = BlobSlice {
			offset: base_offset,
			size: (self.blob.len() - start_len) as u64,
		};

		let index = self.meta.textures.len() as u32;
		self.meta.textures.push(TextureDesc {
			name: name.into(),
			width,
			height,
			mip_levels: mips.len() as u32,
			format,
			data,
			mip_offsets,
		});
		index
	}

	pub fn add_material(&mut self, desc: MaterialDesc) -> u32 {
		let index = self.meta.materials.len() as u32;
		self.meta.materials.push(desc);
		index
	}

	pub fn add_node(&mut self, desc: NodeDesc) -> u32 {
		let index = self.meta.nodes.len() as u32;
		self.meta.nodes.push(desc);
		index
	}

	pub fn add_skin(&mut self, name: impl Into<String>, joint_node_indices: Vec<u32>, inverse_bind_matrices: &[[[f32; 4]; 3]]) -> u32 {
		assert_eq!(joint_node_indices.len(), inverse_bind_matrices.len(), "skin joint count mismatch");
		let ibm_slice = self.push_pod(inverse_bind_matrices, 16);
		let index = self.meta.skins.len() as u32;
		self.meta.skins.push(SkinDesc {
			name: name.into(),
			joint_node_indices,
			inverse_bind_matrices: ibm_slice,
		});
		index
	}

	pub fn add_animation(&mut self, name: impl Into<String>, duration: f32, channels: &[AnimationChannelInput<'_>]) -> u32 {
		let built_channels = channels
			.iter()
			.map(|ch| AnimationChannelDesc {
				node_index: ch.node_index,
				path: ch.path,
				interpolation: ch.interpolation,
				timestamps: self.push_pod(ch.timestamps, 16),
				values: self.push_pod(ch.values, 16),
			})
			.collect();

		let index = self.meta.animations.len() as u32;
		self.meta.animations.push(AnimationDesc {
			name: name.into(),
			duration,
			channels: built_channels,
		});
		index
	}

	pub fn add_shader(&mut self, name: impl Into<String>, stage: ShaderStageKind, entry: impl Into<String>, spirv: &[u8]) -> u32 {
		self.add_shader_with_dxil(name, stage, entry, spirv, &[])
	}

	pub fn add_shader_with_dxil(
		&mut self,
		name: impl Into<String>,
		stage: ShaderStageKind,
		entry: impl Into<String>,
		spirv: &[u8],
		dxil: &[u8],
	) -> u32 {
		let spirv_slice = self.push_bytes(spirv, 4);
		let dxil_slice = self.push_bytes(dxil, 4);
		let index = self.meta.shaders.len() as u32;
		self.meta.shaders.push(ShaderDesc {
			name: name.into(),
			stage,
			entry: entry.into(),
			spirv: spirv_slice,
			dxil: dxil_slice,
		});
		index
	}

	pub fn save(&self) -> Vec<u8> {
		const {
			assert!(MAGIC.len() + MASSET_MAGIC.len() == 32);
		};

		let blob_padded_len = align(self.blob.len(), 16);
		let meta_offset = (HEADER_SIZE + blob_padded_len) as u64;
		let meta_bytes = postcard::to_stdvec(&self.meta).expect("failed to serialize MAssetMeta");

		let mut file = Vec::with_capacity(HEADER_SIZE + blob_padded_len + meta_bytes.len());

		// Header (64 bytes)
		file.extend_from_slice(&MAGIC);
		file.extend_from_slice(&MASSET_MAGIC);
		file.extend_from_slice(&FORMAT_VERSION.to_le_bytes()); // version
		file.extend_from_slice(&self.texture_codec.to_le_bytes()); // flags: texture codec
		file.extend_from_slice(&0u32.to_le_bytes()); // reserved
		file.extend_from_slice(&meta_offset.to_le_bytes());
		file.resize(HEADER_SIZE, 0);

		// GPU Blob Region
		file.extend_from_slice(&self.blob);
		file.resize(HEADER_SIZE + blob_padded_len, 0);

		// Metadata
		file.extend_from_slice(&meta_bytes);
		file
	}


	fn push_bytes(&mut self, bytes: &[u8], alignment: usize) -> BlobSlice {
		let aligned_file_pos = align(HEADER_SIZE + self.blob.len(), alignment);
		self.blob.resize(aligned_file_pos - HEADER_SIZE, 0);

		let offset = aligned_file_pos as u64;
		self.blob.extend_from_slice(bytes);

		BlobSlice {
			offset,
			size: bytes.len() as u64,
		}
	}

	fn push_pod<T: PodBlob>(&mut self, items: &[T], alignment: usize) -> BlobSlice {
		let bytes = unsafe { std::slice::from_raw_parts(items.as_ptr() as *const u8, std::mem::size_of_val(items)) };
		self.push_bytes(bytes, alignment)
	}
}

trait PodBlob: Copy {}

impl PodBlob for Position {}
impl PodBlob for VertexAttr {}
impl PodBlob for VertexUv1 {}
impl PodBlob for VertexSkin {}
impl PodBlob for u16 {}
impl PodBlob for u32 {}
impl PodBlob for f32 {}
impl PodBlob for [[f32; 4]; 3] {}


pub struct MAssetReader<'a> {
	buffer: &'a [u8],
	meta: MAssetMeta,
}

impl<'a> MAssetReader<'a> {
	pub fn load(buffer: &'a [u8]) -> Result<Self, MAssetError> {
		if buffer.len() < HEADER_SIZE {
			return Err(MAssetError::CorruptedHeader);
		}

		if buffer[0..10] != MAGIC || buffer[10..32] != MASSET_MAGIC {
			return Err(MAssetError::InvalidMagic);
		}

		let version = u16::from_le_bytes([buffer[32], buffer[33]]);
		if version != FORMAT_VERSION {
			return Err(MAssetError::UnsupportedVersion(version));
		}

		let meta_offset_u64 = u64::from_le_bytes(buffer[40..48].try_into().map_err(|_| MAssetError::CorruptedHeader)?);
		let meta_offset = usize::try_from(meta_offset_u64).map_err(|_| MAssetError::OutOfBounds)?;

		if meta_offset < HEADER_SIZE || meta_offset > buffer.len() {
			return Err(MAssetError::OutOfBounds);
		}

		let meta: MAssetMeta = postcard::from_bytes(&buffer[meta_offset..]).map_err(|_| MAssetError::CorruptedMeta)?;

		let validate = |s: BlobSlice| -> Result<(), MAssetError> {
			if s.size == 0 {
				return Ok(());
			}
			let end = s.offset.checked_add(s.size).ok_or(MAssetError::OutOfBounds)?;
			if s.offset < HEADER_SIZE as u64 || end > meta_offset_u64 {
				return Err(MAssetError::OutOfBounds);
			}
			Ok(())
		};

		for sub in &meta.submeshes {
			validate(sub.positions)?;
			validate(sub.attributes)?;
			if let Some(uv1) = sub.uv1 {
				validate(uv1)?;
			}
			if let Some(skin) = sub.skin {
				validate(skin)?;
			}
			validate(sub.indices)?;
		}
		for tex in &meta.textures {
			validate(tex.data)?;
		}
		for skin in &meta.skins {
			validate(skin.inverse_bind_matrices)?;
		}
		for anim in &meta.animations {
			for ch in &anim.channels {
				validate(ch.timestamps)?;
				validate(ch.values)?;
			}
		}
		for sh in &meta.shaders {
			validate(sh.spirv)?;
			validate(sh.dxil)?;
		}

		Ok(Self { buffer, meta })
	}

	pub fn meta(&self) -> &MAssetMeta {
		&self.meta
	}

	pub fn blob(&self, slice: BlobSlice) -> &'a [u8] {
		if slice.size == 0 {
			return &[];
		}
		let start = slice.offset as usize;
		let end = start + (slice.size as usize);
		&self.buffer[start..end]
	}
}


#[derive(Debug)]
pub enum MAssetError {
	InvalidMagic,
	UnsupportedVersion(u16),
	CorruptedHeader,
	CorruptedMeta,
	OutOfBounds,
}

impl std::fmt::Display for MAssetError {
	fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		match self {
			Self::InvalidMagic => f.write_str("invalid masset magic"),
			Self::UnsupportedVersion(v) => write!(f, "unsupported masset version: {v}"),
			Self::CorruptedHeader => f.write_str("corrupted masset header"),
			Self::CorruptedMeta => f.write_str("corrupted masset metadata"),
			Self::OutOfBounds => f.write_str("masset blob slice out of bounds"),
		}
	}
}

impl std::error::Error for MAssetError {}


const fn align(value: usize, align: usize) -> usize {
	debug_assert!(align.is_power_of_two());
	(value + align - 1) & !(align - 1)
}
