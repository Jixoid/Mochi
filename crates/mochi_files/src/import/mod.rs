// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


//! Cooking of project files into the engine's cooked formats (`raw` feature).


use std::collections::HashMap;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::time::SystemTime;

use serde::{Deserialize, Serialize};

use crate::asset_path::{AssetKind, cooked_path, is_project_file, sidecar_path, split_label, view_name};
use crate::mmaterial::{AlphaMode, Material};
use crate::mpost::PostEffect;
use crate::msprite::SpriteSheet;
use crate::mtilemap::{TilemapFile, TilemapSource};
use crate::mtimeline::Timeline;
use crate::mmesh::{
	AnimationChannelInput, AnimationInterpolation, AnimationPath, MeshWriter, NodeDesc, Position, SubmeshInput, VertexAttr, VertexSkin,
	VertexUv1,
};
use crate::mshader::ShaderFile;
use crate::qw;
use crate::mtexture::{TextureFormat, write_texture};
use crate::primitive::encode_oct_snorm16;


mod gltf;
mod rename;
mod shader;
mod texture;

pub use shader::has_entry_point;
pub use rename::{MoveReport, move_asset, rename_references};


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


/// Import settings of a file, read from its optional sidecar (`models/car.glb.meta.ron`); each kind of file uses the
/// settings that apply to it.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct ImportSettings {
	/// Models: uniform scale applied to the geometry.
	pub scale: f32,
	/// Models: the axis the model faces; glTF models face +Z by convention. Cooking turns them to the engine's -Z.
	pub forward: ModelForward,
	/// Models: glTF meshes left out by name.
	pub exclude_meshes: Vec<String>,
	/// Models: compute tangents for meshes that have none.
	pub generate_tangents: bool,
	/// Images and model textures.
	pub generate_mipmaps: bool,
	/// Images and model textures: block compression, which blurs the colors of pixel art.
	pub compress: bool,
}

impl Default for ImportSettings {
	fn default() -> Self {
		Self {
			scale: 1.0,
			forward: ModelForward::default(),
			exclude_meshes: Vec::new(),
			generate_tangents: true,
			generate_mipmaps: true,
			compress: true,
		}
	}
}

impl ImportSettings {
	/// The settings of `source` (project-relative), defaults when it has no sidecar.
	pub fn load(project_dir: &Path, source: &str) -> Result<Self, ImportError> {
		match fs::read_to_string(project_dir.join(sidecar_path(source))) {
			Ok(text) => ron::from_str(&text).map_err(|e| ImportError::Ron(sidecar_path(source), e)),
			Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
			Err(e) => Err(e.into()),
		}
	}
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

	pub(crate) fn codec_id(self) -> u16 {
		match self.effective() {
			Self::None => 0,
			Self::Bc7 => 1,
			Self::Astc4x4 => 2,
		}
	}

	/// Whether a cooked texture or mesh file was built with this compression by the current cooker.
	pub fn matches_cooked_file(self, path: &Path) -> bool {
		use std::io::Read;
		let mut header = [0u8; crate::HEADER_PROBE_SIZE];
		fs::File::open(path).and_then(|mut f| f.read_exact(&mut header)).is_ok() && crate::cooked_codec(&header) == Some(self.codec_id())
	}
}


#[derive(Debug)]
pub enum ImportError {
	PathOutsideProject(String),
	NotFound(String),
	NotImportable(String),
	Io(std::io::Error),
	Ron(String, ron::error::SpannedError),
	Gltf(String),
	Image(String),
	Shader(String),
	Material(String),
	PostEffect(String),
	SpriteSheet(String),
	Tilemap(String),
	Timeline(String),
}

impl std::fmt::Display for ImportError {
	fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		match self {
			Self::PathOutsideProject(p) => write!(f, "path escapes the project directory: '{p}'"),
			Self::NotFound(p) => write!(f, "file not found: '{p}'"),
			Self::NotImportable(p) => write!(f, "'{p}' is not a file the asset pipeline cooks"),
			Self::Io(e) => write!(f, "IO error: {e}"),
			Self::Ron(p, e) => write!(f, "invalid '{p}': {e}"),
			Self::Gltf(e) => write!(f, "glTF import error: {e}"),
			Self::Image(e) => write!(f, "image decode error: {e}"),
			Self::Shader(e) => write!(f, "shader compile error: {e}"),
			Self::Material(e) => write!(f, "material error: {e}"),
			Self::PostEffect(e) => write!(f, "post effect error: {e}"),
			Self::SpriteSheet(e) => write!(f, "sprite sheet error: {e}"),
			Self::Tilemap(e) => write!(f, "tilemap error: {e}"),
			Self::Timeline(e) => write!(f, "timeline error: {e}"),
		}
	}
}

impl std::error::Error for ImportError {}

impl From<std::io::Error> for ImportError {
	fn from(e: std::io::Error) -> Self {
		Self::Io(e)
	}
}


/// A cooked file: its path under the target directory and its bytes.
pub struct CookedFile {
	pub path: String,
	pub bytes: Vec<u8>,
}

/// Whether `source` (a project-relative path) is cooked by [`cook`].
pub fn is_cookable(source: &str) -> bool {
	split_label(source).1.is_none()
		&& matches!(AssetKind::of(source), Some(AssetKind::Mesh | AssetKind::Material | AssetKind::Texture | AssetKind::Shader | AssetKind::PostEffect | AssetKind::SpriteSheet | AssetKind::Tilemap | AssetKind::Timeline))
}

/// Cooks a project file. Models also produce their materials and textures (`car.glb#material0`).
pub fn cook(project_dir: &Path, source: &str, compression: TextureCompression) -> Result<Vec<CookedFile>, ImportError> {
	if !is_cookable(source) {
		return Err(ImportError::NotImportable(source.to_string()));
	}
	let root = fs::canonicalize(project_dir).map_err(|_| ImportError::NotFound(project_dir.display().to_string()))?;
	let path = resolve_in_project(&root, &root, source)?;
	let settings = ImportSettings::load(&root, source)?;
	let single = |bytes| Ok(vec![CookedFile { path: cooked_path(source), bytes }]);
	match AssetKind::of(source) {
		Some(AssetKind::Texture) => single(texture::cook_image(&path, &settings, compression)?),
		Some(AssetKind::Shader) => single(shader::cook_shader(&path, source, &root.join("target/shader_library"))?),
		Some(AssetKind::Material) => single(read_material(&root, source)?.cooked().to_bytes()),
		Some(AssetKind::PostEffect) => single(read_post_effect(&root, source)?.cooked().to_bytes()),
		Some(AssetKind::SpriteSheet) => single(read_sprite_sheet(&root, source)?.to_bytes()),
		Some(AssetKind::Tilemap) => single(read_tilemap(&root, source)?.to_bytes()),
		Some(AssetKind::Timeline) => single(read_timeline(&root, source)?.to_bytes()),
		_ => gltf::cook_gltf(&root, &path, source, &settings, compression),
	}
}

/// Project files `source` needs cooked along with it (a material's textures and shader, a post effect's shaders, a sprite sheet's images,
/// a tilemap's sheet, what a timeline plays).
pub fn dependencies(project_dir: &Path, source: &str) -> Vec<String> {
	let files: Vec<String> = match AssetKind::of(source) {
		Some(AssetKind::Material) => read_material(project_dir, source).map(|m| m.files().into_iter().map(str::to_string).collect()),
		Some(AssetKind::PostEffect) => read_post_effect(project_dir, source).map(|e| e.files().into_iter().map(str::to_string).collect()),
		Some(AssetKind::SpriteSheet) => read_sprite_sheet(project_dir, source).map(|s| s.files().into_iter().map(str::to_string).collect()),
		Some(AssetKind::Tilemap) => read_tilemap(project_dir, source).map(|t| vec![t.sheet]),
		Some(AssetKind::Timeline) => read_timeline(project_dir, source).map(|t| t.files().into_iter().map(str::to_string).collect()),
		_ => return Vec::new(),
	}
	.unwrap_or_default();
	files.iter().filter(|f| is_project_file(f)).map(|f| split_label(f).0.to_string()).collect()
}

/// Whether the cooked files of `source` exist in the current format and are newer than it and its sidecar. A cooked
/// shader also has to be compiled from the modules as they are now.
pub fn is_cooked_current(project_dir: &Path, target_dir: &Path, source: &str, compression: TextureCompression) -> bool {
	let mtime = |p: &Path| fs::metadata(p).and_then(|m| m.modified()).ok();
	let out = target_dir.join(cooked_path(source));
	let Some(cooked) = mtime(&out) else { return false };
	let fresh = |p: &Path| mtime(p).is_none_or(|t| t <= cooked) && cooked <= SystemTime::now();
	let cooked_bytes = || fs::read(&out).ok();
	let source_exists = mtime(&project_dir.join(source)).is_some();
	source_exists
		&& fresh(&project_dir.join(source))
		&& fresh(&project_dir.join(sidecar_path(source)))
		&& match AssetKind::of(source) {
			Some(AssetKind::Texture) => compression.matches_cooked_file(&out),
			Some(AssetKind::Mesh) => {
				let material = fs::read(target_dir.join(cooked_path(&format!("{source}#material0"))));
				compression.matches_cooked_file(&out) && material.ok().is_none_or(|bytes| Material::from_bytes(&bytes).is_ok())
			}
			Some(AssetKind::Shader) => {
				let sources = cooked_bytes().and_then(|bytes| ShaderFile::load(&bytes).ok()).map(|shader| shader.sources);
				qw::changed().is_none_or(|t| t <= cooked) && sources == Some(shader::Sources::of(&project_dir.join(source)).hash)
			}
			Some(AssetKind::Material) => cooked_bytes().is_some_and(|bytes| Material::from_bytes(&bytes).is_ok()),
			Some(AssetKind::PostEffect) => cooked_bytes().is_some_and(|bytes| PostEffect::from_bytes(&bytes).is_ok()),
			Some(AssetKind::SpriteSheet) => cooked_bytes().is_some_and(|bytes| SpriteSheet::from_bytes(&bytes).is_ok()),
			Some(AssetKind::Tilemap) => cooked_bytes().is_some_and(|bytes| TilemapFile::from_bytes(&bytes).is_ok()),
			Some(AssetKind::Timeline) => cooked_bytes().is_some_and(|bytes| Timeline::from_bytes(&bytes).is_ok()),
			_ => true,
		}
}

/// Reads a `.mmaterial.ron` and checks the files it names.
pub fn read_material(project_dir: &Path, source: &str) -> Result<Material, ImportError> {
	let root = fs::canonicalize(project_dir).map_err(|_| ImportError::NotFound(project_dir.display().to_string()))?;
	let text = fs::read_to_string(root.join(source)).map_err(|_| ImportError::NotFound(source.to_string()))?;
	let material: Material = ron::from_str(&text).map_err(|e| ImportError::Ron(source.to_string(), e))?;
	material.validate().map_err(|e| ImportError::Material(format!("{source}: {e}")))?;
	let check = |file: &Option<String>, kind: AssetKind| -> Result<(), ImportError> {
		let Some(file) = file.as_deref().filter(|f| !f.is_empty()) else { return Ok(()) };
		if AssetKind::of(file) != Some(kind) {
			return Err(ImportError::Material(format!("{source}: '{file}' is not a {} file", kind.name())));
		}
		if view_name(file).is_some() {
			return Ok(());
		}
		resolve_in_project(&root, &root, split_label(file).0).map(|_| ())
	};
	for texture in material.textures() {
		check(texture, AssetKind::Texture)?;
	}
	check(&material.shader, AssetKind::Shader)?;
	Ok(material)
}

/// Reads a `.msprite.ron`, validates it and checks its images exist and hold its frames.
pub fn read_sprite_sheet(project_dir: &Path, source: &str) -> Result<SpriteSheet, ImportError> {
	let root = fs::canonicalize(project_dir).map_err(|_| ImportError::NotFound(project_dir.display().to_string()))?;
	let text = fs::read_to_string(root.join(source)).map_err(|_| ImportError::NotFound(source.to_string()))?;
	let sheet: SpriteSheet = ron::from_str(&text).map_err(|e| ImportError::Ron(source.to_string(), e))?;
	let wrong = |e: String| ImportError::SpriteSheet(format!("{source}: {e}"));
	sheet.validate().map_err(wrong)?;
	for file in sheet.files() {
		if AssetKind::of(file) != Some(AssetKind::Texture) {
			return Err(wrong(format!("'{file}' is not a texture file")));
		}
		resolve_in_project(&root, &root, split_label(file).0)?;
	}
	// The textures of models are no files of their own; those are checked when the sheet is loaded.
	if split_label(&sheet.texture).1.is_none() {
		let (width, height) = image::image_dimensions(root.join(&sheet.texture)).map_err(|e| ImportError::Image(format!("{}: {e}", sheet.texture)))?;
		for clip in &sheet.clips {
			sheet.clip_regions(clip, width, height).map_err(wrong)?;
		}
	}
	Ok(sheet)
}

/// Reads a `.mtilemap.ron` and checks its tiles against its sprite sheet.
pub fn read_tilemap(project_dir: &Path, source: &str) -> Result<TilemapFile, ImportError> {
	let root = fs::canonicalize(project_dir).map_err(|_| ImportError::NotFound(project_dir.display().to_string()))?;
	let text = fs::read_to_string(root.join(source)).map_err(|_| ImportError::NotFound(source.to_string()))?;
	let map: TilemapSource = ron::from_str(&text).map_err(|e| ImportError::Ron(source.to_string(), e))?;
	let wrong = |e: String| ImportError::Tilemap(format!("{source}: {e}"));
	let map = map.parse().map_err(wrong)?;
	if AssetKind::of(&map.sheet) != Some(AssetKind::SpriteSheet) {
		return Err(wrong(format!("'{}' is not a sprite sheet", map.sheet)));
	}
	resolve_in_project(&root, &root, &map.sheet)?;
	let sheet = read_sprite_sheet(&root, &map.sheet)?;
	if split_label(&sheet.texture).1.is_none() {
		let (width, height) = image::image_dimensions(root.join(&sheet.texture)).map_err(|e| ImportError::Image(format!("{}: {e}", sheet.texture)))?;
		let [columns, rows] = sheet.grid.count(width, height);
		map.check_tiles(columns * rows, sheet.grid.cell[0] == sheet.grid.cell[1]).map_err(wrong)?;
	}
	Ok(map)
}

/// Reads a `.mtimeline.ron`, validates it and checks its files exist.
pub fn read_timeline(project_dir: &Path, source: &str) -> Result<Timeline, ImportError> {
	let root = fs::canonicalize(project_dir).map_err(|_| ImportError::NotFound(project_dir.display().to_string()))?;
	let text = fs::read_to_string(root.join(source)).map_err(|_| ImportError::NotFound(source.to_string()))?;
	let timeline: Timeline = ron::from_str(&text).map_err(|e| ImportError::Ron(source.to_string(), e))?;
	timeline.validate().map_err(|e| ImportError::Timeline(format!("{source}: {e}")))?;
	if let Some(sound) = timeline.sounds.iter().find(|s| AssetKind::of(&s.path) != Some(AssetKind::Audio)) {
		return Err(ImportError::Timeline(format!("{source}: '{}' is not a sound file", sound.path)));
	}
	for file in timeline.files().into_iter().filter(|f| is_project_file(f)) {
		resolve_in_project(&root, &root, split_label(file).0)?;
	}
	Ok(timeline)
}

/// Reads a `.mpost.ron`, validates it and checks its shaders exist.
pub fn read_post_effect(project_dir: &Path, source: &str) -> Result<PostEffect, ImportError> {
	let root = fs::canonicalize(project_dir).map_err(|_| ImportError::NotFound(project_dir.display().to_string()))?;
	let text = fs::read_to_string(root.join(source)).map_err(|_| ImportError::NotFound(source.to_string()))?;
	let effect: PostEffect = ron::from_str(&text).map_err(|e| ImportError::Ron(source.to_string(), e))?;
	effect.validate().map_err(|e| ImportError::PostEffect(format!("{source}: {e}")))?;
	// Engine shaders are built into the engine.
	for shader in effect.files().into_iter().filter(|s| is_project_file(s)) {
		resolve_in_project(&root, &root, split_label(shader).0)?;
	}
	Ok(effect)
}


fn resolve_in_project(root: &Path, base_dir: &Path, rel: &str) -> Result<PathBuf, ImportError> {
	let rel_path = Path::new(rel);
	if !rel_path.components().all(|c| matches!(c, Component::Normal(_) | Component::CurDir | Component::ParentDir)) {
		return Err(ImportError::PathOutsideProject(rel.to_string()));
	}
	let joined = base_dir.join(rel_path);
	match fs::canonicalize(&joined) {
		Ok(canon) if canon.starts_with(root) => Ok(canon),
		Ok(_) => Err(ImportError::PathOutsideProject(rel.to_string())),
		Err(_) => Err(ImportError::NotFound(rel.to_string())),
	}
}

fn validate_gltf_external_uris(canon_root: &Path, gltf_path: &Path) -> Result<(), ImportError> {
	let gltf_dir = gltf_path.parent().unwrap_or(canon_root);
	let doc = ::gltf::Gltf::open(gltf_path).map_err(|e| ImportError::Gltf(e.to_string()))?;

	for buffer in doc.buffers() {
		if let ::gltf::buffer::Source::Uri(uri) = buffer.source()
			&& !uri.starts_with("data:")
		{
			resolve_in_project(canon_root, gltf_dir, uri)?;
		}
	}

	for img in doc.images() {
		if let ::gltf::image::Source::Uri { uri, .. } = img.source()
			&& !uri.starts_with("data:")
		{
			resolve_in_project(canon_root, gltf_dir, uri)?;
		}
	}

	Ok(())
}
