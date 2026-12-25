// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::path::{Path, PathBuf};

use nimbus::core::dnd::{DragPayload, DragPreview};
use serde::{Deserialize, Serialize};


pub const DND_KIND_ASSET: &str = "mochi/asset";
pub const DND_KIND_ENTITY: &str = "mochi/entity";
pub const DND_KIND_EXTERNAL_FILE: &str = "mochi/external_file";


#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AssetKind {
	Scene,
	Prefab,
	Model,
	Material,
	Texture,
	Shader,
	PostEffect,
	SpriteSheet,
	Tilemap,
	AnimGraph,
	Timeline,
	Script,
	Audio,
	Other,
}

impl AssetKind {
	pub fn from_path(path: impl AsRef<Path>) -> Self {
		let name = path
			.as_ref()
			.file_name()
			.and_then(|s| s.to_str())
			.unwrap_or_default()
			.to_ascii_lowercase();

		let suffixes = [
			(".mscene.ron", Self::Scene),
			(".mprefab.ron", Self::Prefab),
			(".mmaterial.ron", Self::Material),
			(".mshader.ron", Self::Shader),
			(".mpost.ron", Self::PostEffect),
			(".msprite.ron", Self::SpriteSheet),
			(".mtilemap.ron", Self::Tilemap),
			(".manimgraph.ron", Self::AnimGraph),
			(".mtimeline.ron", Self::Timeline),
		];
		if let Some((_, kind)) = suffixes.iter().find(|(suffix, _)| name.ends_with(suffix)) {
			return *kind;
		}

		match path
			.as_ref()
			.extension()
			.and_then(|e| e.to_str())
			.unwrap_or_default()
			.to_ascii_lowercase()
			.as_str()
		{
			"glb" | "gltf" => Self::Model,
			"png" | "jpg" | "jpeg" | "tga" | "bmp" | "hdr" => Self::Texture,
			"qw" if path.as_ref().parent().is_some_and(|dir| dir.iter().any(|folder| folder == "shaders")) => Self::Shader,
			"qw" => Self::Script,
			"wav" | "ogg" | "flac" | "mp3" => Self::Audio,
			_ => Self::Other,
		}
	}

	pub fn badge(self) -> &'static str {
		match self {
			Self::Scene => "SCN",
			Self::Prefab => "PFB",
			Self::Model => "MDL",
			Self::Material => "MAT",
			Self::Texture => "TEX",
			Self::Shader => "SHD",
			Self::PostEffect => "PFX",
			Self::SpriteSheet => "SPR",
			Self::Tilemap => "TILE",
			Self::AnimGraph => "ANIM",
			Self::Timeline => "TIME",
			Self::Script => "QW",
			Self::Audio => "AUD",
			Self::Other => "FILE",
		}
	}
}


#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StudioDragPayload {
	AssetRef { vfs_path: String, kind: AssetKind },
	EntityId(u64),
	ExternalFile(PathBuf),
}

impl StudioDragPayload {
	pub fn to_nimbus_payload(self) -> DragPayload {
		let (kind_str, label) = match &self {
			Self::AssetRef { vfs_path, kind } => (DND_KIND_ASSET, format!("[{}] {vfs_path}", kind.badge())),
			Self::EntityId(id) => (DND_KIND_ENTITY, format!("Entity #{id}")),
			Self::ExternalFile(path) => (
				DND_KIND_EXTERNAL_FILE,
				path.file_name().and_then(|s| s.to_str()).unwrap_or("File").to_string(),
			),
		};

		let mut payload = DragPayload::new(kind_str, self);
		payload.preview = DragPreview::Label(label);
		payload
	}

	pub fn from_nimbus_payload(payload: &DragPayload) -> Option<&Self> {
		payload.data.downcast_ref::<Self>()
	}

	pub fn matches_asset_kind(&self, expected: AssetKind) -> bool {
		match self {
			Self::AssetRef { kind, .. } => *kind == expected,
			Self::ExternalFile(p) => AssetKind::from_path(p) == expected,
			Self::EntityId(_) => false,
		}
	}
}


#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn asset_kind_detects_mochi_and_standard_extensions() {
		assert_eq!(AssetKind::from_path("scenes/main.mscene.ron"), AssetKind::Scene);
		assert_eq!(AssetKind::from_path("materials/brick.mmaterial.ron"), AssetKind::Material);
		assert_eq!(AssetKind::from_path("prefabs/door.mprefab.ron"), AssetKind::Prefab);
		assert_eq!(AssetKind::from_path("shaders/rim.qw"), AssetKind::Shader);
		assert_eq!(AssetKind::from_path("models/hero.glb"), AssetKind::Model);
		assert_eq!(AssetKind::from_path("textures/albedo.png"), AssetKind::Texture);
		assert_eq!(AssetKind::from_path("scripts/player.qw"), AssetKind::Script);
		assert_eq!(AssetKind::from_path("audio/step.wav"), AssetKind::Audio);
	}

	#[test]
	fn studio_drag_payload_roundtrips_through_nimbus_dnd() {
		let payload = StudioDragPayload::AssetRef {
			vfs_path: "res://materials/hero.mmaterial.ron".to_string(),
			kind: AssetKind::Material,
		};
		let nimbus_p = payload.clone().to_nimbus_payload();
		assert_eq!(nimbus_p.kind, DND_KIND_ASSET);
		let recovered = StudioDragPayload::from_nimbus_payload(&nimbus_p).expect("downcast");
		assert_eq!(recovered, &payload);
		assert!(recovered.matches_asset_kind(AssetKind::Material));
		assert!(!recovered.matches_asset_kind(AssetKind::Audio));
	}
}
