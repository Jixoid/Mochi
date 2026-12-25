// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


/// What a project file (or a labeled part of one, `models/car.glb#material0`) is used as.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AssetKind {
	Scene,
	Prefab,
	Mesh,
	Material,
	Texture,
	Shader,
	PostEffect,
	AnimGraph,
	SpriteSheet,
	Tilemap,
	Timeline,
	Script,
	Audio,
	Font,
}

/// Image files cooked into `.mtexture`.
pub const IMAGE_EXTENSIONS: [&str; 6] = ["png", "jpg", "jpeg", "tga", "bmp", "hdr"];
/// Model files cooked into `.mmesh` and the materials and textures they carry.
pub const MODEL_EXTENSIONS: [&str; 2] = ["glb", "gltf"];
pub const AUDIO_EXTENSIONS: [&str; 4] = ["wav", "ogg", "mp3", "flac"];
pub const FONT_EXTENSIONS: [&str; 2] = ["ttf", "otf"];

impl AssetKind {
	const NAMES: [(Self, &'static str); 14] = [
		(Self::Scene, "scene"),
		(Self::Prefab, "prefab"),
		(Self::Mesh, "mesh"),
		(Self::Material, "material"),
		(Self::Texture, "texture"),
		(Self::Shader, "shader"),
		(Self::PostEffect, "post"),
		(Self::AnimGraph, "animgraph"),
		(Self::SpriteSheet, "spritesheet"),
		(Self::Tilemap, "tilemap"),
		(Self::Timeline, "timeline"),
		(Self::Script, "script"),
		(Self::Audio, "audio"),
		(Self::Font, "font"),
	];

	/// The kind named in a `#[reflect(asset = "...")]` attribute.
	pub fn from_name(name: &str) -> Option<Self> {
		Self::NAMES.iter().find(|(_, n)| *n == name).map(|(k, _)| *k)
	}

	pub fn name(self) -> &'static str {
		Self::NAMES.iter().find(|(k, _)| *k == self).map_or("", |(_, n)| n)
	}

	pub fn of(path: &str) -> Option<Self> {
		if view_name(path).is_some() {
			return Some(Self::Texture);
		}
		if let (file, Some(label)) = split_label(path) {
			return match Self::of(file)? {
				Self::Mesh => label_kind(label),
				Self::Shader => (!label.is_empty()).then_some(Self::Shader),
				_ => None,
			};
		}
		let lower = path.to_ascii_lowercase();
		let ext = |list: &[&str]| lower.rsplit_once('.').is_some_and(|(_, e)| list.contains(&e));
		let kind = if lower.ends_with(".mscene.ron") {
			Self::Scene
		} else if lower.ends_with(".mprefab.ron") {
			Self::Prefab
		} else if lower.ends_with(".mmaterial.ron") {
			Self::Material
		} else if lower.ends_with(".mshader.ron") || is_shader_code(&lower) {
			Self::Shader
		} else if lower.ends_with(".mpost.ron") {
			Self::PostEffect
		} else if lower.ends_with(".manimgraph.ron") {
			Self::AnimGraph
		} else if lower.ends_with(".msprite.ron") {
			Self::SpriteSheet
		} else if lower.ends_with(".mtilemap.ron") {
			Self::Tilemap
		} else if lower.ends_with(".mtimeline.ron") {
			Self::Timeline
		} else if lower.ends_with(".qw") {
			Self::Script
		} else if ext(&IMAGE_EXTENSIONS) {
			Self::Texture
		} else if ext(&MODEL_EXTENSIONS) {
			Self::Mesh
		} else if ext(&AUDIO_EXTENSIONS) {
			Self::Audio
		} else if ext(&FONT_EXTENSIONS) {
			Self::Font
		} else {
			return None;
		};
		Some(kind)
	}

	/// Extension of the cooked file, for kinds cooked by the asset pipeline.
	fn cooked_extension(self) -> Option<&'static str> {
		match self {
			Self::Mesh => Some("mmesh"),
			Self::Material => Some("mmaterial"),
			Self::Texture => Some("mtexture"),
			Self::Shader => Some("mshader"),
			Self::PostEffect => Some("mpost"),
			Self::SpriteSheet => Some("msprite"),
			Self::Tilemap => Some("mtilemap"),
			Self::Timeline => Some("mtimeline"),
			_ => None,
		}
	}
}

/// QW files in a `shaders` folder, or a folder in it, are shader code; other QW files are scripts.
fn is_shader_code(path: &str) -> bool {
	path.ends_with(".qw") && path.rsplit(['/', '\\']).skip(1).any(|folder| folder == "shaders")
}

fn label_kind(label: &str) -> Option<AssetKind> {
	let index = |prefix: &str| label.strip_prefix(prefix).is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
	if index("material") {
		Some(AssetKind::Material)
	} else if index("image") || index("orm") {
		Some(AssetKind::Texture)
	} else {
		None
	}
}

/// Splits `models/car.glb#material0` or `shaders/cloth.qw#wave` into the file and the label of a part of it.
pub fn split_label(path: &str) -> (&str, Option<&str>) {
	match path.split_once('#') {
		Some((file, label)) => (file, Some(label)),
		None => (path, None),
	}
}

/// The name in the path of a `SubViewport`'s image (`view://map`).
pub fn view_name(path: &str) -> Option<&str> {
	path.strip_prefix("view://")
}

/// Whether `path` names a file of the project, not one of the engine or an image that is made while the game runs.
pub fn is_project_file(path: &str) -> bool {
	!path.starts_with("engine://") && view_name(path).is_none()
}

/// The cooked file of a project path: own text formats drop `.ron` (`a.mmaterial.ron` -> `a.mmaterial`), imported
/// files gain the cooked extension (`smoke.png` -> `smoke.png.mtexture`), labeled parts get their own file
/// (`car.glb#material0` -> `car.glb.material0.mmaterial`), entry points of a shader keep their label
/// (`cloth.qw#wave` -> `cloth.qw.mshader#wave`). Other paths are used as they are.
pub fn cooked_path(path: &str) -> String {
	if view_name(path).is_some() {
		return path.to_string();
	}
	if let Some(stripped) = path.strip_suffix(".ron") {
		return stripped.to_string();
	}
	let kind = AssetKind::of(path);
	match (split_label(path), kind.and_then(AssetKind::cooked_extension)) {
		((file, Some(label)), Some(_)) if kind == Some(AssetKind::Shader) => format!("{}#{label}", cooked_path(file)),
		((file, Some(label)), Some(ext)) => format!("{file}.{label}.{ext}"),
		((_, None), Some(ext)) => format!("{path}.{ext}"),
		_ => path.to_string(),
	}
}

/// The project path a cooked file comes from, the inverse of [`cooked_path`] for scenes, prefabs, materials, meshes,
/// textures, shaders, post effects and animation graphs (`models/car.glb.image0.mtexture` -> `models/car.glb#image0`).
pub fn source_path(cooked: &str) -> String {
	if view_name(cooked).is_some() {
		return cooked.to_string();
	}
	if let (file, Some(label)) = split_label(cooked) {
		return format!("{}#{label}", source_path(file));
	}
	for model in MODEL_EXTENSIONS {
		let marker = format!(".{model}.");
		if let Some(at) = cooked.to_ascii_lowercase().rfind(&marker) {
			let (file, rest) = cooked.split_at(at + marker.len() - 1);
			return match rest[1..].split_once('.') {
				Some((label, _)) => format!("{file}#{label}"),
				None => file.to_string(),
			};
		}
	}
	for ext in [".mtexture", ".mmesh", ".mshader"] {
		if let Some(source) = cooked.strip_suffix(ext)
			&& AssetKind::of(source).is_some()
		{
			return source.to_string();
		}
	}
	format!("{cooked}.ron")
}

/// The optional import settings file of an imported file (`models/car.glb.meta.ron`).
pub fn sidecar_path(path: &str) -> String {
	format!("{}.meta.ron", split_label(path).0)
}

/// Path of the baked navmesh that belongs to a scene path (source or cooked).
pub fn navmesh_path_for_scene(scene_path: &str) -> String {
	let path = scene_path.strip_suffix(".ron").unwrap_or(scene_path);
	format!("{}.mnav", path.strip_suffix(".mscene").unwrap_or(path))
}


#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn kinds_and_cooked_paths() {
		let cases = [
			("scenes/main.mscene.ron", Some(AssetKind::Scene), "scenes/main.mscene"),
			("materials/gold.mmaterial.ron", Some(AssetKind::Material), "materials/gold.mmaterial"),
			("textures/smoke.png", Some(AssetKind::Texture), "textures/smoke.png.mtexture"),
			("view://map", Some(AssetKind::Texture), "view://map"),
			("sky/studio.hdr", Some(AssetKind::Texture), "sky/studio.hdr.mtexture"),
			("models/car.glb", Some(AssetKind::Mesh), "models/car.glb.mmesh"),
			("models/car.glb#material2", Some(AssetKind::Material), "models/car.glb.material2.mmaterial"),
			("models/car.glb#image0", Some(AssetKind::Texture), "models/car.glb.image0.mtexture"),
			("shaders/rim.mshader.ron", Some(AssetKind::Shader), "shaders/rim.mshader"),
			("shaders/holo.qw", Some(AssetKind::Shader), "shaders/holo.qw.mshader"),
			("shaders/cloth/silk.qw#wave,paint", Some(AssetKind::Shader), "shaders/cloth/silk.qw.mshader#wave,paint"),
			("shaders/rim.mshader.ron#main", Some(AssetKind::Shader), "shaders/rim.mshader#main"),
			("post/glow.mpost.ron", Some(AssetKind::PostEffect), "post/glow.mpost"),
			("sprites/hero.msprite.ron", Some(AssetKind::SpriteSheet), "sprites/hero.msprite"),
			("maps/one.mtilemap.ron", Some(AssetKind::Tilemap), "maps/one.mtilemap"),
			("scripts/main.qw", Some(AssetKind::Script), "scripts/main.qw"),
			("audio/hit.ogg", Some(AssetKind::Audio), "audio/hit.ogg"),
			("models/car.glb#wheel", None, "models/car.glb#wheel"),
			("textures/a.png#image0", None, "textures/a.png#image0"),
		];
		for (path, kind, cooked) in cases {
			assert_eq!(AssetKind::of(path), kind, "{path}");
			assert_eq!(cooked_path(path), cooked, "{path}");
			if !matches!(kind, None | Some(AssetKind::Script | AssetKind::Audio)) {
				assert_eq!(source_path(cooked), path, "{cooked}");
			}
		}
		assert_eq!(sidecar_path("models/car.glb#material0"), "models/car.glb.meta.ron");
		assert_eq!(navmesh_path_for_scene("scenes/main.mscene.ron"), "scenes/main.mnav");
	}
}
