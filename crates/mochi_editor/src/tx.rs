// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


//! One edit: the changes the inspector, the hierarchy, a gizmo or an MCP tool make, turned into ops. Each op is applied
//! right away, so the edit reads its own changes; the caller then sends the ops on or rolls them back.


use std::collections::HashMap;
use std::path::Path;

use mochi_ecs::{Component, EntityId, Environment, LocalTransform};
use mochi_files::asset_path::cooked_path;
use mochi_files::document::{Document, EntityDocument};
use mochi_files::mmaterial::Material;
use mochi_files::mmesh::MeshFile;
use mochi_files::prefab::{instance_ids, patch_components};
use mochi_math::{Transform, Vec3};
use mochi_reflect::{Reflect, Value};
use mochi_rendering::Model;

use crate::doc::{DocChange, SceneDoc};
use crate::locks::LockKey;
use crate::ops::{Op, locate};
use crate::scene_doc::{new_entity, reassign_ids, set_name, set_transform, transform};
use crate::registry::{holds_scene_settings, is_scene_setting, registry};
use crate::view::{INSTANCE_ONLY, NodeSource, ensure_ids, entity_at, find_mut, remap_tree, remove_entities};


/// What an edit did.
#[derive(Default)]
pub struct TxOutput {
	pub ops: Vec<Op>,
	/// Inverses in apply order: undoing applies them last first.
	pub inverses: Vec<Op>,
	pub changes: Vec<DocChange>,
	pub keys: Vec<LockKey>,
}


/// `Crate` becomes `Crate 2`, then `Crate 3`: the first one that is not `taken`.
fn next_name(name: &str, taken: impl Fn(&str) -> bool) -> String {
	let base = name.trim_end_matches(|c: char| c.is_ascii_digit()).trim_end();
	let base = if base.is_empty() { name } else { base };
	(2..).map(|n| format!("{base} {n}")).find(|n| !taken(n)).expect("some number is free")
}


pub struct Tx<'a> {
	doc: &'a mut SceneDoc,
	out: TxOutput,
}

impl<'a> Tx<'a> {
	pub fn new(doc: &'a mut SceneDoc) -> Self {
		Self {
			doc,
			out: TxOutput::default(),
		}
	}

	/// The scene with the edit's changes so far.
	pub fn doc(&mut self) -> &mut SceneDoc {
		self.doc
	}

	pub fn finish(self) -> TxOutput {
		self.out
	}

	/// Takes the changes back; returns what that changed.
	pub fn rollback(self) -> Vec<DocChange> {
		let mut changes = Vec::new();
		for inv in self.out.inverses.into_iter().rev() {
			if let Ok((_, change)) = self.doc.apply(&inv) {
				changes.push(change);
			}
		}
		changes
	}

	pub fn push(&mut self, op: Op) -> Result<(), String> {
		let keys = op.lock_keys(self.doc);
		let (inverse, change) = self.doc.apply(&op)?;
		self.out.keys.extend(keys);
		self.out.ops.push(op);
		self.out.inverses.push(inverse);
		self.out.changes.push(change);
		Ok(())
	}


	/// Adds `entity` at the end of the scene, or of the children of the document entity at `parent`. Returns its path.
	pub fn insert_entity(&mut self, parent: Option<&[usize]>, mut entity: EntityDocument) -> Result<Vec<usize>, String> {
		ensure_ids(&mut entity);
		if holds_scene_settings(&entity) && (parent.is_some() || self.doc.is_prefab() || self.doc.entities.iter().any(holds_scene_settings)) {
			return Err("Scene settings live on the scene's single Environment entity".into());
		}
		let parent = match parent {
			None => None,
			Some(path) => Some(
				entity_at(self.doc, path)
					.and_then(|e| e.id)
					.ok_or("The parent entity does not exist")?,
			),
		};
		let id = entity.id.expect("ensured above");
		self.push(Op::Insert {
			parent,
			index: None,
			entity,
		})?;
		locate(self.doc, id).ok_or_else(|| "The entity was not added".into())
	}

	/// Removes a document entity with its children, or leaves a prefab entity out of its instance. Returns its name.
	pub fn remove_node(&mut self, source: &NodeSource) -> Result<String, String> {
		match source {
			NodeSource::Own(path) => {
				let entity = entity_at(self.doc, path).ok_or("The entity does not exist")?;
				if holds_scene_settings(entity) {
					return Err("The Environment entity holds the scene settings and cannot be deleted".into());
				}
				let name = entity.name().unwrap_or("Entity").to_string();
				let id = entity.id.ok_or("The entity has no id")?;
				self.push(Op::Remove { id })?;
				Ok(name)
			}
			NodeSource::Inner { instance, target } => {
				let mut entity = entity_at(self.doc, instance).cloned().ok_or("The instance does not exist")?;
				entity.overrides.retain(|o| o.target != *target);
				entity.removed.push(*target);
				self.replace(entity)?;
				Ok("Prefab entity".into())
			}
			NodeSource::ReadOnly => Err("The entity belongs to a nested prefab; edit it in its own prefab".into()),
		}
	}

	fn replace(&mut self, entity: EntityDocument) -> Result<(), String> {
		let id = entity.id.ok_or("The entity has no id")?;
		self.push(Op::Replace { id, entity })
	}

	/// Puts `entity` (same id) in place of the document entity at `path`.
	pub fn replace_entity(&mut self, entity: EntityDocument) -> Result<(), String> {
		self.replace(entity)
	}

	/// Stores the full value of a node's component: in the entity, or as the instance's change to the prefab entity.
	pub fn set_node_component(&mut self, source: &NodeSource, name: &str, full: Value) -> Result<(), String> {
		let info = registry().get(name).ok_or_else(|| format!("No component `{name}`"))?;
		let change = match self.doc.base(source).as_ref().and_then(|b| b.iter().find(|(n, _)| n == name)) {
			Some((_, saved)) => info.complete(saved).ok().and_then(|base_full| full.changes_from(&base_full)),
			None => Some(full.minimal(&info.default_value())),
		};
		self.write_change(source, info.name(), change)
	}

	/// Removes a node's component; for prefab entities the instance records the removal.
	pub fn remove_node_component(&mut self, source: &NodeSource, name: &str) -> Result<(), String> {
		let in_base = self.doc.base(source).is_some_and(|b| b.iter().any(|(n, _)| n == name));
		self.write_change(source, name, in_base.then_some(Value::None))
	}

	/// Drops the instance's change to a component, so the prefab's value applies again.
	pub fn revert_node_component(&mut self, source: &NodeSource, name: &str) -> Result<(), String> {
		self.write_change(source, name, None)
	}

	/// `None` drops the stored entry; a value replaces it.
	fn write_change(&mut self, source: &NodeSource, name: &str, change: Option<Value>) -> Result<(), String> {
		let slot = self
			.doc
			.slot(source)
			.ok_or("The entity belongs to a nested prefab; edit it in its own prefab")?;
		self.push(Op::SetEntry {
			slot,
			component: name.to_string(),
			value: change,
			at: None,
		})
	}

	/// Changes the scene setting `T` (a component of the Environment entity, added when the scene has none).
	pub fn edit_environment<T: Component>(&mut self, edit: impl FnOnce(&mut T)) -> Result<(), String> {
		if self.doc.is_prefab() {
			return Err("Prefabs have no scene settings; open a scene to change them".into());
		}
		let index = match self.doc.entities.iter().position(|e| e.has(Environment::NAME)) {
			Some(i) => i,
			None => {
				let entity = crate::scene_doc::new_entity("Environment", Vec3::ZERO, vec![crate::scene_doc::component(Environment)]);
				self.insert_entity(None, entity)?[0]
			}
		};
		let source = NodeSource::Own(vec![index]);
		let mut settings: T = mochi_asset::read_component(&self.doc.entities[index]).unwrap_or_default();
		edit(&mut settings);
		self.set_node_component(&source, T::NAME, settings.to_value())
	}

	/// Copies components onto the document entity at `path`: same types are replaced, the rest added; scene settings only
	/// onto an Environment entity. Returns how many were applied.
	pub fn paste_components(&mut self, path: &[usize], comps: &[(String, Value)]) -> Result<usize, String> {
		let mut entity = entity_at(self.doc, path).cloned().ok_or("The entity does not exist")?;
		let environment = entity.has(Environment::NAME);
		let mut applied = 0;
		for (name, value) in comps.iter().filter(|(name, _)| environment || !is_scene_setting(name)) {
			entity.set_component(name, value.clone());
			applied += 1;
		}
		if applied > 0 {
			self.replace(entity)?;
		}
		Ok(applied)
	}

	/// Removes several nodes at once, in any order. Returns how many were removed; those inside another one go with it.
	pub fn remove_nodes(&mut self, sources: &[NodeSource]) -> Result<usize, String> {
		// By id: every removal shifts the paths of what comes after it.
		let id_at = |doc: &SceneDoc, path: &[usize]| entity_at(doc, path).and_then(|e| e.id).ok_or("The entity does not exist");
		let mut named = Vec::new();
		for source in sources {
			named.push(match source {
				NodeSource::Own(path) => (id_at(self.doc, path)?, None),
				NodeSource::Inner { instance, target } => (id_at(self.doc, instance)?, Some(*target)),
				NodeSource::ReadOnly => return Err("The entity belongs to a nested prefab; edit it in its own prefab".into()),
			});
		}
		let mut removed = 0;
		for (id, target) in named {
			let Some(path) = locate(self.doc, id) else { continue };
			self.remove_node(&match target {
				None => NodeSource::Own(path),
				Some(target) => NodeSource::Inner { instance: path, target },
			})?;
			removed += 1;
		}
		Ok(removed)
	}

	/// The placement of the document entity at `path` in the scene.
	pub fn world_transform(&self, path: &[usize]) -> Transform<f32> {
		(1..=path.len())
			.filter_map(|n| entity_at(self.doc, &path[..n]))
			.fold(Transform::default(), |parent, e| parent * transform(e).0)
	}

	/// Adds `entity`, whose transform is in scene space, under the document entity `parent`, at the same place in the
	/// scene. Returns its path.
	pub fn insert_at_world(&mut self, parent: Option<&[usize]>, mut entity: EntityDocument) -> Result<Vec<usize>, String> {
		if let Some(path) = parent {
			let local = self.world_transform(path).inverse() * transform(&entity).0;
			set_transform(&mut entity, &LocalTransform(local));
		}
		self.insert_entity(parent, entity)
	}

	/// Puts document entities under `parent` (or at the top of the scene), where they keep their place in the scene.
	pub fn move_entities(&mut self, ids: &[u64], parent: Option<u64>) -> Result<(), String> {
		for &id in ids {
			let path = locate(self.doc, id).ok_or("The entity does not exist")?;
			let mut entity = entity_at(self.doc, &path).cloned().ok_or("The entity does not exist")?;
			if holds_scene_settings(&entity) {
				return Err("The Environment entity stays at the top of the scene".into());
			}
			if let Some(p) = parent.and_then(|p| locate(self.doc, p))
				&& p.starts_with(&path)
			{
				return Err("An entity cannot go into itself or one of its children".into());
			}
			set_transform(&mut entity, &LocalTransform(self.world_transform(&path)));
			self.push(Op::Remove { id })?;
			let target = match parent {
				Some(p) => Some(locate(self.doc, p).ok_or("The new parent does not exist")?),
				None => None,
			};
			self.insert_at_world(target.as_deref(), entity)?;
		}
		Ok(())
	}

	/// Copies the document entity at `path` beside itself, under the next free name. Returns the id of the copy.
	pub fn duplicate(&mut self, path: &[usize]) -> Result<u64, String> {
		let mut copy = entity_at(self.doc, path).cloned().ok_or("The entity does not exist")?;
		if holds_scene_settings(&copy) {
			return Err("The Environment entity holds the scene settings; a scene has only one".into());
		}
		let parent = &path[..path.len() - 1];
		let siblings = if parent.is_empty() { &self.doc.entities } else { &entity_at(self.doc, parent).ok_or("The parent does not exist")?.children };
		let name = next_name(copy.name().unwrap_or("Entity"), |n| siblings.iter().any(|e| e.name() == Some(n)));
		set_name(&mut copy, &name);
		reassign_ids(&mut copy);
		let id = copy.id.expect("given above");
		self.insert_entity((!parent.is_empty()).then_some(parent), copy)?;
		Ok(id)
	}

	/// Puts document entities under a new entity at their middle. Returns its id.
	pub fn group(&mut self, ids: &[u64], name: &str) -> Result<u64, String> {
		let paths: Vec<_> = ids.iter().filter_map(|&id| locate(self.doc, id)).collect();
		if paths.is_empty() {
			return Err("Nothing to group".into());
		}
		let sum = paths.iter().fold(Vec3::ZERO, |sum, p| sum + self.world_transform(p).translation);
		let at = sum / paths.len() as f32;
		let path = self.insert_entity(None, new_entity(name, at, Vec::new()))?;
		let id = entity_at(self.doc, &path).and_then(|e| e.id).ok_or("The entity was not added")?;
		self.move_entities(ids, Some(id))?;
		Ok(id)
	}

	/// Drops every change the instance makes to its prefab, except its placement and name.
	pub fn revert_instance(&mut self, path: &[usize]) -> Result<(), String> {
		let mut entity = entity_at(self.doc, path).cloned().ok_or("The entity does not exist")?;
		entity.components.retain(|(n, _)| INSTANCE_ONLY.contains(&n.as_str()));
		entity.overrides.clear();
		entity.removed.clear();
		self.replace(entity)
	}

	/// Replaces the instance with plain entities: the prefab's, with the instance's changes and ids.
	pub fn unpack_instance(&mut self, path: &[usize]) -> Result<(), String> {
		let instance = entity_at(self.doc, path).cloned().ok_or("The entity does not exist")?;
		let mut expanded = self.doc.expand(&instance)?;
		expanded.id = instance.id;
		ensure_ids(&mut expanded);
		self.replace(expanded)
	}

	/// Writes the instance's changes into its prefab file and clears them from the instance (its placement and name
	/// stay). Returns the prefab path; its other instances need spawning again.
	pub fn apply_instance_to_prefab(&mut self, path: &[usize]) -> Result<String, String> {
		let instance = entity_at(self.doc, path).cloned().ok_or("The entity does not exist")?;
		let prefab_path = instance.prefab.clone().ok_or("not a prefab instance")?;
		let file = self.doc.project_dir().join(&prefab_path);
		let text = std::fs::read_to_string(&file).map_err(|e| format!("{prefab_path}: {e}"))?;
		let mut prefab = Document::from_text(&text).map_err(|e| format!("{prefab_path}: {e}"))?;
		let root = prefab.entities.first_mut().ok_or("the prefab has no entities")?;
		let applied: Vec<(String, Value)> = instance
			.components
			.iter()
			.filter(|(n, _)| !INSTANCE_ONLY.contains(&n.as_str()))
			.cloned()
			.collect();
		patch_components(&mut root.components, &applied);
		for o in &instance.overrides {
			if let Some(target) = find_mut(root, o.target) {
				patch_components(&mut target.components, &o.components);
			}
		}
		remove_entities(root, &instance.removed);
		std::fs::write(&file, prefab.to_text()).map_err(|e| format!("{prefab_path}: {e}"))?;
		self.doc.forget_prefab(&prefab_path);
		self.revert_instance(path)?;
		Ok(prefab_path)
	}

	/// Saves the entity at `path` with its children as `prefabs/<name>.mprefab.ron` and puts an instance of it in its
	/// place. Returns the prefab path.
	pub fn save_as_prefab(&mut self, path: &[usize]) -> Result<String, String> {
		let entity = entity_at(self.doc, path).cloned().ok_or("The entity does not exist")?;
		if entity.prefab.is_some() {
			return Err("this entity is already a prefab instance".into());
		}
		if holds_scene_settings(&entity) {
			return Err("prefabs cannot hold the Environment entity or scene settings".into());
		}
		let project_dir = self.doc.project_dir().to_path_buf();
		let rel = free_path(&project_dir, "prefabs", entity.name().unwrap_or("Prefab"), "mprefab.ron", false);

		let mut root = entity.clone();
		ensure_ids(&mut root);
		root.remove_component(LocalTransform::NAME);
		std::fs::create_dir_all(project_dir.join("prefabs")).map_err(|e| format!("prefabs: {e}"))?;
		let prefab = Document { entities: vec![root] };
		std::fs::write(project_dir.join(&rel), prefab.to_text()).map_err(|e| format!("{rel}: {e}"))?;

		let id = prefab.entities[0].id.unwrap_or_else(|| EntityId::new().raw());
		let instance = EntityDocument {
			id: Some(id),
			prefab: Some(rel.clone()),
			components: entity
				.components
				.iter()
				.filter(|(n, _)| INSTANCE_ONLY.contains(&n.as_str()))
				.cloned()
				.collect(),
			..Default::default()
		};
		self.replace(instance)?;
		// References from the rest of the scene follow the ids the instance gives the prefab's entities.
		let ids: HashMap<u64, u64> = instance_ids(&prefab, id);
		for index in 0..self.doc.entities.len() {
			let mut top = self.doc.entities[index].clone();
			remap_tree(&mut top, &ids);
			if top != self.doc.entities[index] {
				self.replace(top)?;
			}
		}
		Ok(rel)
	}

	/// Writes the materials of the node's model file to `materials/<model>_<slot>.mmaterial.ron` (textures stay in the
	/// model, as `models/car.glb#image0`) and makes the model use them in the slots it does not override yet. Reads the
	/// cooked model, so the model must have been shown or compiled.
	pub fn extract_materials(&mut self, source: &NodeSource) -> Result<String, String> {
		let saved = self.doc.node_component(source, Model::NAME).ok_or("no Model component")?;
		let mut model = Model::default();
		model.apply(&saved).map_err(|e| e.to_string())?;
		let mesh = model
			.mesh
			.path()
			.filter(|p| !p.is_empty())
			.ok_or("the model draws a shape, not a model file")?
			.to_string();
		let project_dir = self.doc.project_dir().to_path_buf();
		let target = project_dir.join("target");
		let bytes = std::fs::read(target.join(cooked_path(&mesh)))
			.map_err(|_| format!("'{mesh}' is not cooked yet; open it in the viewport or compile"))?;
		let file = MeshFile::load(&bytes).map_err(|e| format!("{mesh}: {e}"))?;
		let stem = Path::new(&mesh).file_stem().and_then(|s| s.to_str()).unwrap_or("model").to_string();
		let mut written = 0;
		for (slot, desc) in file.meta().slots.iter().enumerate() {
			if desc.material.is_empty() || model.materials.get(slot).is_some_and(|m| !m.is_empty()) {
				continue;
			}
			let cooked = std::fs::read(target.join(&desc.material)).map_err(|e| format!("{}: {e}", desc.material))?;
			let material = Material::from_bytes(&cooked)
				.map_err(|e| format!("{}: {e}", desc.material))?
				.source();
			let name = format!(
				"{stem}_{}",
				if desc.name.is_empty() {
					slot.to_string()
				} else {
					desc.name.clone()
				}
			);
			let rel = free_path(&project_dir, "materials", &name, "mmaterial.ron", true);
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
		self.set_node_component(source, Model::NAME, model.to_value())?;
		Ok(format!("Extracted {written} material(s) from {mesh}"))
	}
}


/// `<dir>/<name>.<ext>` with the name made safe, numbered when taken.
fn free_path(project_dir: &Path, dir: &str, name: &str, ext: &str, lowercase: bool) -> String {
	let stem: String = name
		.chars()
		.map(|c| match c.is_ascii_alphanumeric() || c == '_' || c == '-' {
			true if lowercase => c.to_ascii_lowercase(),
			true => c,
			false => '_',
		})
		.collect();
	(1..)
		.map(|n| match n {
			1 => format!("{dir}/{stem}.{ext}"),
			n => format!("{dir}/{stem}_{n}.{ext}"),
		})
		.find(|rel| !project_dir.join(rel).exists())
		.unwrap_or_default()
}


#[cfg(test)]
mod tests {
	use super::*;
	use crate::scene_doc::new_entity;

	fn doc(names: &[&str]) -> SceneDoc {
		let entities = names.iter().map(|n| new_entity(*n, Vec3::ZERO, Vec::new())).collect();
		SceneDoc::new(std::env::temp_dir(), "test.mscene.ron", Document { entities })
	}

	#[test]
	fn edits_roll_back_and_report_changes() {
		let mut doc = doc(&["A"]);
		let before = doc.document().clone();
		let mut tx = Tx::new(&mut doc);
		tx.insert_entity(Some(&[0]), new_entity("Kid", Vec3::ZERO, Vec::new())).unwrap();
		tx.set_node_component(
			&NodeSource::Own(vec![0]),
			"PointLight",
			mochi_rendering::PointLight::default().to_value(),
		)
		.unwrap();
		assert_eq!(tx.doc().entities[0].children.len(), 1);
		let changes = tx.rollback();
		assert_eq!(changes.len(), 2);
		assert_eq!(*doc.document(), before);
	}

	#[test]
	fn moved_entities_keep_their_place_in_the_scene() {
		let mut doc = doc(&["A", "B"]);
		let mut tx = Tx::new(&mut doc);
		let id = |tx: &mut Tx, i: usize| tx.doc().entities[i].id.unwrap();
		let (a, b) = (id(&mut tx, 0), id(&mut tx, 1));
		let place = |tx: &mut Tx, i: usize, x: f32| {
			let t = LocalTransform(Transform { translation: Vec3::new(x, 0.0, 0.0), scale: Vec3::new(2.0, 2.0, 2.0), ..Default::default() });
			tx.set_node_component(&NodeSource::Own(vec![i]), LocalTransform::NAME, t.to_value()).unwrap();
		};
		place(&mut tx, 0, 4.0);
		place(&mut tx, 1, 10.0);
		tx.move_entities(&[b], Some(a)).unwrap();
		assert_eq!(transform(&tx.doc().entities[0].children[0]).translation.x, 3.0);
		assert_eq!(tx.world_transform(&[0, 0]).translation.x, 10.0);
		assert!(tx.move_entities(&[a], Some(b)).is_err(), "not into its own child");
		tx.move_entities(&[b], None).unwrap();
		assert_eq!(transform(&tx.doc().entities[1]).translation.x, 10.0);

		let group = tx.group(&[a, b], "Group").unwrap();
		assert_eq!(tx.doc().entities[0].id, Some(group));
		assert_eq!((tx.world_transform(&[0]).translation.x, tx.world_transform(&[0, 1]).translation.x), (7.0, 10.0));
		tx.duplicate(&[0, 1]).unwrap();
		assert_eq!(tx.doc().entities[0].children[2].name(), Some("B 2"));
		let removed = [vec![0, 0], vec![0, 2], vec![0]].map(NodeSource::Own);
		assert_eq!(tx.remove_nodes(&removed), Ok(3));
		assert!(tx.doc().entities.is_empty());
	}

	#[test]
	fn the_environment_stays_single() {
		let mut doc = doc(&["A"]);
		let mut tx = Tx::new(&mut doc);
		tx.edit_environment(|sky: &mut mochi_rendering::SkySettings| sky.hdri_path = "a.hdr".into())
			.unwrap();
		tx.edit_environment(|sky: &mut mochi_rendering::SkySettings| sky.hdri_path = "b.hdr".into())
			.unwrap();
		let out = tx.finish();
		assert_eq!(doc.entities.iter().filter(|e| e.has(Environment::NAME)).count(), 1);
		assert!(matches!(out.changes[0], DocChange::RootInserted(1)));
		assert!(Tx::new(&mut doc).remove_node(&NodeSource::Own(vec![1])).is_err());
	}
}
