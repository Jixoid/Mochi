// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::path::{Path, PathBuf};

use nimbus::core::{Anchor, ObjectID, UiTree};
use nimbus::ext::inspector::FileEdit;
use nimbus::theme::{DColor, MonetRole};
use nimbus::ui::{Text, VBox};

use crate::dnd::{AssetKind, DND_KIND_ASSET, DND_KIND_EXTERNAL_FILE};


pub struct FileDropFieldConfig<'a> {
	pub label: &'a str,
	pub expected_kind: AssetKind,
	pub current_path: &'a str,
	pub project_dir: Option<&'a Path>,
}

pub fn normalize_selected_file_path(raw: &str, project_dir: Option<&Path>) -> String {
	let trimmed = raw
		.trim()
		.strip_prefix("file:")
		.unwrap_or(raw.trim())
		.strip_prefix("res://")
		.unwrap_or(raw.trim().strip_prefix("file:").unwrap_or(raw.trim()));

	let p = Path::new(trimmed);
	if let Some(root) = project_dir {
		if let Ok(rel) = p.strip_prefix(root) {
			return rel.to_string_lossy().replace('\\', "/");
		}
		if let (Ok(canon_p), Ok(canon_root)) = (std::fs::canonicalize(p), std::fs::canonicalize(root))
			&& let Ok(rel) = canon_p.strip_prefix(&canon_root)
		{
			return rel.to_string_lossy().replace('\\', "/");
		}
	}
	trimmed.replace('\\', "/")
}

pub fn pick_file_for_kind(kind: AssetKind, start_dir: Option<&Path>) -> Option<PathBuf> {
	let (filter_name, exts) = kind_filter(kind);
	let mut dlg = nimbus::platform::dialog::FileDialog::new().title("Select File");
	if let Some(dir) = start_dir {
		dlg = dlg.directory(dir.to_path_buf());
	}
	if !exts.is_empty() {
		dlg = dlg.filter(filter_name, exts);
	}
	dlg.pick_file().and_then(|f| f.path().map(Path::to_path_buf))
}

fn kind_filter(kind: AssetKind) -> (&'static str, &'static [&'static str]) {
	match kind {
		AssetKind::Scene => ("Mochi Scene", &["ron"]),
		AssetKind::Prefab => ("Mochi Prefab", &["ron"]),
		AssetKind::Model => ("3D Model", &["glb", "gltf"]),
		AssetKind::Material => ("Mochi Material", &["ron"]),
		AssetKind::Texture => ("Image", &["png", "jpg", "jpeg", "tga", "bmp", "hdr"]),
		AssetKind::Shader => ("Shader", &["ron", "qw"]),
		AssetKind::PostEffect => ("Post Effect", &["ron"]),
		AssetKind::SpriteSheet => ("Sprite Sheet", &["ron"]),
		AssetKind::Tilemap => ("Tilemap", &["ron"]),
		AssetKind::AnimGraph => ("Animation Graph", &["ron"]),
		AssetKind::Timeline => ("Timeline", &["ron"]),
		AssetKind::Script => ("QW Script", &["qw"]),
		AssetKind::Audio => ("Audio", &["wav", "ogg", "flac", "mp3"]),
		AssetKind::Other => ("All Files", &[]),
	}
}

pub fn insert_file_drop_field<F>(tree: &mut UiTree, parent: ObjectID, cfg: FileDropFieldConfig<'_>, on_changed: F) -> ObjectID
where
	F: Fn(String) + Send + Sync + 'static,
{
	let container = tree.insert_child(parent, VBox::builder().spacing(3.0).build());
	tree.set_anchor(container, Some(Anchor::TopFill));

	tree.insert_child(
		container,
		Text::builder()
			.text(cfg.label)
			.font_size(12.0)
			.color(DColor::from(MonetRole::OnSurfaceVariant))
			.build(),
	);

	let (filter_name, exts) = kind_filter(cfg.expected_kind);
	let mut builder = FileEdit::builder()
		.title(format!("Select {}", cfg.label))
		.path(cfg.current_path)
		.badge(cfg.expected_kind.badge())
		.accept(["nimbus/tree_item", "nimbus/files", DND_KIND_ASSET, DND_KIND_EXTERNAL_FILE, "file"])
		.on_changed(on_changed);

	if !exts.is_empty() {
		builder = builder.filter(filter_name, exts);
	}
	if let Some(dir) = cfg.project_dir {
		builder = builder.base_dir(dir.to_path_buf());
	}

	let edit_id = tree.insert_child(container, builder.build());
	tree.set_anchor(edit_id, Some(Anchor::TopFill));

	container
}


#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn normalizes_vfs_and_project_relative_paths() {
		assert_eq!(
			normalize_selected_file_path("file:res://scripts/player.qw", None),
			"scripts/player.qw"
		);
		assert_eq!(
			normalize_selected_file_path("res://materials/cube.mmaterial.ron", None),
			"materials/cube.mmaterial.ron"
		);
		let root = Path::new("/tmp/my_project");
		assert_eq!(
			normalize_selected_file_path("/tmp/my_project/assets/hero.glb", Some(root)),
			"assets/hero.glb"
		);
	}
}
