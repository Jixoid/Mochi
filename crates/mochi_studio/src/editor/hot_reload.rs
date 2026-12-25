// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın



use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, SystemTime};

use mochi_files::asset_path::AssetKind;
use nimbus::core::TaskQueue;

use super::console::push_console_log;
use super::hierarchy::rebuild_hierarchy;
use super::inspector::rebuild_inspector;
use super::state::EditorState;


const POLL_INTERVAL: Duration = Duration::from_secs(1);


#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum HotReloadKind {
	Prefab,
	/// A file the viewport cooks: images, glTF, mesh/texture/material/shader sources, shader modules
	/// and import sidecars.
	Asset,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HotReloadEvent {
	/// Relative to the project, with `/` separators.
	pub path: String,
	pub kind: HotReloadKind,
}

/// Finds project files that changed on disk since the last poll, by modification time.
#[derive(Debug)]
pub struct HotReloadWatcher {
	root: PathBuf,
	mtimes: HashMap<PathBuf, SystemTime>,
}

impl HotReloadWatcher {
	pub fn new(root: PathBuf) -> Self {
		let mut watcher = Self {
			root,
			mtimes: HashMap::new(),
		};
		let _ = watcher.poll();
		watcher
	}

	pub fn root(&self) -> &Path {
		&self.root
	}

	/// The kind of the project file `path` (relative to the project).
	pub fn classify(path: &Path) -> Option<HotReloadKind> {
		let name = path.file_name()?.to_str()?.to_ascii_lowercase();
		if name.ends_with(".mprefab.ron") {
			return Some(HotReloadKind::Prefab);
		}
		let cooked_source = [".mmaterial.ron", ".mmesh.ron", ".mtexture.ron", ".mshader.ron", ".mpost.ron", ".msprite.ron", ".mtilemap.ron", ".mtimeline.ron", ".meta.ron"];
		let asset_ext = ["png", "jpg", "jpeg", "webp", "ktx2", "hdr", "exr", "glb", "gltf", "bin"];
		let ext = path.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase());
		let is_shader_code = AssetKind::of(&path.to_string_lossy()) == Some(AssetKind::Shader);
		(is_shader_code || cooked_source.iter().any(|s| name.ends_with(s)) || ext.is_some_and(|e| asset_ext.contains(&e.as_str()))).then_some(HotReloadKind::Asset)
	}

	pub fn poll(&mut self) -> Vec<HotReloadEvent> {
		let mut events = Vec::new();
		let mut stack = vec![self.root.clone()];
		let mut seen = HashMap::new();

		while let Some(dir) = stack.pop() {
			let Ok(rd) = fs::read_dir(&dir) else { continue };
			for entry in rd.flatten() {
				let path = entry.path();
				let name = entry.file_name().to_string_lossy().to_string();
				if name.starts_with('.') || name == "target" || name == "build" {
					continue;
				}
				if path.is_dir() {
					stack.push(path);
				} else if let Ok(rel) = path.strip_prefix(&self.root)
					&& let Some(kind) = Self::classify(rel)
					&& let Ok(mtime) = entry.metadata().and_then(|m| m.modified())
				{
					if self.mtimes.get(&path) != Some(&mtime) {
						events.push(HotReloadEvent {
							path: rel.to_string_lossy().replace('\\', "/"),
							kind,
						});
					}
					seen.insert(path, mtime);
				}
			}
		}
		self.mtimes = seen;
		events
	}
}


/// Watches the open project on a background thread until the editor closes. Prefab changes respawn the scene's
/// instances of the prefab; asset changes reload the viewport, which cooks what changed. Play mode is left alone.
pub fn spawn_watcher(state: Weak<Mutex<EditorState>>, tasks: TaskQueue) {
	std::thread::spawn(move || {
		let mut watcher: Option<HotReloadWatcher> = None;
		loop {
			std::thread::sleep(POLL_INTERVAL);
			let Some(state) = state.upgrade() else { return };
			super::code_tab::check_disk(&state, &tasks);
			let root = state.lock().unwrap().entry.project_dir.clone();
			let watcher = match &mut watcher {
				Some(w) if w.root() == root => w,
				_ => {
					watcher = Some(HotReloadWatcher::new(root));
					continue;
				}
			};
			let events = watcher.poll();
			if !events.is_empty() {
				apply(&state, &tasks, &events);
			}
		}
	});
}

fn apply(state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue, events: &[HotReloadEvent]) {
	let mut guard = state.lock().unwrap();
	if guard.is_playing {
		return;
	}
	let prefabs: Vec<&str> = events.iter().filter(|e| e.kind == HotReloadKind::Prefab).map(|e| e.path.as_str()).collect();
	let assets = events.iter().any(|e| e.kind == HotReloadKind::Asset);
	let open = guard.entry.scene_path.strip_prefix(&guard.entry.project_dir).map(|p| p.to_string_lossy().replace('\\', "/")).ok();
	for path in prefabs.iter().filter(|p| Some(**p) != open.as_deref()) {
		guard.respawn_instances_of(path);
	}
	if assets {
		guard.reload_viewport_scene();
	}
	drop(guard);

	let names: Vec<&str> = events.iter().map(|e| e.path.as_str()).collect();
	let message = format!("Reloaded changed files: {}", names.join(", "));
	let state = Arc::clone(state);
	let tasks_inner = tasks.clone();
	tasks.push_tree(move |tree| {
		push_console_log(tree, &state, "INFO", &message);
		rebuild_hierarchy(tree, &state);
		rebuild_inspector(tree, &state, &tasks_inner);
	});
}


#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn watcher_reports_changed_prefabs_and_assets_once() {
		let dir = std::env::temp_dir().join(format!("mochi_hot_reload_{}", std::process::id()));
		let _ = fs::remove_dir_all(&dir);
		fs::create_dir_all(dir.join("prefabs")).unwrap();

		let mut watcher = HotReloadWatcher::new(dir.clone());
		assert!(watcher.poll().is_empty());

		fs::write(dir.join("prefabs/crate.mprefab.ron"), "(entities: [])").unwrap();
		fs::create_dir_all(dir.join("shaders/noise")).unwrap();
		fs::write(dir.join("shaders/noise/value.qw"), "").unwrap();
		fs::write(dir.join("player.qw"), "a script").unwrap();
		fs::write(dir.join("notes.txt"), "ignored").unwrap();
		fs::write(dir.join("wood.png"), [0u8]).unwrap();
		let mut events = watcher.poll();
		events.sort_by(|a, b| a.path.cmp(&b.path));
		assert_eq!(
			events,
			vec![
				HotReloadEvent { path: "prefabs/crate.mprefab.ron".into(), kind: HotReloadKind::Prefab },
				HotReloadEvent { path: "shaders/noise/value.qw".into(), kind: HotReloadKind::Asset },
				HotReloadEvent { path: "wood.png".into(), kind: HotReloadKind::Asset },
			]
		);
		assert!(watcher.poll().is_empty());

		let _ = fs::remove_dir_all(&dir);
	}
}
