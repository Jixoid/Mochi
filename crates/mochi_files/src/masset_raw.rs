/*
	This file is part of QAOS

	This file is licensed under the GNU General Public License version 3 (GPL3).

	You should have received a copy of the GNU General Public License
	along with QAOS. If not, see <https://www.gnu.org/licenses/>.

	Copyright (c) 2025-2026 by Kadir Aydın.
*/


use std::collections::HashMap;
use std::f32::consts::{PI, TAU};
use std::fs;
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::masset::{
	AlphaMode, AnimationChannelInput, AnimationInterpolation, AnimationPath, MAssetWriter, MaterialDesc, NodeDesc, Position, SubmeshInput,
	TextureFormat, VertexAttr, VertexSkin, VertexUv1,
};


fn default_one() -> f32 {
	1.0
}

fn default_true() -> bool {
	true
}

fn default_white() -> [f32; 4] {
	[1.0, 1.0, 1.0, 1.0]
}

fn default_alpha_cutoff() -> f32 {
	0.5
}


#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct RawAsset {
	pub name: String,
	pub source: AssetSource,

	#[serde(default = "default_one")]
	pub scale: f32,

	#[serde(default)]
	pub exclude_meshes: Vec<String>,

	/// Boşsa kaynaktaki (GLB/GLTF) materyaller korunur; doluysa override eder veya primitive'e atanır
	#[serde(default)]
	pub materials: Vec<RawMaterial>,

	#[serde(default)]
	pub options: CookOptions,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub enum AssetSource {
	File(String),
	Primitive(PrimitiveKind),
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub enum PrimitiveKind {
	Box {
		size: [f32; 3],
	},
	Plane {
		size: [f32; 2],
		#[serde(default)]
		double_sided: bool,
	},
	Sphere {
		radius: f32,
		#[serde(default = "default_segments")]
		segments: u32,
		#[serde(default = "default_rings")]
		rings: u32,
	},
	Cylinder {
		radius: f32,
		height: f32,
		#[serde(default = "default_segments")]
		segments: u32,
	},
}

fn default_segments() -> u32 {
	32
}

fn default_rings() -> u32 {
	16
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct RawMaterial {
	pub name: String,
	#[serde(default)]
	pub target: Option<String>,
	#[serde(default = "default_white")]
	pub base_color: [f32; 4],
	#[serde(default = "default_one")]
	pub roughness: f32,
	#[serde(default)]
	pub metallic: f32,
	#[serde(default)]
	pub emissive: [f32; 3],
	#[serde(default)]
	pub alpha_mode: AlphaMode,
	#[serde(default = "default_alpha_cutoff")]
	pub alpha_cutoff: f32,
	#[serde(default)]
	pub double_sided: bool,

	#[serde(default)]
	pub base_color_texture: Option<String>,
	#[serde(default)]
	pub normal_texture: Option<String>,
	#[serde(default)]
	pub metallic_roughness_texture: Option<String>,
	#[serde(default)]
	pub occlusion_texture: Option<String>,
	#[serde(default)]
	pub emissive_texture: Option<String>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TextureCompression {
	#[default]
	None,
	Bc7,
	Astc4x4,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct CookOptions {
	#[serde(default = "default_true")]
	pub generate_mipmaps: bool,
	#[serde(default = "default_true")]
	pub generate_tangents: bool,
}

impl Default for CookOptions {
	fn default() -> Self {
		Self {
			generate_mipmaps: true,
			generate_tangents: true,
		}
	}
}


#[derive(Debug)]
pub enum RawAssetError {
	PathOutsideProject(String),
	NotFound(String),
	Io(std::io::Error),
	Ron(ron::error::SpannedError),
	Gltf(String),
	Image(String),
}

impl std::fmt::Display for RawAssetError {
	fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		match self {
			Self::PathOutsideProject(p) => write!(f, "asset path escapes project directory: '{p}'"),
			Self::NotFound(p) => write!(f, "asset file not found: '{p}'"),
			Self::Io(e) => write!(f, "asset IO error: {e}"),
			Self::Ron(e) => write!(f, "invalid .masset.ron: {e}"),
			Self::Gltf(e) => write!(f, "gltf import error: {e}"),
			Self::Image(e) => write!(f, "image decode error: {e}"),
		}
	}
}

impl std::error::Error for RawAssetError {}

impl From<std::io::Error> for RawAssetError {
	fn from(e: std::io::Error) -> Self {
		Self::Io(e)
	}
}


impl RawAsset {
	pub fn compile_file(project_dir: impl AsRef<Path>, ron_path: impl AsRef<Path>) -> Result<Vec<u8>, RawAssetError> {
		let canon_root = canonicalize_project_dir(project_dir.as_ref())?;
		let ron_rel_or_path = ron_path.as_ref();

		let resolved_ron = if ron_rel_or_path.is_absolute() {
			let canon = fs::canonicalize(ron_rel_or_path)?;
			if !canon.starts_with(&canon_root) {
				return Err(RawAssetError::PathOutsideProject(ron_rel_or_path.display().to_string()));
			}
			canon
		} else {
			resolve_relative_in_project(&canon_root, &canon_root, &ron_rel_or_path.to_string_lossy())?
		};

		let base_dir = resolved_ron.parent().unwrap_or(&canon_root);
		let ron_src = fs::read_to_string(&resolved_ron)?;
		compile_str_with_root(&canon_root, base_dir, &ron_src, TextureCompression::None)
	}

	pub fn compile_file_with_compression(
		project_dir: impl AsRef<Path>,
		ron_path: impl AsRef<Path>,
		compression: TextureCompression,
	) -> Result<Vec<u8>, RawAssetError> {
		let canon_root = canonicalize_project_dir(project_dir.as_ref())?;
		let ron_rel_or_path = ron_path.as_ref();
		let resolved_ron = if ron_rel_or_path.is_absolute() {
			let c = fs::canonicalize(ron_rel_or_path)?;
			if !c.starts_with(&canon_root) {
				return Err(RawAssetError::PathOutsideProject(ron_rel_or_path.display().to_string()));
			}
			c
		} else {
			resolve_relative_in_project(&canon_root, &canon_root, &ron_rel_or_path.to_string_lossy())?
		};

		let base_dir = resolved_ron.parent().unwrap_or(&canon_root);
		let ron_src = fs::read_to_string(&resolved_ron)?;
		compile_str_with_root(&canon_root, base_dir, &ron_src, compression)
	}

	pub fn compile_str(project_dir: impl AsRef<Path>, base_dir: impl AsRef<Path>, ron_src: &str) -> Result<Vec<u8>, RawAssetError> {
		let canon_root = canonicalize_project_dir(project_dir.as_ref())?;
		let canon_base = fs::canonicalize(base_dir.as_ref())?;
		if !canon_base.starts_with(&canon_root) {
			return Err(RawAssetError::PathOutsideProject(base_dir.as_ref().display().to_string()));
		}
		compile_str_with_root(&canon_root, &canon_base, ron_src, TextureCompression::None)
	}

	pub fn compile(&self, project_dir: impl AsRef<Path>, base_dir: impl AsRef<Path>) -> Result<Vec<u8>, RawAssetError> {
		let canon_root = canonicalize_project_dir(project_dir.as_ref())?;
		let canon_base = fs::canonicalize(base_dir.as_ref())?;
		if !canon_base.starts_with(&canon_root) {
			return Err(RawAssetError::PathOutsideProject(base_dir.as_ref().display().to_string()));
		}
		compile_raw_with_root(&canon_root, &canon_base, self, TextureCompression::None)
	}
}

fn compile_str_with_root(
	canon_root: &Path,
	canon_base: &Path,
	ron_src: &str,
	compression: TextureCompression,
) -> Result<Vec<u8>, RawAssetError> {
	let raw: RawAsset = ron::from_str(ron_src).map_err(RawAssetError::Ron)?;
	compile_raw_with_root(canon_root, canon_base, &raw, compression)
}

fn compile_raw_with_root(
	canon_root: &Path,
	canon_base: &Path,
	raw: &RawAsset,
	compression: TextureCompression,
) -> Result<Vec<u8>, RawAssetError> {
	let mut writer = MAssetWriter::new(&raw.name);
	let mut ext_tex_cache: HashMap<PathBuf, u32> = HashMap::new();

	match &raw.source {
		AssetSource::File(rel_path) => {
			let gltf_path = resolve_relative_in_project(canon_root, canon_base, rel_path)?;
			cook_gltf(canon_root, &gltf_path, raw, compression, &mut writer, &mut ext_tex_cache)?;
		}
		AssetSource::Primitive(kind) => {
			cook_primitive(canon_root, canon_base, kind, raw, compression, &mut writer, &mut ext_tex_cache)?;
		}
	}

	Ok(writer.save())
}


// Internal

fn canonicalize_project_dir(project_dir: &Path) -> Result<PathBuf, RawAssetError> {
	fs::canonicalize(project_dir).map_err(|_| RawAssetError::NotFound(project_dir.display().to_string()))
}

fn ensure_relative_path_str(rel: &str) -> Result<&Path, RawAssetError> {
	let p = Path::new(rel);
	if p.is_absolute() || p.components().any(|c| matches!(c, Component::Prefix(_) | Component::RootDir)) {
		return Err(RawAssetError::PathOutsideProject(rel.to_string()));
	}
	Ok(p)
}

fn resolve_relative_in_project(canon_root: &Path, base_dir: &Path, rel: &str) -> Result<PathBuf, RawAssetError> {
	let rel_path = ensure_relative_path_str(rel)?;

	let candidates = [base_dir.join(rel_path), canon_root.join(rel_path)];
	let mut escaped = false;

	for cand in &candidates {
		if let Ok(canon) = fs::canonicalize(cand) {
			if canon.starts_with(canon_root) {
				return Ok(canon);
			}
			escaped = true;
		}
	}

	// Dosya henüz yoksa bile yol mantıksal olarak proje dışına çıkıyorsa PathOutsideProject dön
	if escaped || logically_escapes(canon_root, base_dir, rel_path) {
		return Err(RawAssetError::PathOutsideProject(rel.to_string()));
	}

	Err(RawAssetError::NotFound(rel.to_string()))
}

fn logically_escapes(canon_root: &Path, base_dir: &Path, rel_path: &Path) -> bool {
	let mut acc = base_dir.to_path_buf();
	for comp in rel_path.components() {
		match comp {
			Component::CurDir => {}
			Component::ParentDir => {
				if !acc.pop() {
					return true;
				}
			}
			Component::Normal(seg) => acc.push(seg),
			Component::RootDir | Component::Prefix(_) => return true,
		}
	}
	!acc.starts_with(canon_root)
}


// GLTF / GLB

fn validate_gltf_external_uris(canon_root: &Path, gltf_path: &Path) -> Result<(), RawAssetError> {
	let gltf_dir = gltf_path.parent().unwrap_or(canon_root);
	let doc = gltf::Gltf::open(gltf_path).map_err(|e| RawAssetError::Gltf(e.to_string()))?;

	for buffer in doc.buffers() {
		if let gltf::buffer::Source::Uri(uri) = buffer.source()
			&& !uri.starts_with("data:")
		{
			resolve_relative_in_project(canon_root, gltf_dir, uri)?;
		}
	}

	for img in doc.images() {
		if let gltf::image::Source::Uri { uri, .. } = img.source()
			&& !uri.starts_with("data:")
		{
			resolve_relative_in_project(canon_root, gltf_dir, uri)?;
		}
	}

	Ok(())
}

fn cook_gltf(
	canon_root: &Path,
	gltf_path: &Path,
	raw: &RawAsset,
	compression: TextureCompression,
	writer: &mut MAssetWriter,
	ext_tex_cache: &mut HashMap<PathBuf, u32>,
) -> Result<(), RawAssetError> {
	validate_gltf_external_uris(canon_root, gltf_path)?;

	let gltf_dir = gltf_path.parent().unwrap_or(canon_root);
	let (document, buffers, images) = gltf::import(gltf_path).map_err(|e| RawAssetError::Gltf(e.to_string()))?;

	// Materyal ve dokuları çıkar (ORM dokularını cook zamanında birleştir, yalnızca kullanılan dokuları yaz)
	let mut uploaded_tex: HashMap<(usize, bool), u32> = HashMap::new();
	let mut get_or_push_tex = |writer: &mut MAssetWriter, img_idx: usize, srgb: bool| -> u32 {
		if let Some(&id) = uploaded_tex.get(&(img_idx, srgb)) {
			return id;
		}
		let img = &images[img_idx];
		let rgba = gltf_image_to_rgba8(img);
		let id = push_rgba_texture(
			writer,
			format!("tex_{img_idx}"),
			img.width,
			img.height,
			srgb,
			&rgba,
			raw.options.generate_mipmaps,
			compression,
		);
		uploaded_tex.insert((img_idx, srgb), id);
		id
	};

	let mut orm_cache: HashMap<(Option<usize>, Option<usize>), u32> = HashMap::new();
	let mut materials: Vec<MaterialDesc> = Vec::new();
	for (i, mat) in document.materials().enumerate() {
		let pbr = mat.pbr_metallic_roughness();
		let alpha_mode = match mat.alpha_mode() {
			gltf::material::AlphaMode::Opaque => AlphaMode::Opaque,
			gltf::material::AlphaMode::Mask => AlphaMode::Mask,
			gltf::material::AlphaMode::Blend => AlphaMode::Blend,
		};
		let alpha_cutoff = match alpha_mode {
			AlphaMode::Mask => mat.alpha_cutoff().unwrap_or(0.5),
			_ => 0.0,
		};

		let base_color_texture = pbr
			.base_color_texture()
			.map(|t| get_or_push_tex(writer, t.texture().source().index(), true));
		let normal_texture = mat
			.normal_texture()
			.map(|t| get_or_push_tex(writer, t.texture().source().index(), false));
		let emissive_texture = mat
			.emissive_texture()
			.map(|t| get_or_push_tex(writer, t.texture().source().index(), true));

		let occ_idx = mat.occlusion_texture().map(|t| t.texture().source().index());
		let mr_idx = pbr.metallic_roughness_texture().map(|t| t.texture().source().index());

		// ORM paketleme: R = Occlusion (yoksa 255), G = Roughness (yoksa 255), B = Metallic (yoksa 255)
		let orm_texture = match (occ_idx, mr_idx) {
			(None, None) => None,
			(Some(o), Some(m)) if o == m => Some(get_or_push_tex(writer, o, false)),
			key @ (occ_opt, mr_opt) => {
				if let Some(&id) = orm_cache.get(&key) {
					Some(id)
				} else {
					let (w, h, combined) = build_orm_rgba8(
						occ_opt.map(|idx| &images[idx]),
						mr_opt.map(|idx| &images[idx]),
					);
					let id = push_rgba_texture(
						writer,
						format!("orm_{i}"),
						w,
						h,
						false,
						&combined,
						raw.options.generate_mipmaps,
						compression,
					);
					orm_cache.insert(key, id);
					Some(id)
				}
			}
		};

		let mut emissive = mat.emissive_factor();
		if emissive_texture.is_some() && emissive == [0.0, 0.0, 0.0] {
			emissive = [1.0, 1.0, 1.0];
		}

		materials.push(MaterialDesc {
			name: mat.name().map(str::to_string).unwrap_or_else(|| format!("material_{i}")),
			base_color: pbr.base_color_factor(),
			roughness: pbr.roughness_factor(),
			metallic: pbr.metallic_factor(),
			emissive,
			alpha_mode,
			alpha_cutoff,
			double_sided: mat.double_sided(),
			base_color_texture,
			normal_texture,
			metallic_roughness_texture: orm_texture,
			occlusion_texture: None,
			emissive_texture,
		});
	}

	if materials.is_empty() {
		materials.push(MaterialDesc {
			name: "Default".into(),
			..Default::default()
		});
	}

	// RON içindeki materyal override'larını uygula
	apply_material_overrides(
		canon_root,
		gltf_dir,
		&raw.materials,
		&mut materials,
		raw.options.generate_mipmaps,
		compression,
		writer,
		ext_tex_cache,
	)?;
	for mat in materials {
		writer.add_material(mat);
	}

	// 3. Submesh'leri çıkar (mesh_index -> [submesh_indices])
	let mut mesh_to_submeshes: HashMap<usize, Vec<u32>> = HashMap::new();
	for mesh in document.meshes() {
		let mesh_name = mesh.name().unwrap_or("");
		if raw.exclude_meshes.iter().any(|ex| ex == mesh_name) {
			continue;
		}

		let mut sub_indices = Vec::new();
		for (prim_idx, prim) in mesh.primitives().enumerate() {
			let reader = prim.reader(|b| Some(&buffers[b.index()]));
			let Some(pos_iter) = reader.read_positions() else {
				continue;
			};

			let raw_positions: Vec<[f32; 3]> = pos_iter.map(|p| [p[0] * raw.scale, p[1] * raw.scale, p[2] * raw.scale]).collect();
			let vcount = raw_positions.len();
			if vcount == 0 {
				continue;
			}

			let normals: Vec<[f32; 3]> = reader
				.read_normals()
				.map(|it| it.collect())
				.unwrap_or_else(|| vec![[0.0, 1.0, 0.0]; vcount]);

			let uv0s: Vec<[f32; 2]> = reader
				.read_tex_coords(0)
				.map(|it| it.into_f32().collect())
				.unwrap_or_else(|| vec![[0.0, 0.0]; vcount]);

			let indices: Vec<u32> = reader
				.read_indices()
				.map(|it| it.into_u32().collect())
				.unwrap_or_else(|| (0..vcount as u32).collect());

			let tangents: Vec<[f32; 4]> = reader
				.read_tangents()
				.map(|it| it.collect())
				.unwrap_or_else(|| {
					if raw.options.generate_tangents {
						compute_tangents(&raw_positions, &normals, &uv0s, &indices)
					} else {
						vec![[1.0, 0.0, 0.0, 1.0]; vcount]
					}
				});

			let uv1s: Option<Vec<VertexUv1>> = reader
				.read_tex_coords(1)
				.map(|it| it.into_f32().map(|uv1| VertexUv1 { uv1 }).collect());

			let colors: Vec<[u8; 4]> = reader
				.read_colors(0)
				.map(|it| it.into_rgba_u8().collect())
				.unwrap_or_else(|| vec![[255, 255, 255, 255]; vcount]);

			let skin: Option<Vec<VertexSkin>> = match (reader.read_joints(0), reader.read_weights(0)) {
				(Some(j_iter), Some(w_iter)) => {
					let joints: Vec<[u16; 4]> = j_iter.into_u16().collect();
					let weights: Vec<[f32; 4]> = w_iter.into_f32().collect();
					Some(
						joints
							.into_iter()
							.zip(weights)
							.map(|(j, w)| VertexSkin {
								joints: j,
								weights: pack_weights_u8(w),
							})
							.collect(),
					)
				}
				_ => None,
			};

			let gpu_positions: Vec<Position> = raw_positions.into_iter().map(|pos| Position { pos }).collect();
			let gpu_attrs: Vec<VertexAttr> = (0..vcount)
				.map(|i| VertexAttr {
					normal_oct: encode_oct_snorm16(normals[i]),
					tangent_oct: encode_oct_snorm16([tangents[i][0], tangents[i][1], tangents[i][2]]),
					uv: uv0s[i],
					color: colors[i],
				})
				.collect();

			let sub_name = if mesh_name.is_empty() {
				format!("mesh_{}_{}", mesh.index(), prim_idx)
			} else if mesh.primitives().len() == 1 {
				mesh_name.to_string()
			} else {
				format!("{mesh_name}_{prim_idx}")
			};

			let material_index = prim.material().index().unwrap_or(0) as u32;
			let sub_idx = writer.add_submesh(SubmeshInput {
				name: &sub_name,
				material_index,
				positions: &gpu_positions,
				attributes: &gpu_attrs,
				uv1: uv1s.as_deref(),
				skin: skin.as_deref(),
				indices: &indices,
			});
			sub_indices.push(sub_idx);
		}

		mesh_to_submeshes.insert(mesh.index(), sub_indices);
	}

	// 4. Node hiyerarşisi
	let mut parent_map: HashMap<usize, u32> = HashMap::new();
	for node in document.nodes() {
		for child in node.children() {
			parent_map.insert(child.index(), node.index() as u32);
		}
	}

	for node in document.nodes() {
		let (t, r, s) = node.transform().decomposed();
		let submesh_indices = node
			.mesh()
			.and_then(|m| mesh_to_submeshes.get(&m.index()).cloned())
			.unwrap_or_default();

		writer.add_node(NodeDesc {
			name: node.name().map(str::to_string).unwrap_or_else(|| format!("node_{}", node.index())),
			parent: parent_map.get(&node.index()).copied(),
			translation: [t[0] * raw.scale, t[1] * raw.scale, t[2] * raw.scale],
			rotation: r,
			scale: s,
			submesh_indices,
			skin_index: node.skin().map(|sk| sk.index() as u32),
		});
	}

	// 5. Skin'ler
	for skin in document.skins() {
		let joint_node_indices: Vec<u32> = skin.joints().map(|j| j.index() as u32).collect();
		let reader = skin.reader(|b| Some(&buffers[b.index()]));
		let ibms: Vec<[[f32; 4]; 3]> = reader
			.read_inverse_bind_matrices()
			.map(|it| {
				it.map(|m| {
					// glTF sütun-büyük 4x4 -> satır-büyük 3x4
					[
						[m[0][0], m[1][0], m[2][0], m[3][0] * raw.scale],
						[m[0][1], m[1][1], m[2][1], m[3][1] * raw.scale],
						[m[0][2], m[1][2], m[2][2], m[3][2] * raw.scale],
					]
				})
				.collect()
			})
			.unwrap_or_else(|| vec![[[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]]; joint_node_indices.len()]);

		writer.add_skin(
			skin.name().map(str::to_string).unwrap_or_else(|| format!("skin_{}", skin.index())),
			joint_node_indices,
			&ibms,
		);
	}

	// 6. Animasyonlar
	struct OwnedChannel {
		node_index: u32,
		path: AnimationPath,
		interpolation: AnimationInterpolation,
		timestamps: Vec<f32>,
		values: Vec<f32>,
	}

	for anim in document.animations() {
		let mut duration: f32 = 0.0;
		let mut chan_storage: Vec<OwnedChannel> = Vec::new();

		for ch in anim.channels() {
			let reader = ch.reader(|b| Some(&buffers[b.index()]));
			let Some(inputs) = reader.read_inputs() else { continue };
			let timestamps: Vec<f32> = inputs.collect();
			if let Some(&last) = timestamps.last() {
				duration = duration.max(last);
			}

			let Some(outputs) = reader.read_outputs() else { continue };
			let (path, values): (AnimationPath, Vec<f32>) = match outputs {
				gltf::animation::util::ReadOutputs::Translations(it) => (
					AnimationPath::Translation,
					it.flat_map(|v| [v[0] * raw.scale, v[1] * raw.scale, v[2] * raw.scale]).collect(),
				),
				gltf::animation::util::ReadOutputs::Rotations(it) => (
					AnimationPath::Rotation,
					it.into_f32().flatten().collect(),
				),
				gltf::animation::util::ReadOutputs::Scales(it) => (
					AnimationPath::Scale,
					it.flatten().collect(),
				),
				gltf::animation::util::ReadOutputs::MorphTargetWeights(_) => continue,
			};

			let interpolation = match ch.sampler().interpolation() {
				gltf::animation::Interpolation::Linear => AnimationInterpolation::Linear,
				gltf::animation::Interpolation::Step => AnimationInterpolation::Step,
				gltf::animation::Interpolation::CubicSpline => AnimationInterpolation::CubicSpline,
			};

			chan_storage.push(OwnedChannel {
				node_index: ch.target().node().index() as u32,
				path,
				interpolation,
				timestamps,
				values,
			});
		}

		let chan_inputs: Vec<AnimationChannelInput<'_>> = chan_storage
			.iter()
			.map(|c| AnimationChannelInput {
				node_index: c.node_index,
				path: c.path,
				interpolation: c.interpolation,
				timestamps: &c.timestamps,
				values: &c.values,
			})
			.collect();

		writer.add_animation(
			anim.name().map(str::to_string).unwrap_or_else(|| format!("anim_{}", anim.index())),
			duration,
			&chan_inputs,
		);
	}

	Ok(())
}


// Primitive

fn cook_primitive(
	canon_root: &Path,
	canon_base: &Path,
	kind: &PrimitiveKind,
	raw: &RawAsset,
	compression: TextureCompression,
	writer: &mut MAssetWriter,
	ext_tex_cache: &mut HashMap<PathBuf, u32>,
) -> Result<(), RawAssetError> {
	let mut materials = vec![MaterialDesc {
		name: "Default".into(),
		..Default::default()
	}];
	apply_material_overrides(
		canon_root,
		canon_base,
		&raw.materials,
		&mut materials,
		raw.options.generate_mipmaps,
		compression,
		writer,
		ext_tex_cache,
	)?;
	for mat in materials {
		writer.add_material(mat);
	}

	let (positions, attrs, indices) = build_primitive_geometry(kind, raw.scale);

	let sub_idx = writer.add_submesh(SubmeshInput {
		name: &raw.name,
		material_index: 0,
		positions: &positions,
		attributes: &attrs,
		uv1: None,
		skin: None,
		indices: &indices,
	});

	writer.add_node(NodeDesc {
		name: raw.name.clone(),
		submesh_indices: vec![sub_idx],
		..Default::default()
	});

	Ok(())
}

fn build_primitive_geometry(kind: &PrimitiveKind, scale: f32) -> (Vec<Position>, Vec<VertexAttr>, Vec<u32>) {
	let mut positions = Vec::new();
	let mut attrs = Vec::new();
	let mut indices = Vec::new();

	let push_quad = |positions: &mut Vec<Position>,
	                 attrs: &mut Vec<VertexAttr>,
	                 indices: &mut Vec<u32>,
	                 corners: [[f32; 3]; 4],
	                 normal: [f32; 3],
	                 tangent: [f32; 3]| {
		let base = positions.len() as u32;
		let uvs = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
		let n_oct = encode_oct_snorm16(normal);
		let t_oct = encode_oct_snorm16(tangent);
		for i in 0..4 {
			positions.push(Position {
				pos: [corners[i][0] * scale, corners[i][1] * scale, corners[i][2] * scale],
			});
			attrs.push(VertexAttr {
				normal_oct: n_oct,
				tangent_oct: t_oct,
				uv: uvs[i],
				color: [255, 255, 255, 255],
			});
		}
		indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
	};

	match *kind {
		PrimitiveKind::Box { size } => {
			let (hx, hy, hz) = (size[0] * 0.5, size[1] * 0.5, size[2] * 0.5);
			// +Z
			push_quad(&mut positions, &mut attrs, &mut indices, [[-hx, -hy, hz], [hx, -hy, hz], [hx, hy, hz], [-hx, hy, hz]], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]);
			// -Z
			push_quad(&mut positions, &mut attrs, &mut indices, [[hx, -hy, -hz], [-hx, -hy, -hz], [-hx, hy, -hz], [hx, hy, -hz]], [0.0, 0.0, -1.0], [-1.0, 0.0, 0.0]);
			// +Y
			push_quad(&mut positions, &mut attrs, &mut indices, [[-hx, hy, hz], [hx, hy, hz], [hx, hy, -hz], [-hx, hy, -hz]], [0.0, 1.0, 0.0], [1.0, 0.0, 0.0]);
			// -Y
			push_quad(&mut positions, &mut attrs, &mut indices, [[-hx, -hy, -hz], [hx, -hy, -hz], [hx, -hy, hz], [-hx, -hy, hz]], [0.0, -1.0, 0.0], [1.0, 0.0, 0.0]);
			// +X
			push_quad(&mut positions, &mut attrs, &mut indices, [[hx, -hy, hz], [hx, -hy, -hz], [hx, hy, -hz], [hx, hy, hz]], [1.0, 0.0, 0.0], [0.0, 0.0, -1.0]);
			// -X
			push_quad(&mut positions, &mut attrs, &mut indices, [[-hx, -hy, -hz], [-hx, -hy, hz], [-hx, hy, hz], [-hx, hy, -hz]], [-1.0, 0.0, 0.0], [0.0, 0.0, 1.0]);
		}
		PrimitiveKind::Plane { size, double_sided } => {
			let (hx, hz) = (size[0] * 0.5, size[1] * 0.5);
			push_quad(&mut positions, &mut attrs, &mut indices, [[-hx, 0.0, hz], [hx, 0.0, hz], [hx, 0.0, -hz], [-hx, 0.0, -hz]], [0.0, 1.0, 0.0], [1.0, 0.0, 0.0]);
			if double_sided {
				push_quad(&mut positions, &mut attrs, &mut indices, [[-hx, 0.0, -hz], [hx, 0.0, -hz], [hx, 0.0, hz], [-hx, 0.0, hz]], [0.0, -1.0, 0.0], [1.0, 0.0, 0.0]);
			}
		}
		PrimitiveKind::Sphere { radius, segments, rings } => {
			let segs = segments.max(3);
			let rngs = rings.max(2);
			let r = radius * scale;

			for y in 0..=rngs {
				let v = y as f32 / rngs as f32;
				let phi = v * PI;
				let sin_phi = phi.sin();
				let cos_phi = phi.cos();

				for x in 0..=segs {
					let u = x as f32 / segs as f32;
					let theta = u * TAU;
					let nx = sin_phi * theta.cos();
					let ny = cos_phi;
					let nz = sin_phi * theta.sin();

					positions.push(Position { pos: [nx * r, ny * r, nz * r] });
					attrs.push(VertexAttr {
						normal_oct: encode_oct_snorm16([nx, ny, nz]),
						tangent_oct: encode_oct_snorm16([-theta.sin(), 0.0, theta.cos()]),
						uv: [u, v],
						color: [255, 255, 255, 255],
					});
				}
			}

			let stride = segs + 1;
			for y in 0..rngs {
				for x in 0..segs {
					let a = y * stride + x;
					let b = a + stride;
					indices.extend_from_slice(&[a, b, a + 1, a + 1, b, b + 1]);
				}
			}
		}
		PrimitiveKind::Cylinder { radius, height, segments } => {
			let segs = segments.max(3);
			let r = radius * scale;
			let hh = height * 0.5 * scale;

			// Yan yüzey
			let side_base = positions.len() as u32;
			for i in 0..=segs {
				let u = i as f32 / segs as f32;
				let theta = u * TAU;
				let (ct, st) = (theta.cos(), theta.sin());
				let n_oct = encode_oct_snorm16([ct, 0.0, st]);
				let t_oct = encode_oct_snorm16([-st, 0.0, ct]);

				positions.push(Position { pos: [ct * r, -hh, st * r] });
				attrs.push(VertexAttr { normal_oct: n_oct, tangent_oct: t_oct, uv: [u, 0.0], color: [255, 255, 255, 255] });

				positions.push(Position { pos: [ct * r, hh, st * r] });
				attrs.push(VertexAttr { normal_oct: n_oct, tangent_oct: t_oct, uv: [u, 1.0], color: [255, 255, 255, 255] });
			}
			for i in 0..segs {
				let a = side_base + i * 2;
				indices.extend_from_slice(&[a, a + 2, a + 1, a + 1, a + 2, a + 3]);
			}

			// Üst & alt kapaklar
			for &(y, ny) in &[(hh, 1.0f32), (-hh, -1.0f32)] {
				let center = positions.len() as u32;
				let n_oct = encode_oct_snorm16([0.0, ny, 0.0]);
				let t_oct = encode_oct_snorm16([1.0, 0.0, 0.0]);
				positions.push(Position { pos: [0.0, y, 0.0] });
				attrs.push(VertexAttr { normal_oct: n_oct, tangent_oct: t_oct, uv: [0.5, 0.5], color: [255, 255, 255, 255] });

				for i in 0..=segs {
					let theta = (i as f32 / segs as f32) * TAU;
					let (ct, st) = (theta.cos(), theta.sin());
					positions.push(Position { pos: [ct * r, y, st * r] });
					attrs.push(VertexAttr {
						normal_oct: n_oct,
						tangent_oct: t_oct,
						uv: [0.5 + ct * 0.5, 0.5 + st * 0.5],
						color: [255, 255, 255, 255],
					});
				}
				for i in 0..segs {
					if ny > 0.0 {
						indices.extend_from_slice(&[center, center + 1 + i + 1, center + 1 + i]);
					} else {
						indices.extend_from_slice(&[center, center + 1 + i, center + 1 + i + 1]);
					}
				}
			}
		}
	}

	(positions, attrs, indices)
}


// Materyal ve Doku Yardımcıları

#[allow(clippy::too_many_arguments)]
fn apply_material_overrides(
	canon_root: &Path,
	base_dir: &Path,
	overrides: &[RawMaterial],
	materials: &mut Vec<MaterialDesc>,
	generate_mipmaps: bool,
	compression: TextureCompression,
	writer: &mut MAssetWriter,
	ext_tex_cache: &mut HashMap<PathBuf, u32>,
) -> Result<(), RawAssetError> {
	for (ov_idx, ov) in overrides.iter().enumerate() {
		let target_idx = if let Some(target_name) = &ov.target {
			materials.iter().position(|m| &m.name == target_name)
		} else if ov_idx < materials.len() {
			Some(ov_idx)
		} else {
			None
		};

		let base_color_tex = load_optional_ext_tex(
			canon_root,
			base_dir,
			ov.base_color_texture.as_deref(),
			true,
			generate_mipmaps,
			compression,
			writer,
			ext_tex_cache,
		)?;
		let normal_tex = load_optional_ext_tex(
			canon_root,
			base_dir,
			ov.normal_texture.as_deref(),
			false,
			generate_mipmaps,
			compression,
			writer,
			ext_tex_cache,
		)?;
		let mr_tex = load_optional_ext_tex(
			canon_root,
			base_dir,
			ov.metallic_roughness_texture.as_deref(),
			false,
			generate_mipmaps,
			compression,
			writer,
			ext_tex_cache,
		)?;
		let occ_tex = load_optional_ext_tex(
			canon_root,
			base_dir,
			ov.occlusion_texture.as_deref(),
			false,
			generate_mipmaps,
			compression,
			writer,
			ext_tex_cache,
		)?;
		let em_tex = load_optional_ext_tex(
			canon_root,
			base_dir,
			ov.emissive_texture.as_deref(),
			true,
			generate_mipmaps,
			compression,
			writer,
			ext_tex_cache,
		)?;

		if let Some(idx) = target_idx {
			let dst = &mut materials[idx];
			dst.name = ov.name.clone();
			dst.base_color = ov.base_color;
			dst.roughness = ov.roughness;
			dst.metallic = ov.metallic;
			dst.emissive = ov.emissive;
			dst.alpha_mode = ov.alpha_mode;
			dst.alpha_cutoff = ov.alpha_cutoff;
			dst.double_sided = ov.double_sided;
			if base_color_tex.is_some() { dst.base_color_texture = base_color_tex; }
			if normal_tex.is_some() { dst.normal_texture = normal_tex; }
			if mr_tex.is_some() { dst.metallic_roughness_texture = mr_tex; }
			if occ_tex.is_some() { dst.occlusion_texture = occ_tex; }
			if em_tex.is_some() { dst.emissive_texture = em_tex; }
		} else {
			materials.push(MaterialDesc {
				name: ov.name.clone(),
				base_color: ov.base_color,
				roughness: ov.roughness,
				metallic: ov.metallic,
				emissive: ov.emissive,
				alpha_mode: ov.alpha_mode,
				alpha_cutoff: ov.alpha_cutoff,
				double_sided: ov.double_sided,
				base_color_texture: base_color_tex,
				normal_texture: normal_tex,
				metallic_roughness_texture: mr_tex,
				occlusion_texture: occ_tex,
				emissive_texture: em_tex,
			});
		}
	}

	Ok(())
}

#[allow(clippy::too_many_arguments)]
fn load_optional_ext_tex(
	canon_root: &Path,
	base_dir: &Path,
	rel_opt: Option<&str>,
	srgb: bool,
	generate_mipmaps: bool,
	compression: TextureCompression,
	writer: &mut MAssetWriter,
	cache: &mut HashMap<PathBuf, u32>,
) -> Result<Option<u32>, RawAssetError> {
	let Some(rel) = rel_opt else { return Ok(None) };
	let path = resolve_relative_in_project(canon_root, base_dir, rel)?;

	if let Some(&cached_idx) = cache.get(&path) {
		return Ok(Some(cached_idx));
	}

	let dyn_img = image::open(&path).map_err(|e| RawAssetError::Image(format!("{}: {e}", path.display())))?;
	let rgba = dyn_img.to_rgba8();
	let (w, h) = rgba.dimensions();
	let tex_name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| rel.to_string());
	let idx = push_rgba_texture(writer, tex_name, w, h, srgb, rgba.as_raw(), generate_mipmaps, compression);

	cache.insert(path, idx);
	Ok(Some(idx))
}

fn gltf_image_to_rgba8(img: &gltf::image::Data) -> Vec<u8> {
	let pixel_count = (img.width as usize) * (img.height as usize);
	match img.format {
		gltf::image::Format::R8G8B8A8 => img.pixels.clone(),
		gltf::image::Format::R8G8B8 => {
			let mut out = Vec::with_capacity(pixel_count * 4);
			for &[r, g, b] in img.pixels.as_chunks::<3>().0 {
				out.extend_from_slice(&[r, g, b, 255]);
			}
			out
		}
		gltf::image::Format::R8 => {
			let mut out = Vec::with_capacity(pixel_count * 4);
			for &v in &img.pixels {
				out.extend_from_slice(&[v, v, v, 255]);
			}
			out
		}
		gltf::image::Format::R8G8 => {
			let mut out = Vec::with_capacity(pixel_count * 4);
			for &[r, g] in img.pixels.as_chunks::<2>().0 {
				out.extend_from_slice(&[r, g, 0, 255]);
			}
			out
		}
		gltf::image::Format::R16G16B16A16 => {
			let mut out = Vec::with_capacity(pixel_count * 4);
			for &ch in img.pixels.as_chunks::<2>().0 {
				out.push(ch[1]);
			}
			out
		}
		gltf::image::Format::R16G16B16 => {
			let mut out = Vec::with_capacity(pixel_count * 4);
			for &px in img.pixels.as_chunks::<6>().0 {
				out.extend_from_slice(&[px[1], px[3], px[5], 255]);
			}
			out
		}
		gltf::image::Format::R16 => {
			let mut out = Vec::with_capacity(pixel_count * 4);
			for &ch in img.pixels.as_chunks::<2>().0 {
				out.extend_from_slice(&[ch[1], ch[1], ch[1], 255]);
			}
			out
		}
		gltf::image::Format::R16G16 => {
			let mut out = Vec::with_capacity(pixel_count * 4);
			for &px in img.pixels.as_chunks::<4>().0 {
				out.extend_from_slice(&[px[1], px[3], 0, 255]);
			}
			out
		}
		gltf::image::Format::R32G32B32FLOAT => {
			let mut out = Vec::with_capacity(pixel_count * 4);
			for &px in img.pixels.as_chunks::<12>().0 {
				let r = f32::from_le_bytes(px[0..4].try_into().unwrap()).clamp(0.0, 1.0);
				let g = f32::from_le_bytes(px[4..8].try_into().unwrap()).clamp(0.0, 1.0);
				let b = f32::from_le_bytes(px[8..12].try_into().unwrap()).clamp(0.0, 1.0);
				out.extend_from_slice(&[(r * 255.0) as u8, (g * 255.0) as u8, (b * 255.0) as u8, 255]);
			}
			out
		}
		gltf::image::Format::R32G32B32A32FLOAT => {
			let mut out = Vec::with_capacity(pixel_count * 4);
			for &ch in img.pixels.as_chunks::<4>().0 {
				let v = f32::from_le_bytes(ch).clamp(0.0, 1.0);
				out.push((v * 255.0) as u8);
			}
			out
		}
	}
}

#[allow(clippy::too_many_arguments)]
fn push_rgba_texture(
	writer: &mut MAssetWriter,
	name: String,
	width: u32,
	height: u32,
	srgb: bool,
	mip0: &[u8],
	generate_mipmaps: bool,
	compression: TextureCompression,
) -> u32 {
	// 1. Önce sıkıştırmasız RGBA8 mip zincirini üret
	let mut rgba_mips: Vec<(u32, u32, Vec<u8>)> = vec![(width, height, mip0.to_vec())];
	if generate_mipmaps && (width > 1 || height > 1) {
		let (mut w, mut h) = (width, height);
		while w > 1 || h > 1 {
			let nw = (w / 2).max(1);
			let nh = (h / 2).max(1);
			let prev = &rgba_mips.last().unwrap().2;
			let mut next = vec![0u8; (nw * nh * 4) as usize];

			for y in 0..nh {
				for x in 0..nw {
					let sx0 = (x * 2).min(w - 1);
					let sx1 = (x * 2 + 1).min(w - 1);
					let sy0 = (y * 2).min(h - 1);
					let sy1 = (y * 2 + 1).min(h - 1);

					let i00 = ((sy0 * w + sx0) * 4) as usize;
					let i10 = ((sy0 * w + sx1) * 4) as usize;
					let i01 = ((sy1 * w + sx0) * 4) as usize;
					let i11 = ((sy1 * w + sx1) * 4) as usize;
					let dst = ((y * nw + x) * 4) as usize;

					for c in 0..4 {
						let sum = prev[i00 + c] as u16 + prev[i10 + c] as u16 + prev[i01 + c] as u16 + prev[i11 + c] as u16;
						next[dst + c] = (sum / 4) as u8;
					}
				}
			}

			rgba_mips.push((nw, nh, next));
			w = nw;
			h = nh;
		}
	}

	// 2. İstenen hedefe göre blok sıkıştırma uygula (compress feature aktifse)
	#[cfg(feature = "compress")]
	match compression {
		TextureCompression::Bc7 => {
			let format = if srgb { TextureFormat::Bc7Srgb } else { TextureFormat::Bc7Unorm };
			let compressed: Vec<Vec<u8>> = rgba_mips
				.iter()
				.map(|(w, h, data)| compress_rgba_bc7(*w, *h, data))
				.collect();
			let refs: Vec<&[u8]> = compressed.iter().map(Vec::as_slice).collect();
			return writer.add_texture(name, width, height, format, &refs);
		}
		TextureCompression::Astc4x4 => {
			let format = if srgb {
				TextureFormat::Astc4x4Srgb
			} else {
				TextureFormat::Astc4x4Unorm
			};
			let compressed: Vec<Vec<u8>> = rgba_mips
				.iter()
				.map(|(w, h, data)| compress_rgba_astc4x4(*w, *h, data, srgb))
				.collect();
			let refs: Vec<&[u8]> = compressed.iter().map(Vec::as_slice).collect();
			return writer.add_texture(name, width, height, format, &refs);
		}
		TextureCompression::None => {}
	}

	#[cfg(not(feature = "compress"))]
	let _ = compression;

	let format = if srgb { TextureFormat::Rgba8Srgb } else { TextureFormat::Rgba8Unorm };
	let refs: Vec<&[u8]> = rgba_mips.iter().map(|(_, _, b)| b.as_slice()).collect();
	writer.add_texture(name, width, height, format, &refs)
}

#[cfg(feature = "compress")]
fn pad_rgba_to_multiple_of_4(width: u32, height: u32, rgba: &[u8]) -> (u32, u32, std::borrow::Cow<'_, [u8]>) {
	let pw = width.div_ceil(4) * 4;
	let ph = height.div_ceil(4) * 4;
	if pw == width && ph == height {
		return (pw, ph, std::borrow::Cow::Borrowed(rgba));
	}
	let mut out = vec![0u8; (pw * ph * 4) as usize];
	for y in 0..ph {
		let sy = y.min(height - 1);
		for x in 0..pw {
			let sx = x.min(width - 1);
			let src = ((sy * width + sx) * 4) as usize;
			let dst = ((y * pw + x) * 4) as usize;
			out[dst..dst + 4].copy_from_slice(&rgba[src..src + 4]);
		}
	}
	(pw, ph, std::borrow::Cow::Owned(out))
}

#[cfg(feature = "compress")]
fn compress_rgba_bc7(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
	let (pw, ph, padded) = pad_rgba_to_multiple_of_4(width, height, rgba);
	let surface = intel_tex_2::RgbaSurface {
		data: padded.as_ref(),
		width: pw,
		height: ph,
		stride: pw * 4,
	};
	intel_tex_2::bc7::compress_blocks(&intel_tex_2::bc7::alpha_ultra_fast_settings(), &surface)
}

#[cfg(feature = "compress")]
fn compress_rgba_astc4x4(width: u32, height: u32, rgba: &[u8], srgb: bool) -> Vec<u8> {
	let profile = if srgb {
		ctt_astcenc::Profile::LdrSrgb
	} else {
		ctt_astcenc::Profile::Ldr
	};
	let config = ctt_astcenc::config_init(
		profile,
		4,
		4,
		1,
		ctt_astcenc::Preset::Fast,
		ctt_astcenc::Flags::USE_DECODE_UNORM8,
	)
	.expect("astcenc config_init failed");
	let mut ctx = ctt_astcenc::Context::new(&config).expect("astcenc context creation failed");

	let mut slice_ptr = rgba.as_ptr() as *mut std::ffi::c_void;
	let mut img = ctt_astcenc::bindings::astcenc_image {
		dim_x: width,
		dim_y: height,
		dim_z: 1,
		data_type: ctt_astcenc::bindings::astcenc_type_ASTCENC_TYPE_U8,
		data: &mut slice_ptr as *mut *mut std::ffi::c_void,
	};

	let blocks_x = width.div_ceil(4) as usize;
	let blocks_y = height.div_ceil(4) as usize;
	let mut out = vec![0u8; blocks_x * blocks_y * 16];

	ctx.compress(&mut img, ctt_astcenc::Swizzle::default(), &mut out)
		.expect("astcenc compress failed");
	out
}


// Sıkıştırma Yardımcıları

fn encode_oct_snorm16(v: [f32; 3]) -> [i16; 2] {
	let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
	let (x, y, z) = if len > 1e-6 {
		(v[0] / len, v[1] / len, v[2] / len)
	} else {
		(0.0, 1.0, 0.0)
	};

	let l1 = x.abs() + y.abs() + z.abs();
	let mut ox = x / l1;
	let mut oy = y / l1;

	if z < 0.0 {
		let old_x = ox;
		ox = (1.0 - oy.abs()) * if old_x >= 0.0 { 1.0 } else { -1.0 };
		oy = (1.0 - old_x.abs()) * if oy >= 0.0 { 1.0 } else { -1.0 };
	}

	[
		(ox.clamp(-1.0, 1.0) * 32767.0).round() as i16,
		(oy.clamp(-1.0, 1.0) * 32767.0).round() as i16,
	]
}

fn build_orm_rgba8(occ_img: Option<&gltf::image::Data>, mr_img: Option<&gltf::image::Data>) -> (u32, u32, Vec<u8>) {
	let primary = mr_img.or(occ_img).expect("at least one of occ_img or mr_img must be Some");
	let (w, h) = (primary.width, primary.height);
	let pixel_count = (w as usize) * (h as usize);

	let occ_rgba = occ_img.map(gltf_image_to_rgba8);
	let mr_rgba = mr_img.map(gltf_image_to_rgba8);

	let mut out = Vec::with_capacity(pixel_count * 4);
	for i in 0..pixel_count {
		let r = occ_rgba
			.as_ref()
			.and_then(|buf| {
				if occ_img.is_some_and(|o| o.width == w && o.height == h) {
					buf.get(i * 4).copied()
				} else {
					let o = occ_img?;
					let x = (i % w as usize) * (o.width as usize) / (w as usize);
					let y = (i / w as usize) * (o.height as usize) / (h as usize);
					buf.get((y * o.width as usize + x) * 4).copied()
				}
			})
			.unwrap_or(255);
		let g = mr_rgba.as_ref().and_then(|buf| buf.get(i * 4 + 1).copied()).unwrap_or(255);
		let b = mr_rgba.as_ref().and_then(|buf| buf.get(i * 4 + 2).copied()).unwrap_or(255);
		out.extend_from_slice(&[r, g, b, 255]);
	}
	(w, h, out)
}

fn compute_tangents(positions: &[[f32; 3]], normals: &[[f32; 3]], uvs: &[[f32; 2]], indices: &[u32]) -> Vec<[f32; 4]> {
	let n_verts = positions.len();
	let mut tan_acc = vec![[0.0f32; 3]; n_verts];

	for tri in indices.as_chunks::<3>().0 {
		let (i0, i1, i2) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
		if i0 >= n_verts || i1 >= n_verts || i2 >= n_verts {
			continue;
		}
		let p0 = positions[i0];
		let p1 = positions[i1];
		let p2 = positions[i2];
		let uv0 = uvs[i0];
		let uv1 = uvs[i1];
		let uv2 = uvs[i2];

		let e1 = [p1[0] - p0[0], p1[1] - p0[1], p1[2] - p0[2]];
		let e2 = [p2[0] - p0[0], p2[1] - p0[1], p2[2] - p0[2]];
		let duv1 = [uv1[0] - uv0[0], uv1[1] - uv0[1]];
		let duv2 = [uv2[0] - uv0[0], uv2[1] - uv0[1]];

		let det = duv1[0] * duv2[1] - duv2[0] * duv1[1];
		if det.abs() < 1e-8 {
			continue;
		}
		let inv_det = 1.0 / det;
		let t = [
			inv_det * (duv2[1] * e1[0] - duv1[1] * e2[0]),
			inv_det * (duv2[1] * e1[1] - duv1[1] * e2[1]),
			inv_det * (duv2[1] * e1[2] - duv1[1] * e2[2]),
		];

		for idx in [i0, i1, i2] {
			tan_acc[idx][0] += t[0];
			tan_acc[idx][1] += t[1];
			tan_acc[idx][2] += t[2];
		}
	}

	(0..n_verts)
		.map(|i| {
			let n = normals[i];
			let t = tan_acc[i];
			// Gram-Schmidt orthogonalization: T' = normalize(T - N * dot(N, T))
			let ndt = n[0] * t[0] + n[1] * t[1] + n[2] * t[2];
			let ox = t[0] - n[0] * ndt;
			let oy = t[1] - n[1] * ndt;
			let oz = t[2] - n[2] * ndt;
			let len = (ox * ox + oy * oy + oz * oz).sqrt();
			if len > 1e-6 {
				[ox / len, oy / len, oz / len, 1.0]
			} else {
				fallback_tangent(n)
			}
		})
		.collect()
}

fn fallback_tangent(n: [f32; 3]) -> [f32; 4] {
	let up = if n[1].abs() < 0.999 { [0.0, 1.0, 0.0] } else { [1.0, 0.0, 0.0] };
	// cross(up, n)
	let tx = up[1] * n[2] - up[2] * n[1];
	let ty = up[2] * n[0] - up[0] * n[2];
	let tz = up[0] * n[1] - up[1] * n[0];
	let len = (tx * tx + ty * ty + tz * tz).sqrt().max(1e-6);
	[tx / len, ty / len, tz / len, 1.0]
}

fn pack_weights_u8(w: [f32; 4]) -> [u8; 4] {
	let sum = w[0] + w[1] + w[2] + w[3];
	if sum <= 1e-6 {
		return [255, 0, 0, 0];
	}
	[
		((w[0] / sum).clamp(0.0, 1.0) * 255.0).round() as u8,
		((w[1] / sum).clamp(0.0, 1.0) * 255.0).round() as u8,
		((w[2] / sum).clamp(0.0, 1.0) * 255.0).round() as u8,
		((w[3] / sum).clamp(0.0, 1.0) * 255.0).round() as u8,
	]
}
