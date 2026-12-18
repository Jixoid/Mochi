// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


//! Prefab instances. An instance is an entity with `prefab` set; [`instantiate`] turns it into the prefab's entity
//! tree with the instance's changes applied. The loader spawns that tree, and Studio shows and edits it.
//!
//! - The instance's components are patched onto the prefab root's, its `overrides` onto the other prefab entities
//!   (by their id in the prefab), and a component value of `None` removes that component.
//! - Entities listed in `removed` are left out with their children; the instance's children are added to the root.
//! - The root takes the instance's id. Every other prefab entity with an id gets one derived from the instance's id
//!   and its id in the prefab ([`instance_entity_id`]), so it is the same on every load, and entity references inside
//!   the prefab follow these ids.
//! - Prefab instances inside the prefab stay instances; they are expanded when they are spawned in turn. A prefab whose
//!   root is an instance (a variant of another prefab) is expanded through to the base by [`expand_instance`].


use std::collections::HashMap;
use std::sync::Arc;

use mochi_reflect::Value;

use crate::document::{Document, EntityDocument};


/// Prefabs nesting deeper than this are rejected, which also catches a prefab that contains itself.
pub const MAX_PREFAB_DEPTH: usize = 16;

/// The id an instance gives the prefab entity `local`.
pub fn instance_entity_id(instance: u64, local: u64) -> u64 {
	let id = splitmix(instance ^ splitmix(local));
	if id == 0 { 1 } else { id }
}

fn splitmix(mut x: u64) -> u64 {
	x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
	x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
	x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
	x ^ (x >> 31)
}

/// Patches `changes` onto `components`: an existing component is patched field by field, a new one is added, and
/// `None` removes one.
pub fn patch_components(components: &mut Vec<(String, Value)>, changes: &[(String, Value)]) {
	for (name, change) in changes {
		let existing = components.iter().position(|(n, _)| n == name);
		match (existing, change) {
			(Some(i), Value::None) => {
				components.remove(i);
			}
			(None, Value::None) => {}
			(Some(i), change) => components[i].1 = components[i].1.patched(change),
			(None, change) => components.push((name.clone(), change.clone())),
		}
	}
}

/// `value` with every entity reference found in `map` replaced.
pub fn remap_entities(value: &Value, map: &HashMap<u64, u64>) -> Value {
	let fields = |f: &[(String, Value)]| f.iter().map(|(n, v)| (n.clone(), remap_entities(v, map))).collect();
	match value {
		Value::Entity(id) => Value::Entity(map.get(id).copied().unwrap_or(*id)),
		Value::List(items) => Value::List(items.iter().map(|v| remap_entities(v, map)).collect()),
		Value::Struct(f) => Value::Struct(fields(f)),
		Value::Variant(name, f) => Value::Variant(name.clone(), fields(f)),
		other => other.clone(),
	}
}

/// Maps each id of the prefab's entities to the id it has in the instance `instance_id`.
pub fn instance_ids(prefab: &Document, instance_id: u64) -> HashMap<u64, u64> {
	let mut map = HashMap::new();
	for (_, entity) in prefab.flatten() {
		if let Some(id) = entity.id {
			map.insert(id, instance_entity_id(instance_id, id));
		}
	}
	if let Some(root) = prefab.entities.first().and_then(|r| r.id) {
		map.insert(root, instance_id);
	}
	map
}

/// The entity tree of `instance` (an entity with `prefab`) as a plain entity: `prefab` is the prefab's document and
/// `instance_id` the instance's id (callers pick a fresh one when the instance has none). Returns `None` when the
/// prefab has no entities.
pub fn instantiate(instance: &EntityDocument, prefab: &Document, instance_id: u64) -> Option<EntityDocument> {
	let root = prefab.entities.first()?;
	let map = instance_ids(prefab, instance_id);
	let mut out = copy_with_ids(root, &map, &instance.removed);
	out.id = Some(instance_id);
	for o in &instance.overrides {
		let changes: Vec<(String, Value)> = o.components.iter().map(|(n, v)| (n.clone(), remap_entities(v, &map))).collect();
		if let Some(target) = map.get(&o.target).and_then(|id| find_mut(&mut out, *id)) {
			patch_components(&mut target.components, &changes);
		}
	}
	let own: Vec<(String, Value)> = instance.components.iter().map(|(n, v)| (n.clone(), remap_entities(v, &map))).collect();
	patch_components(&mut out.components, &own);
	out.children.extend(instance.children.iter().cloned());
	Some(out)
}

/// [`instantiate`] repeated until the root is no longer an instance (for prefab variants). `prefab` loads a prefab by its
/// path.
pub fn expand_instance(
	instance: &EntityDocument,
	instance_id: u64,
	mut prefab: impl FnMut(&str) -> Result<Arc<Document>, String>,
) -> Result<EntityDocument, String> {
	let mut current = instance.clone();
	for _ in 0..MAX_PREFAB_DEPTH {
		let Some(path) = current.prefab.clone() else {
			return Ok(current);
		};
		let doc = prefab(&path)?;
		current = instantiate(&current, &doc, instance_id).ok_or_else(|| format!("prefab '{path}' has no entities"))?;
	}
	Err(format!(
		"prefab '{}' nests deeper than {MAX_PREFAB_DEPTH} levels",
		instance.prefab.as_deref().unwrap_or_default()
	))
}

/// Override targets and removed ids of `instance` that name no entity of `prefab`.
pub fn unknown_targets(instance: &EntityDocument, prefab: &Document) -> Vec<u64> {
	let known: Vec<u64> = prefab.entities.first().map(|root| Document { entities: vec![root.clone()] }).map_or_else(Vec::new, |d| {
		d.flatten().iter().filter_map(|(_, e)| e.id).collect()
	});
	instance
		.overrides
		.iter()
		.map(|o| o.target)
		.chain(instance.removed.iter().copied())
		.filter(|id| !known.contains(id))
		.collect()
}

fn copy_with_ids(entity: &EntityDocument, map: &HashMap<u64, u64>, removed: &[u64]) -> EntityDocument {
	EntityDocument {
		id: entity.id.map(|id| map.get(&id).copied().unwrap_or(id)),
		prefab: entity.prefab.clone(),
		components: entity.components.iter().map(|(n, v)| (n.clone(), remap_entities(v, map))).collect(),
		overrides: entity
			.overrides
			.iter()
			.map(|o| crate::document::Override {
				target: o.target,
				components: o.components.iter().map(|(n, v)| (n.clone(), remap_entities(v, map))).collect(),
			})
			.collect(),
		removed: entity.removed.clone(),
		children: entity
			.children
			.iter()
			.filter(|c| c.id.is_none_or(|id| !removed.contains(&id)))
			.map(|c| copy_with_ids(c, map, removed))
			.collect(),
	}
}

fn find_mut(entity: &mut EntityDocument, id: u64) -> Option<&mut EntityDocument> {
	if entity.id == Some(id) {
		return Some(entity);
	}
	entity.children.iter_mut().find_map(|c| find_mut(c, id))
}


#[cfg(test)]
mod tests {
	use super::*;
	use crate::document::Override;

	fn entity(id: u64, components: &[(&str, Value)], children: Vec<EntityDocument>) -> EntityDocument {
		EntityDocument {
			id: Some(id),
			components: components.iter().map(|(n, v)| (n.to_string(), v.clone())).collect(),
			children,
			..Default::default()
		}
	}

	fn light(intensity: f64) -> Value {
		Value::Struct(vec![("intensity".into(), Value::Float(intensity)), ("range".into(), Value::Float(5.0))])
	}

	#[test]
	fn instances_patch_remove_and_remap() {
		let prefab = Document {
			entities: vec![entity(
				1,
				&[("Name", Value::String("Lamp".into())), ("Target", Value::Entity(2))],
				vec![
					entity(2, &[("PointLight", light(1.0)), ("Rotator", Value::Struct(vec![]))], vec![]),
					entity(3, &[("Name", Value::String("Shade".into()))], vec![entity(4, &[], vec![])]),
				],
			)],
		};
		let instance = EntityDocument {
			id: Some(100),
			prefab: Some("lamp.mprefab.ron".into()),
			components: vec![("Name".into(), Value::String("Desk Lamp".into()))],
			overrides: vec![Override {
				target: 2,
				components: vec![
					("PointLight".into(), Value::Struct(vec![("intensity".into(), Value::Float(4.0))])),
					("Rotator".into(), Value::None),
				],
			}],
			removed: vec![3],
			..Default::default()
		};
		let out = instantiate(&instance, &prefab, 100).unwrap();
		let bulb = instance_entity_id(100, 2);
		assert_eq!(out.id, Some(100));
		assert_eq!(out.prefab, None);
		assert_eq!(out.name(), Some("Desk Lamp"));
		assert_eq!(out.component("Target"), Some(&Value::Entity(bulb)));
		assert_eq!(out.children.len(), 1, "removed entity 3 and its child");
		assert_eq!(out.children[0].id, Some(bulb));
		assert_eq!(out.children[0].component("PointLight"), Some(&light(4.0)));
		assert!(!out.children[0].has("Rotator"));
		assert_eq!(instantiate(&instance, &prefab, 100), Some(out), "ids are the same on every load");

		let stray = EntityDocument {
			overrides: vec![Override {
				target: 9,
				components: vec![],
			}],
			removed: vec![4],
			..instance
		};
		assert_eq!(unknown_targets(&stray, &prefab), vec![9]);
	}
}
