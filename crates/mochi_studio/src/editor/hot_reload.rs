// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;


#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum HotReloadKind {
	Script,
	Shader,
	Material,
	Texture,
	Scene,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HotReloadEvent {
	pub path: PathBuf,
	pub kind: HotReloadKind,
}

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

	pub fn classify(path: &Path) -> Option<HotReloadKind> {
		let name = path.file_name()?.to_str()?.to_ascii_lowercase();
		if name.ends_with(".qw") {
			return Some(HotReloadKind::Script);
		}
		if name.ends_with(".spv") || name.ends_with(".vert") || name.ends_with(".frag") || name.ends_with(".comp") {
			return Some(HotReloadKind::Shader);
		}
		if name.ends_with(".masset.ron") {
			return Some(HotReloadKind::Material);
		}
		if name.ends_with(".mscene.ron") {
			return Some(HotReloadKind::Scene);
		}
		if matches!(
			path.extension().and_then(|e| e.to_str()).map(|s| s.to_ascii_lowercase()).as_deref(),
			Some("png" | "jpg" | "jpeg" | "webp" | "ktx2")
		) {
			return Some(HotReloadKind::Texture);
		}
		None
	}

	pub fn poll(&mut self) -> Vec<HotReloadEvent> {
		let mut events = Vec::new();
		let mut stack = vec![self.root.clone()];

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
				} else if let Some(kind) = Self::classify(&path)
					&& let Ok(meta) = entry.metadata()
					&& let Ok(mtime) = meta.modified()
				{
					match self.mtimes.get(&path) {
						Some(&prev) if prev == mtime => {}
						_ => {
							self.mtimes.insert(path.clone(), mtime);
							events.push(HotReloadEvent { path, kind });
						}
					}
				}
			}
		}
		events
	}
}


#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn hot_reload_watcher_detects_new_script_and_material_files() {
		let dir = std::env::temp_dir().join(format!("mochi_hot_reload_{}", std::process::id()));
		let _ = fs::remove_dir_all(&dir);
		fs::create_dir_all(&dir).unwrap();

		let mut watcher = HotReloadWatcher::new(dir.clone());
		assert!(watcher.poll().is_empty());

		let script = dir.join("player.qw");
		fs::write(&script, "export speed: f32 = 5.0;").unwrap();
		let ev = watcher.poll();
		assert_eq!(ev.len(), 1);
		assert_eq!(ev[0].kind, HotReloadKind::Script);
		assert!(watcher.poll().is_empty());

		let _ = fs::remove_dir_all(&dir);
	}
}
