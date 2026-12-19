// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


//! The scene as the hierarchy shows it: document entities with their children and prefab instances expanded into the
//! prefab's entities. Edits go where they belong: into a document entity, or into the instance as overrides of a
//! prefab entity (see `mochi_files::prefab`).


use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::time::SystemTime;

use mochi_ecs::{Component, EntityId, LocalTransform, Name};
use mochi_files::document::{Document, EntityDocument};
use mochi_files::prefab::{MAX_PREFAB_DEPTH, expand_instance, instance_ids, remap_entities};
use mochi_reflect::Value;


/// Components of an instance root that belong to the instance, not the prefab: "Apply to Prefab" and "Revert All"
/// leave them alone.
pub(crate) const INSTANCE_ONLY: [&str; 2] = [LocalTransform::NAME, Name::NAME];


/// Prefab documents read from the project, reloaded when their file changes.
#[derive(Default)]
pub struct PrefabCache(HashMap<String, (Option<SystemTime>, Arc<Document>)>);

impl PrefabCache {
	pub fn get(&mut self, project_dir: &Path, path: &str) -> Result<Arc<Document>, String> {
		let file = project_dir.join(path);
		let mtime = std::fs::metadata(&file).and_then(|m| m.modified()).ok();
		if let Some((t, doc)) = self.0.get(path)
			&& *t == mtime
		{
			return Ok(Arc::clone(doc));
		}
		let text = std::fs::read_to_string(&file).map_err(|e| format!("{path}: {e}"))?;
		let doc = Arc::new(Document::from_text(&text).map_err(|e| format!("{path}: {e}"))?);
		self.0.insert(path.to_string(), (mtime, Arc::clone(&doc)));
		Ok(doc)
	}

	pub fn forget(&mut self, path: &str) {
		self.0.remove(path);
	}
}


/// Where the entity at a hierarchy position is stored.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum NodeSource {
	/// A document entity: its index among the scene's entities, then indices into `children`.
	Own(Vec<usize>),
	/// The entity `target` (its id in the prefab) of the prefab instance at the document path `instance`.
	Inner { instance: Vec<usize>, target: u64 },
	/// Inside a prefab that is nested in another one: shown, edited in its own prefab.
	ReadOnly,
}

impl NodeSource {
	/// The scene entity the node belongs to.
	pub fn root(&self) -> Option<usize> {
		match self {
			Self::Own(path) | Self::Inner { instance: path, .. } => path.first().copied(),
			Self::ReadOnly => None,
		}
	}
}

/// One entity of the hierarchy.
pub struct Node {
	pub source: NodeSource,
	/// The entity as it is spawned, without children; `prefab` is set on instance roots.
	pub entity: EntityDocument,
	/// Components this node changes relative to its prefab (instance roots and prefab entities).
	pub overridden: Vec<String>,
	pub children: Vec<Node>,
}

impl Node {
	pub fn at(&self, positions: &[usize]) -> Option<&Node> {
		match positions.split_first() {
			None => Some(self),
			Some((first, rest)) => self.children.get(*first)?.at(rest),
		}
	}
}


pub(crate) struct Loader<'a> {
	pub(crate) cache: &'a mut PrefabCache,
	pub(crate) dir: &'a Path,
}

impl Loader<'_> {
	pub(crate) fn prefab(&mut self, path: &str) -> Result<Arc<Document>, String> {
		self.cache.get(self.dir, path)
	}

	pub(crate) fn expand(&mut self, instance: &EntityDocument, id: u64) -> Result<EntityDocument, String> {
		expand_instance(instance, id, |p| self.prefab(p))
	}

	pub(crate) fn own(&mut self, entity: &EntityDocument, path: Vec<usize>) -> Node {
		let own_children = |this: &mut Self| -> Vec<Node> {
			entity
				.children
				.iter()
				.enumerate()
				.map(|(i, c)| this.own(c, [path.as_slice(), &[i]].concat()))
				.collect()
		};
		let Some(prefab_path) = &entity.prefab else {
			return Node {
				source: NodeSource::Own(path.clone()),
				entity: without_children(entity),
				overridden: Vec::new(),
				children: own_children(self),
			};
		};
		let overridden = entity.components.iter().map(|(n, _)| n.clone()).collect();
		let id = entity.id.unwrap_or_else(|| EntityId::new().raw());
		let (Ok(expanded), Ok(prefab)) = (self.expand(entity, id), self.prefab(prefab_path)) else {
			return Node {
				source: NodeSource::Own(path.clone()),
				entity: without_children(entity),
				overridden,
				children: own_children(self),
			};
		};
		let locals: HashMap<u64, u64> = instance_ids(&prefab, id)
			.into_iter()
			.map(|(local, derived)| (derived, local))
			.collect();
		let inner = expanded.children.len() - entity.children.len();
		let mut children: Vec<Node> = expanded.children[..inner]
			.iter()
			.map(|c| self.inner(c, &path, entity, &locals, 1))
			.collect();
		children.extend(own_children(self));
		Node {
			source: NodeSource::Own(path.clone()),
			entity: EntityDocument {
				prefab: entity.prefab.clone(),
				..without_children(&expanded)
			},
			overridden,
			children,
		}
	}

	/// A prefab entity of the instance at `path`. `locals` maps the ids the instance gives prefab entities back to theirs.
	fn inner(
		&mut self,
		entity: &EntityDocument,
		path: &[usize],
		instance: &EntityDocument,
		locals: &HashMap<u64, u64>,
		depth: usize,
	) -> Node {
		let target = entity.id.and_then(|id| locals.get(&id).copied());
		let source = match target {
			Some(target) => NodeSource::Inner {
				instance: path.to_vec(),
				target,
			},
			None => NodeSource::ReadOnly,
		};
		let overridden = target
			.and_then(|t| instance.overrides.iter().find(|o| o.target == t))
			.map(|o| o.components.iter().map(|(n, _)| n.clone()).collect())
			.unwrap_or_default();
		let (shown, children) = self.spawned(entity, depth);
		let children = children.iter().map(|c| self.inner(c, path, instance, locals, depth + 1)).collect();
		Node {
			source,
			entity: shown,
			overridden,
			children,
		}
	}

	/// The entity as spawned (a nested instance expanded) and its children.
	pub(crate) fn spawned(&mut self, entity: &EntityDocument, depth: usize) -> (EntityDocument, Vec<EntityDocument>) {
		if entity.prefab.is_some()
			&& depth < MAX_PREFAB_DEPTH
			&& let Ok(expanded) = self.expand(entity, entity.id.unwrap_or_else(|| EntityId::new().raw()))
		{
			let shown = EntityDocument {
				prefab: entity.prefab.clone(),
				..without_children(&expanded)
			};
			return (shown, expanded.children);
		}
		(without_children(entity), entity.children.clone())
	}

	pub(crate) fn uses(&mut self, entity: &EntityDocument, path: &str, depth: usize) -> bool {
		if depth >= MAX_PREFAB_DEPTH {
			return false;
		}
		let through_prefab = entity.prefab.as_ref().is_some_and(|p| {
			p == path
				|| self
					.prefab(p)
					.is_ok_and(|doc| doc.entities.iter().any(|e| self.uses(e, path, depth + 1)))
		});
		through_prefab || entity.children.iter().any(|c| self.uses(c, path, depth))
	}

	/// The components of `source` without its own changes: what its prefab gives it. `None` for document entities that
	/// are not instances.
	pub(crate) fn base(&mut self, scene: &Document, source: &NodeSource) -> Option<Vec<(String, Value)>> {
		match source {
			NodeSource::Own(path) => {
				let entity = entity_at(scene, path)?;
				entity.prefab.as_ref()?;
				let bare = EntityDocument {
					components: Vec::new(),
					children: Vec::new(),
					..entity.clone()
				};
				let id = entity.id.unwrap_or_else(|| EntityId::new().raw());
				Some(self.expand(&bare, id).ok()?.components)
			}
			NodeSource::Inner { instance, target } => {
				let entity = entity_at(scene, instance)?;
				let mut bare = EntityDocument {
					children: Vec::new(),
					..entity.clone()
				};
				bare.overrides.retain(|o| o.target != *target);
				let id = entity.id.unwrap_or_else(|| EntityId::new().raw());
				let prefab = self.prefab(entity.prefab.as_ref()?).ok()?;
				let derived = *instance_ids(&prefab, id).get(target)?;
				let expanded = self.expand(&bare, id).ok()?;
				let found = find(&expanded, derived)?.clone();
				Some(self.spawned(&found, 1).0.components)
			}
			NodeSource::ReadOnly => None,
		}
	}
}

pub(crate) fn without_children(entity: &EntityDocument) -> EntityDocument {
	EntityDocument {
		id: entity.id,
		prefab: None,
		components: entity.components.clone(),
		..Default::default()
	}
}

pub(crate) fn find(entity: &EntityDocument, id: u64) -> Option<&EntityDocument> {
	if entity.id == Some(id) {
		return Some(entity);
	}
	entity.children.iter().find_map(|c| find(c, id))
}

pub fn entity_at<'a>(scene: &'a Document, path: &[usize]) -> Option<&'a EntityDocument> {
	let (first, rest) = path.split_first()?;
	rest.iter().try_fold(scene.entities.get(*first)?, |e, i| e.children.get(*i))
}

pub fn entity_at_mut<'a>(scene: &'a mut Document, path: &[usize]) -> Option<&'a mut EntityDocument> {
	let (first, rest) = path.split_first()?;
	rest.iter().try_fold(scene.entities.get_mut(*first)?, |e, i| e.children.get_mut(*i))
}

/// Gives every entity of the tree that has none an id, so instances can override it.
pub fn ensure_ids(entity: &mut EntityDocument) {
	if entity.id.is_none() {
		entity.id = Some(EntityId::new().raw());
	}
	entity.children.iter_mut().for_each(ensure_ids);
}


/// The changes `source` itself stores.
pub(crate) fn own_changes(scene: &Document, source: &NodeSource) -> Vec<(String, Value)> {
	match source {
		NodeSource::Own(path) => entity_at(scene, path).map(|e| e.components.clone()).unwrap_or_default(),
		NodeSource::Inner { instance, target } => entity_at(scene, instance)
			.and_then(|e| e.overrides.iter().find(|o| o.target == *target))
			.map(|o| o.components.clone())
			.unwrap_or_default(),
		NodeSource::ReadOnly => Vec::new(),
	}
}

pub(crate) fn remap_tree(entity: &mut EntityDocument, ids: &HashMap<u64, u64>) {
	for (_, value) in &mut entity.components {
		*value = remap_entities(value, ids);
	}
	entity.children.iter_mut().for_each(|c| remap_tree(c, ids));
}

pub(crate) fn find_mut(entity: &mut EntityDocument, id: u64) -> Option<&mut EntityDocument> {
	if entity.id == Some(id) {
		return Some(entity);
	}
	entity.children.iter_mut().find_map(|c| find_mut(c, id))
}

pub(crate) fn remove_entities(entity: &mut EntityDocument, ids: &[u64]) {
	entity.children.retain(|c| c.id.is_none_or(|id| !ids.contains(&id)));
	entity.children.iter_mut().for_each(|c| remove_entities(c, ids));
}
