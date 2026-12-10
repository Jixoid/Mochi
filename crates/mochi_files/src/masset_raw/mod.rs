// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use std::collections::HashMap;
use std::f32::consts::{PI, TAU};
use std::fs;
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::masset::{
	AlphaMode, AnimationChannelInput, AnimationInterpolation, AnimationPath, MAssetWriter, MaterialDesc, NodeDesc, Position, SubmeshInput,
	TextureFormat, VertexAttr, VertexSkin, VertexUv1,
};


mod gltf_cook;
mod primitive;
mod texture;

use gltf_cook::cook_gltf;
use primitive::cook_primitive;

/// Plain image files cooked as a single sRGB texture asset
const IMAGE_EXTENSIONS: [&str; 5] = ["png", "jpg", "jpeg", "tga", "bmp"];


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
	Hdri(String),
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

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextureCompression {
	None,
	Bc7,
	Astc4x4,
}

impl Default for TextureCompression {
	/// BC7 for desktop GPUs when the block encoders are built in
	fn default() -> Self {
		if cfg!(feature = "compress") { Self::Bc7 } else { Self::None }
	}
}

impl TextureCompression {
	pub fn effective(self) -> Self {
		if cfg!(feature = "compress") { self } else { Self::None }
	}

	fn codec_id(self) -> u16 {
		match self.effective() {
			Self::None => 0,
			Self::Bc7 => 1,
			Self::Astc4x4 => 2,
		}
	}

	/// Whether the cooked `.masset` header was produced with this compression by the current cooker
	pub fn matches_cooked(self, header: &[u8]) -> bool {
		crate::masset::cooked_texture_codec(header) == Some(self.codec_id())
	}

	/// Like [`Self::matches_cooked`], reading the header of a cooked file.
	pub fn matches_cooked_file(self, path: &Path) -> bool {
		use std::io::Read;
		let mut header = [0u8; crate::masset::HEADER_PROBE_SIZE];
		fs::File::open(path).and_then(|mut f| f.read_exact(&mut header)).is_ok() && self.matches_cooked(&header)
	}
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
		compile_str_with_root(&canon_root, base_dir, &ron_src, TextureCompression::default())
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
		compile_str_with_root(&canon_root, &canon_base, ron_src, TextureCompression::default())
	}

	pub fn compile(&self, project_dir: impl AsRef<Path>, base_dir: impl AsRef<Path>) -> Result<Vec<u8>, RawAssetError> {
		let canon_root = canonicalize_project_dir(project_dir.as_ref())?;
		let canon_base = fs::canonicalize(base_dir.as_ref())?;
		if !canon_base.starts_with(&canon_root) {
			return Err(RawAssetError::PathOutsideProject(base_dir.as_ref().display().to_string()));
		}
		compile_raw_with_root(&canon_root, &canon_base, self, TextureCompression::default())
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
	writer.set_texture_codec(compression.codec_id());
	let mut ext_tex_cache: HashMap<PathBuf, u32> = HashMap::new();

	match &raw.source {
		AssetSource::File(rel_path) => {
			let resolved = resolve_relative_in_project(canon_root, canon_base, rel_path)?;
			let is_hdri = resolved
				.extension()
				.and_then(|e| e.to_str())
				.is_some_and(|e| e.eq_ignore_ascii_case("hdr"));
			let is_image = resolved
				.extension()
				.and_then(|e| e.to_str())
				.is_some_and(|e| IMAGE_EXTENSIONS.iter().any(|x| e.eq_ignore_ascii_case(x)));
			if is_hdri {
				texture::cook_hdri(&resolved, &raw.name, &mut writer)?;
			} else if is_image {
				texture::cook_image(&resolved, raw.options.generate_mipmaps, compression, &mut writer)?;
			} else {
				cook_gltf(canon_root, &resolved, raw, compression, &mut writer, &mut ext_tex_cache)?;
			}
		}
		AssetSource::Primitive(kind) => {
			cook_primitive(canon_root, canon_base, kind, raw, compression, &mut writer, &mut ext_tex_cache)?;
		}
		AssetSource::Hdri(rel_path) => {
			let hdri_path = resolve_relative_in_project(canon_root, canon_base, rel_path)?;
			texture::cook_hdri(&hdri_path, &raw.name, &mut writer)?;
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
