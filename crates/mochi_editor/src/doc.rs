// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::ops::Deref;
use std::path::{Path, PathBuf};

use mochi_ecs::EntityId;
use mochi_files::document::{Document, EntityDocument};
use mochi_reflect::Value;

use crate::ops::{Op, Slot, locate};
use crate::view::{Loader, Node, NodeSource, PrefabCache, ensure_ids, entity_at};


/// What an applied op changed, in terms of top-level entities, for whatever mirrors the scene (the viewport).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DocChange {
	RootInserted(usize),
	RootRemoved(usize),
	/// The entity or something below it changed: spawn it again.
	RootChanged(usize),
	/// One component of a plain top-level entity was set or removed.
	ComponentSet {
		root: usize,
		component: String,
	},
	/// Anything may have changed.
	Reloaded,
}


/// A scene or prefab file being edited, with the prefabs its instances use. Every entity has an id.
pub struct SceneDoc {
	project_dir: PathBuf,
	path: String,
	doc: Document,
	prefabs: PrefabCache,
}

impl Deref for SceneDoc {
	type Target = Document;

	fn deref(&self) -> &Document {
		&self.doc
	}
}

impl SceneDoc {
	/// `path` is relative to the project, with `/` separators.
	pub fn new(project_dir: impl Into<PathBuf>, path: impl Into<String>, mut doc: Document) -> Self {
		doc.entities.iter_mut().for_each(ensure_ids);
		Self {
			project_dir: project_dir.into(),
			path: path.into(),
			doc,
			prefabs: PrefabCache::default(),
		}
	}

	pub fn load(project_dir: &Path, path: &str) -> Result<Self, String> {
		let text = std::fs::read_to_string(project_dir.join(path)).map_err(|e| format!("{path}: {e}"))?;
		let doc = Document::from_text(&text).map_err(|e| format!("{path}: {e}"))?;
		Ok(Self::new(project_dir, path, doc))
	}

	pub fn from_text(project_dir: &Path, path: &str, text: &str) -> Result<Self, String> {
		let doc = Document::from_text(text).map_err(|e| format!("{path}: {e}"))?;
		Ok(Self::new(project_dir, path, doc))
	}

	pub fn project_dir(&self) -> &Path {
		&self.project_dir
	}

	pub fn path(&self) -> &str {
		&self.path
	}

	pub fn document(&self) -> &Document {
		&self.doc
	}

	/// A prefab, which may not hold an Environment entity or scene settings.
	pub fn is_prefab(&self) -> bool {
		self.path.ends_with(".mprefab.ron")
	}

	/// Makes prefab files be read again (they changed on disk).
	pub fn forget_prefab(&mut self, path: &str) {
		self.prefabs.forget(path);
	}

	pub(crate) fn document_mut(&mut self) -> &mut Document {
		&mut self.doc
	}

	pub(crate) fn loader(&mut self) -> (Loader<'_>, &Document) {
		(
			Loader {
				cache: &mut self.prefabs,
				dir: &self.project_dir,
			},
			&self.doc,
		)
	}

	/// The hierarchy of the scene.
	pub fn view(&mut self) -> Vec<Node> {
		let (mut loader, doc) = self.loader();
		doc.entities.iter().enumerate().map(|(i, e)| loader.own(e, vec![i])).collect()
	}

	/// The hierarchy below one top-level entity.
	pub fn root_view(&mut self, index: usize) -> Option<Node> {
		let (mut loader, doc) = self.loader();
		Some(loader.own(doc.entities.get(index)?, vec![index]))
	}

	/// The node at `positions` (hierarchy positions) below the top-level entity `root`.
	pub fn node_at(&mut self, root: usize, positions: &[usize]) -> Option<Node> {
		let mut node = self.root_view(root)?;
		for &p in positions {
			if p >= node.children.len() {
				return None;
			}
			node = node.children.swap_remove(p);
		}
		Some(node)
	}

	/// The saved value of a node's component, with what its prefab gives it.
	pub fn node_component(&mut self, source: &NodeSource, name: &str) -> Option<Value> {
		let (mut loader, doc) = self.loader();
		match source {
			NodeSource::Own(path) if entity_at(doc, path)?.prefab.is_none() => entity_at(doc, path)?.component(name).cloned(),
			NodeSource::ReadOnly => None,
			_ => {
				let mut components = loader.base(doc, source)?;
				mochi_files::prefab::patch_components(&mut components, &crate::view::own_changes(doc, source));
				components.into_iter().find(|(n, _)| n == name).map(|(_, v)| v)
			}
		}
	}

	/// The components a node has without its own changes: what its prefab gives it.
	pub(crate) fn base(&mut self, source: &NodeSource) -> Option<Vec<(String, Value)>> {
		let (mut loader, doc) = self.loader();
		loader.base(doc, source)
	}

	/// The instance expanded into plain entities.
	pub(crate) fn expand(&mut self, instance: &EntityDocument) -> Result<EntityDocument, String> {
		let id = instance.id.unwrap_or_else(|| EntityId::new().raw());
		let (mut loader, _) = self.loader();
		loader.expand(instance, id)
	}

	/// Top-level entities that contain an instance of the prefab `path`, directly or through other prefabs.
	pub fn roots_using_prefab(&mut self, path: &str) -> Vec<usize> {
		self.prefabs.forget(path);
		let (mut loader, doc) = self.loader();
		(0..doc.entities.len())
			.filter(|i| loader.uses(&doc.entities[*i], path, 0))
			.collect()
	}

	/// The storage slot of a node: where its own component entries live.
	pub(crate) fn slot(&self, source: &NodeSource) -> Option<Slot> {
		match source {
			NodeSource::Own(path) => entity_at(&self.doc, path)?.id.map(Slot::Own),
			NodeSource::Inner { instance, target } => entity_at(&self.doc, instance)?
				.id
				.map(|instance| Slot::Override { instance, target: *target }),
			NodeSource::ReadOnly => None,
		}
	}

	/// Applies one op; returns its inverse and what it changed.
	pub(crate) fn apply(&mut self, op: &Op) -> Result<(Op, DocChange), String> {
		let inverse = op.apply(&mut self.doc)?;
		let change = self.change_of(op, &inverse);
		Ok((inverse, change))
	}

	fn root_of(&self, id: u64) -> Option<usize> {
		locate(&self.doc, id).map(|p| p[0])
	}

	fn change_of(&self, op: &Op, inverse: &Op) -> DocChange {
		let change = match (op, inverse) {
			(Op::Insert { parent: None, entity, .. }, _) => entity.id.and_then(|id| self.root_of(id)).map(DocChange::RootInserted),
			(Op::Insert { parent: Some(p), .. }, _) => self.root_of(*p).map(DocChange::RootChanged),
			(Op::Remove { .. }, Op::Insert { parent: None, index, .. }) => index.map(DocChange::RootRemoved),
			(Op::Remove { .. }, Op::Insert { parent: Some(p), .. }) => self.root_of(*p).map(DocChange::RootChanged),
			(
				Op::SetEntry {
					slot: Slot::Own(id),
					component,
					..
				},
				_,
			) => locate(&self.doc, *id).map(|path| match path.len() == 1 && self.doc.entities[path[0]].prefab.is_none() {
				true => DocChange::ComponentSet {
					root: path[0],
					component: component.clone(),
				},
				false => DocChange::RootChanged(path[0]),
			}),
			(
				Op::SetEntry {
					slot: Slot::Override { instance, .. },
					..
				},
				_,
			) => self.root_of(*instance).map(DocChange::RootChanged),
			(Op::Replace { id, .. }, _) => self.root_of(*id).map(DocChange::RootChanged),
			_ => None,
		};
		change.unwrap_or(DocChange::Reloaded)
	}
}
