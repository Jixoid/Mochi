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

use mochi::ecs::{Component, EntityId, LocalTransform, Name};
use mochi::reflect::{Reflect, Value};
use mochi::rendering::Model;
use mochi_files::asset_path::cooked_path;
use mochi_files::document::{Document, EntityDocument};
use mochi_files::mmaterial::Material;
use mochi_files::mmesh::MeshFile;
use mochi_files::prefab::{MAX_PREFAB_DEPTH, expand_instance, instance_ids, patch_components, remap_entities};

use super::inspector::reflect_ui::{holds_scene_settings, registry};
use super::state::EditorState;


/// Components of an instance root that belong to the instance, not the prefab: "Apply to Prefab" and "Revert All"
/// leave them alone.
const INSTANCE_ONLY: [&str; 2] = [LocalTransform::NAME, Name::NAME];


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


struct Loader<'a> {
	cache: &'a mut PrefabCache,
	dir: &'a Path,
}

impl Loader<'_> {
	fn prefab(&mut self, path: &str) -> Result<Arc<Document>, String> {
		self.cache.get(self.dir, path)
	}

	fn expand(&mut self, instance: &EntityDocument, id: u64) -> Result<EntityDocument, String> {
		expand_instance(instance, id, |p| self.prefab(p))
	}

	fn own(&mut self, entity: &EntityDocument, path: Vec<usize>) -> Node {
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
		let locals: HashMap<u64, u64> = instance_ids(&prefab, id).into_iter().map(|(local, derived)| (derived, local)).collect();
		let inner = expanded.children.len() - entity.children.len();
		let mut children: Vec<Node> = expanded.children[..inner].iter().map(|c| self.inner(c, &path, entity, &locals, 1)).collect();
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
	fn inner(&mut self, entity: &EntityDocument, path: &[usize], instance: &EntityDocument, locals: &HashMap<u64, u64>, depth: usize) -> Node {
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
	fn spawned(&mut self, entity: &EntityDocument, depth: usize) -> (EntityDocument, Vec<EntityDocument>) {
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

	fn uses(&mut self, entity: &EntityDocument, path: &str, depth: usize) -> bool {
		if depth >= MAX_PREFAB_DEPTH {
			return false;
		}
		let through_prefab = entity.prefab.as_ref().is_some_and(|p| {
			p == path || self.prefab(p).is_ok_and(|doc| doc.entities.iter().any(|e| self.uses(e, path, depth + 1)))
		});
		through_prefab || entity.children.iter().any(|c| self.uses(c, path, depth))
	}

	/// The components of `source` without its own changes: what its prefab gives it. `None` for document entities that
	/// are not instances.
	fn base(&mut self, scene: &Document, source: &NodeSource) -> Option<Vec<(String, Value)>> {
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

fn without_children(entity: &EntityDocument) -> EntityDocument {
	EntityDocument {
		id: entity.id,
		prefab: None,
		components: entity.components.clone(),
		..Default::default()
	}
}

fn find(entity: &EntityDocument, id: u64) -> Option<&EntityDocument> {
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


impl EditorState {
	fn loader(&mut self) -> (Loader<'_>, &Document) {
		(
			Loader {
				cache: &mut self.prefabs,
				dir: &self.entry.project_dir,
			},
			&self.scene,
		)
	}

	/// The hierarchy of the open scene.
	pub fn view(&mut self) -> Vec<Node> {
		let (mut loader, scene) = self.loader();
		scene.entities.iter().enumerate().map(|(i, e)| loader.own(e, vec![i])).collect()
	}

	/// The hierarchy below one scene entity.
	pub fn root_view(&mut self, index: usize) -> Option<Node> {
		let (mut loader, scene) = self.loader();
		Some(loader.own(scene.entities.get(index)?, vec![index]))
	}

	/// Hierarchy positions of the selection below its scene entity (empty when the scene entity itself is selected).
	pub fn selected_positions(&self) -> &[usize] {
		match (&self.selected_child, self.selected_index) {
			(Some((root, positions)), Some(index)) if *root == index => positions,
			_ => &[],
		}
	}

	/// The selected node.
	pub fn selected_node(&mut self) -> Option<Node> {
		let index = self.selected_index?;
		let positions = self.selected_positions().to_vec();
		let mut node = self.root_view(index)?;
		for p in positions {
			if p >= node.children.len() {
				return None;
			}
			node = node.children.swap_remove(p);
		}
		Some(node)
	}

	/// The saved value of a node's component, with what its prefab gives it.
	pub fn node_component(&mut self, source: &NodeSource, name: &str) -> Option<Value> {
		let (mut loader, scene) = self.loader();
		match source {
			NodeSource::Own(path) if entity_at(scene, path)?.prefab.is_none() => entity_at(scene, path)?.component(name).cloned(),
			NodeSource::ReadOnly => None,
			_ => {
				let mut components = loader.base(scene, source)?;
				patch_components(&mut components, &own_changes(scene, source));
				components.into_iter().find(|(n, _)| n == name).map(|(_, v)| v)
			}
		}
	}

	/// Stores the full value of a node's component: in the entity, or as the instance's change to the prefab entity.
	pub fn set_node_component(&mut self, source: &NodeSource, name: &str, full: Value) {
		let Some(info) = registry().get(name) else { return };
		let default = info.default_value();
		let base = {
			let (mut loader, scene) = self.loader();
			loader.base(scene, source)
		};
		let change = match base.as_ref().and_then(|b| b.iter().find(|(n, _)| n == name)) {
			Some((_, saved)) => info.complete(saved).ok().and_then(|base_full| full.changes_from(&base_full)),
			None => Some(full.minimal(&default)),
		};
		self.write_change(source, name, change);
		self.sync_node(source, name, Some(full));
	}

	/// Removes a node's component; for prefab entities the instance records the removal.
	pub fn remove_node_component(&mut self, source: &NodeSource, name: &str) {
		let in_base = {
			let (mut loader, scene) = self.loader();
			loader.base(scene, source).is_some_and(|b| b.iter().any(|(n, _)| n == name))
		};
		self.write_change(source, name, in_base.then_some(Value::None));
		self.sync_node(source, name, None);
	}

	/// Drops the instance's change to a component, so the prefab's value applies again.
	pub fn revert_node_component(&mut self, source: &NodeSource, name: &str) {
		self.write_change(source, name, None);
		self.sync_node(source, name, None);
	}

	/// `None` drops the entry; a value replaces it.
	fn write_change(&mut self, source: &NodeSource, name: &str, change: Option<Value>) {
		let slot = match source {
			NodeSource::Own(path) => entity_at_mut(&mut self.scene, path).map(|e| &mut e.components),
			NodeSource::Inner { instance, target } => entity_at_mut(&mut self.scene, instance).map(|e| &mut e.override_mut(*target).components),
			NodeSource::ReadOnly => None,
		};
		let Some(components) = slot else { return };
		match change {
			Some(value) => match components.iter_mut().find(|(n, _)| n == name) {
				Some((_, v)) => *v = value,
				None => components.push((name.to_string(), value)),
			},
			None => components.retain(|(n, _)| n != name),
		}
		if let NodeSource::Inner { instance, .. } = source
			&& let Some(entity) = entity_at_mut(&mut self.scene, instance)
		{
			entity.overrides.retain(|o| !o.components.is_empty());
		}
		self.dirty = true;
	}

	/// Shows a node's change in the viewport: a top-level plain entity's component directly, anything else by spawning
	/// its scene entity again.
	fn sync_node(&self, source: &NodeSource, name: &str, full: Option<Value>) {
		match (source, full) {
			(NodeSource::Own(path), Some(full)) if path.len() == 1 && self.scene.entities.get(path[0]).is_some_and(|e| e.prefab.is_none()) => {
				if let Some(name) = registry().get(name).map(|i| i.name()) {
					self.vp_ctrl.set_component(path[0], name, full);
				}
			}
			_ => self.respawn(source.root()),
		}
	}

	/// Spawns a scene entity again in the viewport.
	pub fn respawn(&self, index: Option<usize>) {
		if let Some(index) = index
			&& let Some(entity) = self.scene.entities.get(index)
		{
			self.vp_ctrl.replace_entity(index, entity.clone());
		}
	}

	/// Leaves the selected prefab entity out of its instance, or removes the selected child entity. Returns false when
	/// the selection is a scene entity (deleted by the caller) or cannot be removed.
	pub fn remove_selected_child(&mut self) -> bool {
		let Some(node) = self.selected_node() else { return false };
		match &node.source {
			NodeSource::Inner { instance, target } => {
				if let Some(entity) = entity_at_mut(&mut self.scene, instance) {
					entity.overrides.retain(|o| o.target != *target);
					entity.removed.push(*target);
				}
			}
			NodeSource::Own(path) if path.len() > 1 => {
				let (last, parent) = path.split_last().unwrap_or((&0, &[]));
				if let Some(parent) = entity_at_mut(&mut self.scene, parent) {
					parent.children.remove(*last);
				}
			}
			_ => return false,
		}
		self.dirty = true;
		self.respawn(node.source.root());
		self.selected_child = None;
		true
	}

	/// Writes the instance's changes into its prefab file and clears them from the instance (its placement and name
	/// stay). Returns the prefab path.
	pub fn apply_instance_to_prefab(&mut self, path: &[usize]) -> Result<String, String> {
		let instance = entity_at(&self.scene, path).cloned().ok_or("no such entity")?;
		let prefab_path = instance.prefab.clone().ok_or("not a prefab instance")?;
		let mut prefab = (*self.prefabs.get(&self.entry.project_dir, &prefab_path)?).clone();
		let root = prefab.entities.first_mut().ok_or("the prefab has no entities")?;
		let applied: Vec<(String, Value)> = instance.components.iter().filter(|(n, _)| !INSTANCE_ONLY.contains(&n.as_str())).cloned().collect();
		patch_components(&mut root.components, &applied);
		for o in &instance.overrides {
			if let Some(target) = find_mut(root, o.target) {
				patch_components(&mut target.components, &o.components);
			}
		}
		remove_entities(root, &instance.removed);
		std::fs::write(self.entry.project_dir.join(&prefab_path), prefab.to_text()).map_err(|e| format!("{prefab_path}: {e}"))?;
		self.prefabs.forget(&prefab_path);
		self.revert_instance(path);
		self.respawn_instances_of(&prefab_path);
		Ok(prefab_path)
	}

	/// Saves the entity at `path` with its children as `prefabs/<name>.mprefab.ron` and puts an instance of it in its
	/// place. Returns the prefab path.
	pub fn save_as_prefab(&mut self, path: &[usize]) -> Result<String, String> {
		let entity = entity_at(&self.scene, path).cloned().ok_or("no such entity")?;
		if entity.prefab.is_some() {
			return Err("this entity is already a prefab instance".into());
		}
		if holds_scene_settings(&entity) {
			return Err("prefabs cannot hold the Environment entity or scene settings".into());
		}
		let stem: String = entity
			.name()
			.unwrap_or("Prefab")
			.chars()
			.map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' })
			.collect();
		let dir = self.entry.project_dir.join("prefabs");
		let rel = (1..)
			.map(|n| if n == 1 { format!("prefabs/{stem}.mprefab.ron") } else { format!("prefabs/{stem}_{n}.mprefab.ron") })
			.find(|rel| !self.entry.project_dir.join(rel).exists())
			.unwrap_or_default();

		let mut root = entity.clone();
		ensure_ids(&mut root);
		root.remove_component(LocalTransform::NAME);
		std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
		let prefab = Document { entities: vec![root] };
		std::fs::write(self.entry.project_dir.join(&rel), prefab.to_text()).map_err(|e| format!("{rel}: {e}"))?;

		let id = prefab.entities[0].id.unwrap_or_else(|| EntityId::new().raw());
		let instance = EntityDocument {
			id: Some(id),
			prefab: Some(rel.clone()),
			components: entity.components.iter().filter(|(n, _)| INSTANCE_ONLY.contains(&n.as_str())).cloned().collect(),
			..Default::default()
		};
		// References from the rest of the scene follow the ids the instance gives the prefab's entities.
		let ids = instance_ids(&prefab, id);
		if let Some(slot) = entity_at_mut(&mut self.scene, path) {
			*slot = instance;
		}
		for entity in &mut self.scene.entities {
			remap_tree(entity, &ids);
		}
		self.dirty = true;
		self.reload_viewport_scene();
		Ok(rel)
	}

	/// Drops every change the instance makes to its prefab, except its placement and name.
	pub fn revert_instance(&mut self, path: &[usize]) {
		if let Some(entity) = entity_at_mut(&mut self.scene, path) {
			entity.components.retain(|(n, _)| INSTANCE_ONLY.contains(&n.as_str()));
			entity.overrides.clear();
			entity.removed.clear();
			self.dirty = true;
		}
		self.respawn(path.first().copied());
	}

	/// Replaces the instance with plain entities: the prefab's, with the instance's changes and ids.
	pub fn unpack_instance(&mut self, path: &[usize]) -> Result<(), String> {
		let instance = entity_at(&self.scene, path).cloned().ok_or("no such entity")?;
		let id = instance.id.unwrap_or_else(|| EntityId::new().raw());
		let (mut loader, _) = self.loader();
		let mut expanded = loader.expand(&instance, id)?;
		ensure_ids(&mut expanded);
		if let Some(slot) = entity_at_mut(&mut self.scene, path) {
			*slot = expanded;
		}
		self.dirty = true;
		self.respawn(path.first().copied());
		Ok(())
	}

	/// Spawns again every scene entity that contains an instance of `path`, directly or through other prefabs.
	pub fn respawn_instances_of(&mut self, path: &str) {
		self.prefabs.forget(path);
		let (mut loader, scene) = self.loader();
		let users: Vec<usize> = (0..scene.entities.len()).filter(|i| loader.uses(&scene.entities[*i], path, 0)).collect();
		for i in users {
			self.respawn(Some(i));
		}
	}
}

/// The changes `source` itself stores.
fn own_changes(scene: &Document, source: &NodeSource) -> Vec<(String, Value)> {
	match source {
		NodeSource::Own(path) => entity_at(scene, path).map(|e| e.components.clone()).unwrap_or_default(),
		NodeSource::Inner { instance, target } => entity_at(scene, instance)
			.and_then(|e| e.overrides.iter().find(|o| o.target == *target))
			.map(|o| o.components.clone())
			.unwrap_or_default(),
		NodeSource::ReadOnly => Vec::new(),
	}
}

fn remap_tree(entity: &mut EntityDocument, ids: &HashMap<u64, u64>) {
	for (_, value) in &mut entity.components {
		*value = remap_entities(value, ids);
	}
	entity.children.iter_mut().for_each(|c| remap_tree(c, ids));
}

fn find_mut(entity: &mut EntityDocument, id: u64) -> Option<&mut EntityDocument> {
	if entity.id == Some(id) {
		return Some(entity);
	}
	entity.children.iter_mut().find_map(|c| find_mut(c, id))
}

fn remove_entities(entity: &mut EntityDocument, ids: &[u64]) {
	entity.children.retain(|c| c.id.is_none_or(|id| !ids.contains(&id)));
	entity.children.iter_mut().for_each(|c| remove_entities(c, ids));
}


impl EditorState {
	/// Writes the materials of the selected node's model file to `materials/<model>_<slot>.mmaterial.ron` (textures stay
	/// in the model, as `models/car.glb#image0`) and makes the model use them in the slots it does not override yet.
	/// Reads the cooked model, so the model must have been shown or compiled.
	pub fn extract_materials(&mut self, source: &NodeSource) -> Result<String, String> {
		let saved = self.node_component(source, Model::NAME).ok_or("no Model component")?;
		let mut model = Model::default();
		model.apply(&saved).map_err(|e| e.to_string())?;
		let mesh = model.mesh.path().filter(|p| !p.is_empty()).ok_or("the model draws a shape, not a model file")?.to_string();
		let project_dir = self.entry.project_dir.clone();
		let target = project_dir.join("target");
		let bytes = std::fs::read(target.join(cooked_path(&mesh))).map_err(|_| format!("'{mesh}' is not cooked yet; open it in the viewport or compile"))?;
		let file = MeshFile::load(&bytes).map_err(|e| format!("{mesh}: {e}"))?;
		let stem = Path::new(&mesh).file_stem().and_then(|s| s.to_str()).unwrap_or("model").to_string();
		let mut written = 0;
		for (slot, desc) in file.meta().slots.iter().enumerate() {
			if desc.material.is_empty() || model.materials.get(slot).is_some_and(|m| !m.is_empty()) {
				continue;
			}
			let cooked = std::fs::read(target.join(&desc.material)).map_err(|e| format!("{}: {e}", desc.material))?;
			let material = Material::from_bytes(&cooked).map_err(|e| format!("{}: {e}", desc.material))?.source();
			let name: String = format!("{stem}_{}", if desc.name.is_empty() { slot.to_string() } else { desc.name.clone() })
				.chars()
				.map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c.to_ascii_lowercase() } else { '_' })
				.collect();
			let rel = (1..)
				.map(|n| if n == 1 { format!("materials/{name}.mmaterial.ron") } else { format!("materials/{name}_{n}.mmaterial.ron") })
				.find(|rel| !project_dir.join(rel).exists())
				.unwrap_or_default();
			let text = ron::ser::to_string_pretty(&material, ron::ser::PrettyConfig::default()).map_err(|e| e.to_string())?;
			std::fs::create_dir_all(project_dir.join("materials")).map_err(|e| e.to_string())?;
			std::fs::write(project_dir.join(&rel), text).map_err(|e| format!("{rel}: {e}"))?;
			if model.materials.len() <= slot {
				model.materials.resize(slot + 1, String::new());
			}
			model.materials[slot] = rel;
			written += 1;
		}
		if written == 0 {
			return Err(format!("'{mesh}' has no materials left to extract"));
		}
		self.set_node_component(source, Model::NAME, model.to_value());
		Ok(format!("Extracted {written} material(s) from {mesh}"))
	}
}


#[cfg(test)]
mod tests {
	use super::*;
	use mochi::rendering::PointLight;

	struct TempDir(std::path::PathBuf);

	impl Drop for TempDir {
		fn drop(&mut self) {
			let _ = std::fs::remove_dir_all(&self.0);
		}
	}

	fn light(intensity: f32) -> Value {
		let light = PointLight {
			intensity,
			..Default::default()
		};
		light.to_value().minimal(&PointLight::default().to_value())
	}

	/// A project with `prefabs/lamp.mprefab.ron` (root 1 with a light child 2) and a scene with one instance of it.
	fn lamp_project(name: &str) -> (TempDir, EditorState) {
		let dir = TempDir(std::env::temp_dir().join(format!("mochi_studio_prefabs_{name}_{}", std::process::id())));
		std::fs::create_dir_all(dir.0.join("prefabs")).unwrap();
		let prefab = Document {
			entities: vec![EntityDocument {
				id: Some(1),
				components: vec![("Name".into(), Value::String("Lamp".into()))],
				children: vec![EntityDocument {
					id: Some(2),
					components: vec![("Name".into(), Value::String("Bulb".into())), (PointLight::NAME.into(), light(2.0))],
					..Default::default()
				}],
				..Default::default()
			}],
		};
		std::fs::write(dir.0.join("prefabs/lamp.mprefab.ron"), prefab.to_text()).unwrap();
		let scene = Document {
			entities: vec![EntityDocument {
				id: Some(100),
				prefab: Some("prefabs/lamp.mprefab.ron".into()),
				components: vec![(LocalTransform::NAME.into(), LocalTransform::new(mochi::math::Vec3::new(1.0, 0.0, 0.0)).to_value())],
				..Default::default()
			}],
		};
		let state = crate::editor::test_state(dir.0.clone(), scene);
		(dir, state)
	}

	fn intensity(state: &mut EditorState, source: &NodeSource) -> f32 {
		let mut light = PointLight::default();
		light.apply(&state.node_component(source, PointLight::NAME).unwrap()).unwrap();
		light.intensity
	}

	#[test]
	fn edits_of_prefab_entities_become_overrides_and_revert() {
		let (_dir, mut state) = lamp_project("overrides");
		let view = state.view();
		let bulb = &view[0].children[0];
		assert_eq!(bulb.entity.name(), Some("Bulb"));
		let source = NodeSource::Inner { instance: vec![0], target: 2 };
		assert_eq!(bulb.source, source);
		assert_eq!(bulb.entity.id, Some(mochi_files::prefab::instance_entity_id(100, 2)));

		let mut brighter = PointLight::default();
		brighter.apply(&light(2.0)).unwrap();
		brighter.intensity = 5.0;
		state.set_node_component(&source, PointLight::NAME, brighter.to_value());
		let instance = &state.scene.entities[0];
		assert_eq!(instance.overrides.len(), 1);
		assert_eq!(instance.overrides[0].components, vec![(PointLight::NAME.to_string(), Value::Struct(vec![("intensity".into(), Value::Float(5.0))]))]);
		assert_eq!(intensity(&mut state, &source), 5.0);
		assert_eq!(state.view()[0].children[0].overridden, vec![PointLight::NAME.to_string()]);

		state.remove_node_component(&source, PointLight::NAME);
		assert_eq!(state.scene.entities[0].overrides[0].components[0].1, Value::None);
		assert!(!state.view()[0].children[0].entity.has(PointLight::NAME));

		state.revert_node_component(&source, PointLight::NAME);
		assert!(state.scene.entities[0].overrides.is_empty());
		assert_eq!(intensity(&mut state, &source), 2.0);
	}

	#[test]
	fn apply_writes_the_prefab_and_unpack_keeps_ids() {
		let (dir, mut state) = lamp_project("apply");
		let source = NodeSource::Inner { instance: vec![0], target: 2 };
		let brighter = PointLight {
			intensity: 7.0,
			..Default::default()
		};
		state.set_node_component(&source, PointLight::NAME, brighter.to_value());
		state.set_node_component(&NodeSource::Own(vec![0]), Name::NAME, Name::new("Desk Lamp").to_value());

		state.apply_instance_to_prefab(&[0]).unwrap();
		let instance = &state.scene.entities[0];
		assert!(instance.overrides.is_empty());
		assert!(instance.has(LocalTransform::NAME) && instance.has(Name::NAME), "placement and name stay on the instance");
		let saved = Document::from_text(&std::fs::read_to_string(dir.0.join("prefabs/lamp.mprefab.ron")).unwrap()).unwrap();
		assert_eq!(saved.entities[0].name(), Some("Lamp"));
		assert_eq!(intensity(&mut state, &source), 7.0);

		state.unpack_instance(&[0]).unwrap();
		let plain = &state.scene.entities[0];
		assert_eq!(plain.prefab, None);
		assert_eq!(plain.name(), Some("Desk Lamp"));
		assert_eq!(plain.children[0].id, Some(mochi_files::prefab::instance_entity_id(100, 2)));
	}

	#[test]
	fn save_as_prefab_puts_an_instance_in_place() {
		let dir = TempDir(std::env::temp_dir().join(format!("mochi_studio_prefabs_save_{}", std::process::id())));
		std::fs::create_dir_all(&dir.0).unwrap();
		let mut entity = crate::editor::scene_doc::new_entity("Crate", mochi::math::Vec3::new(0.0, 2.0, 0.0), Vec::new());
		entity.children.push(EntityDocument {
			components: vec![("Name".into(), Value::String("Lid".into()))],
			..Default::default()
		});
		let mut state = crate::editor::test_state(dir.0.clone(), Document { entities: vec![entity] });
		let rel = state.save_as_prefab(&[0]).unwrap();
		assert_eq!(rel, "prefabs/Crate.mprefab.ron");
		let instance = &state.scene.entities[0];
		assert_eq!(instance.prefab.as_deref(), Some(rel.as_str()));
		assert!(instance.children.is_empty());
		let view = state.view();
		assert_eq!(view[0].entity.name(), Some("Crate"));
		assert_eq!(view[0].children[0].entity.name(), Some("Lid"));
		assert!(matches!(view[0].children[0].source, NodeSource::Inner { .. }), "every prefab entity gets an id");
		let prefab = Document::from_text(&std::fs::read_to_string(dir.0.join(&rel)).unwrap()).unwrap();
		assert!(!prefab.entities[0].has(LocalTransform::NAME), "the prefab sits at its origin");
	}
}
