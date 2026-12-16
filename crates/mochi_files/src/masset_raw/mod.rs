// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::collections::HashMap;
use std::f32::consts::{PI, TAU};
use std::fs;
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::masset::{
	AlphaMode, AnimationChannelInput, AnimationInterpolation, AnimationPath, MAssetWriter, MaterialDesc, NodeDesc, Position,
	ShaderStageKind, SubmeshInput, TextureFormat, VertexAttr, VertexSkin, VertexUv1,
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


#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ModelForward {
	#[default]
	PosZ,
	NegZ,
}

impl ModelForward {
	/// Per-axis signs of the 180° Y turn that maps this forward onto -Z (identity for `NegZ`).
	pub fn axis_signs(self) -> [f32; 3] {
		match self {
			Self::PosZ => [-1.0, 1.0, -1.0],
			Self::NegZ => [1.0, 1.0, 1.0],
		}
	}
}


#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct RawAsset {
	pub name: String,
	pub source: AssetSource,

	#[serde(default = "default_one")]
	pub scale: f32,

	/// Axis the source model faces; glTF models face +Z by convention. Cooking turns them to the engine's -Z forward.
	#[serde(default)]
	pub forward: ModelForward,

	#[serde(default)]
	pub exclude_meshes: Vec<String>,

	/// Boşsa kaynaktaki (GLB/GLTF) materyaller korunur; doluysa override eder veya primitive'e atanır
	#[serde(default)]
	pub materials: Vec<RawMaterial>,

	#[serde(default)]
	pub options: CookOptions,
}

fn default_shader_entry() -> String {
	"main".to_string()
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub enum AssetSource {
	File(String),
	Primitive(PrimitiveKind),
	Hdri(String),
	Shader {
		path: String,
		#[serde(default)]
		stage: ShaderStageKind,
		#[serde(default = "default_shader_entry")]
		entry: String,
	},
	ShaderGraph(String),
	Material,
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
	#[serde(default)]
	pub shader: Option<String>,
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
	Shader(String),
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
			Self::Shader(e) => write!(f, "shader compile error: {e}"),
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
		AssetSource::Shader { path, stage, entry } => {
			let shader_path = resolve_relative_in_project(canon_root, canon_base, path)?;
			cook_shader(&shader_path, &raw.name, *stage, entry, &mut writer)?;
		}
		AssetSource::ShaderGraph(rel_path) => {
			let graph_path = resolve_relative_in_project(canon_root, canon_base, rel_path)?;
			cook_shader_graph(&graph_path, &raw.name, &mut writer)?;
		}
		AssetSource::Material => {
			cook_standalone_material(canon_root, canon_base, raw, compression, &mut writer, &mut ext_tex_cache)?;
		}
	}

	Ok(writer.save())
}

fn cook_standalone_material(
	canon_root: &Path,
	canon_base: &Path,
	raw: &RawAsset,
	compression: TextureCompression,
	writer: &mut MAssetWriter,
	ext_tex_cache: &mut HashMap<PathBuf, u32>,
) -> Result<(), RawAssetError> {
	let mut materials = vec![MaterialDesc {
		name: raw.name.clone(),
		..Default::default()
	}];
	primitive::apply_material_overrides(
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
	Ok(())
}

fn cook_shader(
	shader_path: &Path,
	name: &str,
	stage: ShaderStageKind,
	entry: &str,
	writer: &mut MAssetWriter,
) -> Result<(), RawAssetError> {
	let ext = shader_path
		.extension()
		.and_then(|e| e.to_str())
		.map(|e| e.to_ascii_lowercase())
		.unwrap_or_default();

	let (spirv, dxil): (Vec<u8>, Vec<u8>) = if ext == "spv" {
		(fs::read(shader_path).map_err(RawAssetError::Io)?, Vec::new())
	} else {
		let unique = format!(
			"mochi_shader_{}_{}",
			std::process::id(),
			std::time::SystemTime::now()
				.duration_since(std::time::UNIX_EPOCH)
				.map(|d| d.as_nanos())
				.unwrap_or(0)
		);
		let tmp_dir = std::env::temp_dir().join(unique);
		fs::create_dir_all(&tmp_dir).map_err(RawAssetError::Io)?;
		let out_spv = tmp_dir.join("out.spv");

		let res = if ext == "qw" {
			let out_dir = tmp_dir.join("qw_out");
			fs::create_dir_all(&out_dir).map_err(RawAssetError::Io)?;
			let args = [
				"compile",
				"--path",
				shader_path.to_str().unwrap_or(""),
				"--outdir",
				out_dir.to_str().unwrap_or(""),
				"--target",
				"spirv64-unknown-vulkan",
				"-o",
				out_spv.to_str().unwrap_or(""),
			];
			let cmd_out = match std::process::Command::new("qw").args(args).output() {
				Ok(o) => Ok(o),
				Err(e) if e.kind() == std::io::ErrorKind::NotFound => std::process::Command::new("qw.debug").args(args).output(),
				Err(e) => Err(e),
			};
			let spv_res = match cmd_out {
				Ok(o) if o.status.success() => fs::read(&out_spv).map_err(RawAssetError::Io),
				Ok(o) => Err(RawAssetError::Shader(format!(
					"QW shader compile failed for '{}' ({}): {}",
					shader_path.display(),
					o.status,
					process_output_text(&o)
				))),
				Err(e) => Err(RawAssetError::Shader(format!("Failed to invoke QW compiler: {e}"))),
			};
			spv_res.and_then(|spv| {
				let has_dxc = std::process::Command::new("dxc")
					.arg("--version")
					.output()
					.is_ok_and(|o| o.status.success());
				if !has_dxc {
					return Ok((spv, Vec::new()));
				}
				let out_dxil = tmp_dir.join("out.dxil");
				let out_dir_dxil = tmp_dir.join("qw_out_dxil");
				fs::create_dir_all(&out_dir_dxil).map_err(RawAssetError::Io)?;
				let dxil_args = [
					"compile",
					"--path",
					shader_path.to_str().unwrap_or(""),
					"--outdir",
					out_dir_dxil.to_str().unwrap_or(""),
					"--target",
					"dxil-unknown-directx",
					"-o",
					out_dxil.to_str().unwrap_or(""),
				];
				let dxil_out = match std::process::Command::new("qw").args(dxil_args).output() {
					Ok(o) => Ok(o),
					Err(e) if e.kind() == std::io::ErrorKind::NotFound => std::process::Command::new("qw.debug").args(dxil_args).output(),
					Err(e) => Err(e),
				};
				match dxil_out {
					Ok(o) if o.status.success() => {
						let dxil = fs::read(&out_dxil).map_err(RawAssetError::Io)?;
						Ok((spv, dxil))
					}
					Ok(o) => Err(RawAssetError::Shader(format!(
						"QW DXIL shader compile failed for '{}' ({}): {}",
						shader_path.display(),
						o.status,
						process_output_text(&o)
					))),
					Err(e) => Err(RawAssetError::Shader(format!("Failed to invoke QW compiler for DXIL: {e}"))),
				}
			})
		} else {
			let cmd_out = std::process::Command::new("glslc")
				.args([
					"--target-env=vulkan1.3",
					shader_path.to_str().unwrap_or(""),
					"-o",
					out_spv.to_str().unwrap_or(""),
				])
				.output();
			match cmd_out {
				Ok(o) if o.status.success() => fs::read(&out_spv).map_err(RawAssetError::Io).map(|spv| (spv, Vec::new())),
				Ok(o) => {
					let stderr = String::from_utf8_lossy(&o.stderr);
					Err(RawAssetError::Shader(format!(
						"glslc compile failed for '{}': {}",
						shader_path.display(),
						stderr.trim()
					)))
				}
				Err(e) => Err(RawAssetError::Shader(format!("Failed to invoke glslc: {e}"))),
			}
		};

		let _ = fs::remove_dir_all(&tmp_dir);
		res?
	};

	if spirv.len() < 20 || spirv.len() % 4 != 0 {
		return Err(RawAssetError::Shader(format!(
			"Invalid SPIR-V output for '{}': {} bytes",
			shader_path.display(),
			spirv.len()
		)));
	}

	if dxil.is_empty() {
		writer.add_shader(name, stage, entry, &spirv);
	} else {
		writer.add_shader_with_dxil(name, stage, entry, &spirv, &dxil);
	}
	Ok(())
}

fn cook_shader_graph(graph_path: &Path, name: &str, writer: &mut MAssetWriter) -> Result<(), RawAssetError> {
	let src = fs::read_to_string(graph_path).map_err(RawAssetError::Io)?;
	let graph: crate::shader_graph::ShaderGraph =
		ron::from_str(&src).map_err(|e| RawAssetError::Shader(format!("Invalid .mshader.ron '{}': {e}", graph_path.display())))?;
	let qw_src = graph
		.generate_qw()
		.map_err(|e| RawAssetError::Shader(format!("ShaderGraph codegen failed for '{}': {e}", graph_path.display())))?;

	let unique = format!(
		"mochi_sg_{}_{}",
		std::process::id(),
		std::time::SystemTime::now()
			.duration_since(std::time::UNIX_EPOCH)
			.map(|d| d.as_nanos())
			.unwrap_or(0)
	);
	let tmp_dir = std::env::temp_dir().join(unique);
	fs::create_dir_all(&tmp_dir).map_err(RawAssetError::Io)?;
	let tmp_qw = tmp_dir.join("shader.qw");
	fs::write(&tmp_qw, &qw_src).map_err(RawAssetError::Io)?;
	let res = cook_shader(&tmp_qw, name, ShaderStageKind::Fragment, "main", writer);
	let _ = fs::remove_dir_all(&tmp_dir);
	res
}


// Internal

fn process_output_text(out: &std::process::Output) -> String {
	let stderr = String::from_utf8_lossy(&out.stderr);
	let stdout = String::from_utf8_lossy(&out.stdout);
	match (stderr.trim(), stdout.trim()) {
		("", "") => "<no output>".to_string(),
		(err, "") => err.to_string(),
		("", std) => std.to_string(),
		(err, std) => format!("{err}\n{std}"),
	}
}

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
