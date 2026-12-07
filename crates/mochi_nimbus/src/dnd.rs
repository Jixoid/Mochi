// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with QW. If not, see <https://www.gnu.org/licenses/>.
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
	Model,
	Material,
	Texture,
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

		if name.ends_with(".mscene.ron") || name.ends_with(".mscene") {
			return Self::Scene;
		}
		if name.ends_with(".masset.ron") || name.ends_with(".masset") {
			return Self::Material;
		}

		match path
			.as_ref()
			.extension()
			.and_then(|e| e.to_str())
			.unwrap_or_default()
			.to_ascii_lowercase()
			.as_str()
		{
			"glb" | "gltf" | "obj" | "fbx" => Self::Model,
			"png" | "jpg" | "jpeg" | "webp" | "ktx2" | "dds" | "hdr" => Self::Texture,
			"qw" => Self::Script,
			"wav" | "ogg" | "flac" | "mp3" => Self::Audio,
			_ => Self::Other,
		}
	}

	pub fn badge(self) -> &'static str {
		match self {
			Self::Scene => "SCN",
			Self::Model => "MDL",
			Self::Material => "MAT",
			Self::Texture => "TEX",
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
				path.file_name()
					.and_then(|s| s.to_str())
					.unwrap_or("File")
					.to_string(),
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
		assert_eq!(AssetKind::from_path("assets/brick.masset.ron"), AssetKind::Material);
		assert_eq!(AssetKind::from_path("models/hero.glb"), AssetKind::Model);
		assert_eq!(AssetKind::from_path("textures/albedo.png"), AssetKind::Texture);
		assert_eq!(AssetKind::from_path("scripts/player.qw"), AssetKind::Script);
		assert_eq!(AssetKind::from_path("audio/step.wav"), AssetKind::Audio);
	}

	#[test]
	fn studio_drag_payload_roundtrips_through_nimbus_dnd() {
		let payload = StudioDragPayload::AssetRef {
			vfs_path: "res://assets/hero.masset.ron".to_string(),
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
