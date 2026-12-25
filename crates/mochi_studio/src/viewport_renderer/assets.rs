// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use mochi_files::asset_path::is_project_file;
use mochi_files::manimgraph::AnimGraphDesc;

use super::*;
use crate::editor::inspector::reflect_ui::registry;


/// Assets stay loaded across scene reloads of the same project; uploading every texture again on each
/// edit would leak the previous copies
pub(crate) struct ProjectAssets {
	root: PathBuf,
	pub(crate) manager: AssetManager,
	cooked_at: HashMap<String, SystemTime>,
	surface_shader: Option<String>,
}

impl ProjectAssets {
	pub(crate) fn new(root: &Path) -> Self {
		Self {
			root: root.to_path_buf(),
			manager: AssetManager::from_dir(root.join("target")),
			cooked_at: HashMap::new(),
			surface_shader: None,
		}
	}

	/// Follows `rendering.default_surface_shader` of the project's `mochi.ron`, cooking it when stale.
	pub(crate) fn sync_surface_shader(&mut self) {
		let shader = mochi::project::ProjectConfig::load(&self.root).ok().and_then(|c| c.rendering.default_surface_shader);
		if let Some(shader) = &shader {
			self.cook_source(shader);
		}
		if shader != self.surface_shader {
			self.manager.set_default_surface_shader(shader.clone());
			self.surface_shader = shader;
		}
	}

	pub(crate) fn root(&self) -> &Path {
		&self.root
	}

	fn target_dir(&self) -> PathBuf {
		self.root.join("target")
	}

	fn cooked_mtime(&self, rel: &str) -> Option<SystemTime> {
		std::fs::metadata(self.target_dir().join(rel)).and_then(|m| m.modified()).ok()
	}

	/// Cooks a project file a scene refers to (`models/car.glb`, `prefabs/door.mprefab.ron`) and what it needs, when
	/// stale. Prefabs are cooked with the files they refer to.
	pub(crate) fn cook_source(&self, source: &str) {
		let source = split_label(source).0;
		if !is_project_file(source) {
			return;
		}
		if AssetKind::of(source) == Some(AssetKind::Prefab) {
			let Ok(text) = std::fs::read_to_string(self.root.join(source)) else {
				return;
			};
			match Document::from_text(&text) {
				Ok(doc) => {
					self.cook_document_files(&doc);
					self.write(&cooked_path(source), &doc.to_bytes(DocumentKind::Prefab));
				}
				Err(e) => mochi_error!("{source}: {e}"),
			}
			return;
		}
		if AssetKind::of(source) == Some(AssetKind::AnimGraph) {
			let graph = std::fs::read_to_string(self.root.join(source)).map_err(|e| e.to_string());
			let cooked = graph.and_then(|t| AnimGraphDesc::from_ron_str(&t).map(|g| g.to_bytes()).map_err(|e| e.to_string()));
			match cooked {
				Ok(bytes) => {
					if std::fs::read(self.target_dir().join(cooked_path(source))).ok().as_deref() != Some(&bytes[..]) {
						self.write(&cooked_path(source), &bytes);
					}
				}
				Err(e) => mochi_error!("{source}: {e}"),
			}
			return;
		}
		if !import::is_cookable(source) {
			return;
		}
		for dependency in import::dependencies(&self.root, source) {
			self.cook_source(&dependency);
		}
		let compression = TextureCompression::default();
		if import::is_cooked_current(&self.root, &self.target_dir(), source, compression) {
			return;
		}
		match import::cook(&self.root, source, compression) {
			Ok(files) => files.iter().for_each(|f| self.write(&f.path, &f.bytes)),
			Err(e) => mochi_error!("Failed to cook '{source}': {e}"),
		}
	}

	fn write(&self, cooked: &str, bytes: &[u8]) {
		let out = self.target_dir().join(cooked);
		if let Some(p) = out.parent() {
			let _ = std::fs::create_dir_all(p);
		}
		if let Err(e) = std::fs::write(&out, bytes) {
			mochi_error!("Failed to write {}: {e}", out.display());
		}
	}

	pub(crate) fn cook_document_files(&self, doc: &Document) {
		for (path, _) in mochi::asset::document_files(registry(), doc) {
			self.cook_source(&path);
		}
	}

	/// Builds the runtime parts of new or changed components.
	pub(crate) fn resolve(&mut self, engine: &mut Engine) {
		engine.device.wait_idle();
		self.manager.resolve(
			engine.device.as_ref(),
			engine.alloca.as_ref(),
			engine.uploader.as_ref(),
			&mut engine.rendering,
			&mut engine.scene,
		);
		self.record_loaded();
	}

	/// Frees cached assets whose cooked file changed since they were loaded. The GPU must be idle.
	pub(crate) fn release_changed(&mut self, device: &dyn MochiDevice, rendering: &mut RenderingSystem) {
		let changed: Vec<String> = self
			.manager
			.loaded_paths()
			.into_iter()
			.filter(|p| self.cooked_at.get(p) != self.cooked_mtime(p).as_ref())
			.collect();
		for path in changed {
			self.manager.release(&path, device, rendering);
			self.cooked_at.remove(&path);
		}
	}

	fn record_loaded(&mut self) {
		for path in self.manager.loaded_paths() {
			if !self.cooked_at.contains_key(&path)
				&& let Some(t) = self.cooked_mtime(&path)
			{
				self.cooked_at.insert(path, t);
			}
		}
	}
}
