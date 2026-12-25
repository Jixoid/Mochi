// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::fs;
use std::path::{Path, PathBuf};
#[cfg(not(target_os = "android"))]
use std::process::Command;
use std::sync::{Arc, Mutex};

use mochi::asset::{Vfs, VfsPath};
use mochi_nimbus::AssetKind;
use nimbus::core::{TaskQueue, UiTree};
use nimbus::math::Color;
use nimbus::theme::{DColor, MonetRole};
use nimbus::ui::{TreeItem, TreeView};

use super::state::EditorState;


#[derive(Clone, Debug)]
pub struct AssetBrowserItem {
	pub vfs_uri: String,
	pub os_path: PathBuf,
	pub kind: AssetKind,
}

pub fn scan_project_assets(project_dir: &Path, filter_kind: Option<AssetKind>, query: &str) -> Vec<AssetBrowserItem> {
	let mut items = Vec::new();
	let needle = query.trim().to_lowercase();
	collect_assets_recursive(project_dir, project_dir, filter_kind, &needle, &mut items);
	items.sort_by(|a, b| a.vfs_uri.cmp(&b.vfs_uri));
	items
}

fn collect_assets_recursive(root: &Path, dir: &Path, filter_kind: Option<AssetKind>, needle: &str, out: &mut Vec<AssetBrowserItem>) {
	let Ok(rd) = fs::read_dir(dir) else { return };
	for entry in rd.flatten() {
		let path = entry.path();
		let name = entry.file_name().to_string_lossy().to_string();
		if name.starts_with('.') || name == "target" || name == "build" || name.ends_with(".meta") || name.ends_with(".meta.ron") {
			continue;
		}
		if path.is_dir() {
			collect_assets_recursive(root, &path, filter_kind, needle, out);
		} else if path.is_file() {
			let kind = AssetKind::from_path(&path);
			if let Some(expected) = filter_kind
				&& kind != expected
			{
				continue;
			}
			let rel = path.strip_prefix(root).unwrap_or(&path).to_string_lossy().replace('\\', "/");
			let vfs_uri = format!("res://{rel}");
			if !needle.is_empty() && !vfs_uri.to_lowercase().contains(needle) {
				continue;
			}
			out.push(AssetBrowserItem {
				vfs_uri,
				os_path: path,
				kind,
			});
		}
	}
}

pub fn import_dropped_file_into_project(project_dir: &Path, target_subdir_vfs: &str, external_os_path: &Path) -> Result<String, String> {
	let mut vfs = Vfs::new(
		project_dir.to_path_buf(),
		project_dir.join("engine"),
		project_dir.join(".mochi_user"),
	);
	let target_dir = VfsPath::parse(target_subdir_vfs)?;
	let (imported, _id) = vfs.import_external_file(external_os_path, &target_dir)?;
	Ok(imported.to_uri())
}

pub fn reveal_in_file_manager(path: &Path) {
	let target = if path.is_file() { path.parent().unwrap_or(path) } else { path };
	#[cfg(target_os = "linux")]
	{
		let _ = Command::new("xdg-open").arg(target).spawn();
	}
	#[cfg(target_os = "windows")]
	{
		let _ = Command::new("explorer").arg(target).spawn();
	}
	#[cfg(target_os = "macos")]
	{
		let _ = Command::new("open").arg(target).spawn();
	}
	#[cfg(target_os = "android")]
	{
		let _ = target;
	}
}

fn asset_kind_color(kind: AssetKind) -> DColor {
	match kind {
		AssetKind::Scene | AssetKind::Prefab => DColor::from(MonetRole::Primary),
		AssetKind::Model => DColor::from(Color::rgb(0.45, 0.78, 0.96)),
		AssetKind::Material => DColor::from(Color::rgb(0.92, 0.65, 0.35)),
		AssetKind::Texture => DColor::from(Color::rgb(0.45, 0.85, 0.55)),
		AssetKind::Shader => DColor::from(Color::rgb(0.98, 0.82, 0.38)),
		AssetKind::PostEffect => DColor::from(Color::rgb(0.98, 0.62, 0.30)),
		AssetKind::SpriteSheet | AssetKind::Tilemap => DColor::from(Color::rgb(0.93, 0.48, 0.67)),
		AssetKind::AnimGraph | AssetKind::Timeline => DColor::from(Color::rgb(0.55, 0.62, 0.98)),
		AssetKind::Script => DColor::from(Color::rgb(0.76, 0.58, 0.96)),
		AssetKind::Audio => DColor::from(Color::rgb(0.95, 0.52, 0.62)),
		AssetKind::Other => DColor::from(MonetRole::OnSurfaceVariant),
	}
}

fn build_vfs_tree_children(root: &Path, dir: &Path) -> Vec<TreeItem> {
	let Ok(rd) = fs::read_dir(dir) else {
		return Vec::new();
	};

	let mut dirs: Vec<(String, PathBuf)> = Vec::new();
	let mut files: Vec<(String, PathBuf)> = Vec::new();

	for entry in rd.flatten() {
		let path = entry.path();
		let name = entry.file_name().to_string_lossy().to_string();
		if name.starts_with('.') || name == "target" || name == "build" || name.ends_with(".meta") || name.ends_with(".meta.ron") {
			continue;
		}
		if path.is_dir() {
			dirs.push((name, path));
		} else if path.is_file() {
			files.push((name, path));
		}
	}

	dirs.sort_by(|a, b| a.0.cmp(&b.0));
	files.sort_by(|a, b| a.0.cmp(&b.0));

	let mut out = Vec::with_capacity(dirs.len() + files.len());

	for (name, path) in dirs {
		let rel = path.strip_prefix(root).unwrap_or(&path).to_string_lossy().replace('\\', "/");
		let children = build_vfs_tree_children(root, &path);
		out.push(
			TreeItem::new(name)
				.with_id(format!("dir:res://{rel}"))
				.expanded(false)
				.badge("DIR")
				.color(DColor::from(MonetRole::Secondary))
				.children(children),
		);
	}

	for (name, path) in files {
		let rel = path.strip_prefix(root).unwrap_or(&path).to_string_lossy().replace('\\', "/");
		let is_prefab = name.ends_with(".mprefab.ron");
		let is_shader_graph = name.ends_with(".mshader.ron");
		let kind = AssetKind::from_path(&path);
		let (badge, color) = if is_prefab {
			("PREFAB", DColor::from(Color::rgb(0.32, 0.86, 0.78)))
		} else if is_shader_graph {
			("SHADER", DColor::from(Color::rgb(0.42, 0.82, 0.98)))
		} else {
			(kind.badge(), asset_kind_color(kind))
		};
		out.push(TreeItem::new(name).with_id(format!("file:res://{rel}")).badge(badge).color(color));
	}

	out
}

fn reopen(items: &mut [TreeItem], open: &std::collections::HashSet<String>) {
	for item in items {
		item.expanded |= open.contains(&item.id);
		reopen(&mut item.children, open);
	}
}

fn find_item(items: &[TreeItem], id: &str) -> Option<Vec<usize>> {
	items.iter().enumerate().find_map(|(i, item)| {
		if item.id == id {
			return Some(vec![i]);
		}
		find_item(&item.children, id).map(|rest| [vec![i], rest].concat())
	})
}

pub fn populate_asset_browser(tree: &mut UiTree, state: &Arc<Mutex<EditorState>>) {
	let (vfs_tree_id, project_dir) = {
		let guard = state.lock().unwrap();
		let Some(ids) = guard.ids else { return };
		(ids.vfs_tree, guard.entry.project_dir.clone())
	};

	let children = build_vfs_tree_children(&project_dir, &project_dir);
	if let Some(tv) = tree.get_widget_mut::<TreeView>(vfs_tree_id) {
		let root = TreeItem::new("res://")
			.with_id("dir:res://")
			.expanded(true)
			.badge("VFS")
			.color(DColor::from(MonetRole::Primary))
			.children(children);
		let mut open = std::collections::HashSet::new();
		super::hierarchy::collect_expanded(&tv.items, &mut open);
		let picked = tv.selected.take().and_then(|p| tv.item_at(&p)).map(|i| i.id.clone());
		tv.items = vec![root];
		reopen(&mut tv.items, &open);
		tv.selected = picked.and_then(|id| find_item(&tv.items, &id));
	}

	tree.needs_layout = true;
	tree.needs_redraw = true;
}



/// Shows the outcome of an action that may change project files and the scene: refreshes the asset browser, the
/// hierarchy and the inspector, and logs `result`.
pub fn refresh_after(state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue, result: Result<String, String>) {
	let state = Arc::clone(state);
	let tasks_inner = tasks.clone();
	tasks.push_tree(move |tree| {
		populate_asset_browser(tree, &state);
		super::hierarchy::rebuild_hierarchy(tree, &state);
		super::inspector::rebuild_inspector(tree, &state, &tasks_inner);
		super::viewport::sync_gizmo_from_selection(tree, &state);
		match result {
			Ok(msg) => {
				super::console::push_console_log(tree, &state, "INFO", &msg);
				super::viewport::update_header_and_status(tree, &state, Some(msg));
			}
			Err(err) => super::console::push_console_log(tree, &state, "ERROR", &err),
		}
	});
}
