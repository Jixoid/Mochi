// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


//! The smallest scene changes. Every edit is a list of them; each one applied gives back its inverse, which is what undo
//! and rolling back a refused edit apply. Entities are named by id, so an op means the same on every copy of the scene
//! whatever else moved.


use mochi_files::document::{Document, EntityDocument};
use mochi_reflect::{Value, text};
use serde::{Deserialize, Serialize};

use crate::locks::LockKey;


/// Where a component entry is stored.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Slot {
	/// The entity's own components.
	Own(u64),
	/// The instance's changes to the entity `target` (its id in the prefab).
	Override { instance: u64, target: u64 },
}


#[derive(Clone, Debug, PartialEq)]
pub enum Op {
	/// Adds the entity (with its children) under `parent`, or at the top of the scene; `index` `None` appends.
	Insert {
		parent: Option<u64>,
		index: Option<usize>,
		entity: EntityDocument,
	},
	/// Removes the entity with its children.
	Remove { id: u64 },
	/// Sets (`Some`) or drops (`None`) a stored component entry; `at` places a new entry (undo puts it back in place).
	SetEntry {
		slot: Slot,
		component: String,
		value: Option<Value>,
		at: Option<usize>,
	},
	/// Replaces the entity (with its children); the id stays.
	Replace { id: u64, entity: EntityDocument },
}


/// The path of indices to the entity with `id`.
pub fn locate(doc: &Document, id: u64) -> Option<Vec<usize>> {
	fn walk(list: &[EntityDocument], id: u64, path: &mut Vec<usize>) -> bool {
		for (i, e) in list.iter().enumerate() {
			path.push(i);
			if e.id == Some(id) || walk(&e.children, id, path) {
				return true;
			}
			path.pop();
		}
		false
	}
	let mut path = Vec::new();
	walk(&doc.entities, id, &mut path).then_some(path)
}

pub(crate) fn entity_by_id(doc: &Document, id: u64) -> Option<&EntityDocument> {
	crate::view::entity_at(doc, &locate(doc, id)?)
}

fn entity_by_id_mut(doc: &mut Document, id: u64) -> Result<&mut EntityDocument, String> {
	let path = locate(doc, id).ok_or_else(|| format!("entity {id} is gone"))?;
	crate::view::entity_at_mut(doc, &path).ok_or_else(|| format!("entity {id} is gone"))
}

/// Ids of the entity and its children.
pub(crate) fn subtree_ids(entity: &EntityDocument) -> Vec<u64> {
	let mut out: Vec<u64> = entity.id.into_iter().collect();
	for c in &entity.children {
		out.extend(subtree_ids(c));
	}
	out
}


impl Op {
	/// Applies the op; returns its inverse. On error the document is unchanged.
	pub(crate) fn apply(&self, doc: &mut Document) -> Result<Op, String> {
		match self {
			Op::Insert { parent, index, entity } => {
				let id = entity.id.ok_or("an inserted entity needs an id")?;
				if locate(doc, id).is_some() {
					return Err(format!("entity {id} already exists"));
				}
				let list = match parent {
					None => &mut doc.entities,
					Some(p) => &mut entity_by_id_mut(doc, *p)?.children,
				};
				let i = index.unwrap_or(list.len()).min(list.len());
				list.insert(i, entity.clone());
				Ok(Op::Remove { id })
			}
			Op::Remove { id } => {
				let path = locate(doc, *id).ok_or_else(|| format!("entity {id} is gone"))?;
				let (&last, parent_path) = path.split_last().expect("a found path is not empty");
				let parent = match parent_path {
					[] => None,
					p => Some(
						crate::view::entity_at(doc, p)
							.and_then(|e| e.id)
							.ok_or("the parent entity has no id")?,
					),
				};
				let list = match parent_path {
					[] => &mut doc.entities,
					p => &mut crate::view::entity_at_mut(doc, p).expect("found above").children,
				};
				let entity = list.remove(last);
				Ok(Op::Insert {
					parent,
					index: Some(last),
					entity,
				})
			}
			Op::SetEntry {
				slot,
				component,
				value,
				at,
			} => {
				let entity = match slot {
					Slot::Own(id) | Slot::Override { instance: id, .. } => entity_by_id_mut(doc, *id)?,
				};
				let comps = match slot {
					Slot::Own(_) => &mut entity.components,
					Slot::Override { target, .. } => &mut entity.override_mut(*target).components,
				};
				let pos = comps.iter().position(|(n, _)| n == component);
				let prev = pos.map(|i| comps[i].1.clone());
				match (value, pos) {
					(Some(v), Some(i)) => comps[i].1 = v.clone(),
					(Some(v), None) => {
						let i = at.unwrap_or(comps.len()).min(comps.len());
						comps.insert(i, (component.clone(), v.clone()));
					}
					(None, Some(i)) => {
						comps.remove(i);
					}
					(None, None) => {}
				}
				if matches!(slot, Slot::Override { .. }) {
					entity.overrides.retain(|o| !o.components.is_empty());
				}
				Ok(Op::SetEntry {
					slot: slot.clone(),
					component: component.clone(),
					value: prev,
					at: pos,
				})
			}
			Op::Replace { id, entity } => {
				if entity.id != Some(*id) {
					return Err("a replacement keeps the entity's id".into());
				}
				let slot = entity_by_id_mut(doc, *id)?;
				let old = std::mem::replace(slot, entity.clone());
				Ok(Op::Replace { id: *id, entity: old })
			}
		}
	}

	/// Whether `doc` is in the state this op leaves behind: undo checks it so it never overwrites a later edit.
	pub(crate) fn holds(&self, doc: &Document) -> bool {
		match self {
			Op::Insert { entity, .. } => entity.id.is_some_and(|id| locate(doc, id).is_some()),
			Op::Remove { id } => locate(doc, *id).is_none(),
			Op::SetEntry {
				slot, component, value, ..
			} => {
				let stored = match slot {
					Slot::Own(id) => entity_by_id(doc, *id).map(|e| e.component(component).cloned()),
					Slot::Override { instance, target } => entity_by_id(doc, *instance).map(|e| {
						e.overrides
							.iter()
							.find(|o| o.target == *target)
							.and_then(|o| o.components.iter().find(|(n, _)| n == component))
							.map(|(_, v)| v.clone())
					}),
				};
				stored.is_some_and(|s| s == *value)
			}
			Op::Replace { id, entity } => entity_by_id(doc, *id) == Some(entity),
		}
	}

	/// The locks the op needs, from the document before it is applied.
	pub(crate) fn lock_keys(&self, doc: &Document) -> Vec<LockKey> {
		let whole = |ids: Vec<u64>| ids.into_iter().map(LockKey::entity).collect::<Vec<_>>();
		match self {
			Op::Insert { entity, .. } => whole(subtree_ids(entity)),
			Op::Remove { id } => whole(entity_by_id(doc, *id).map(subtree_ids).unwrap_or_else(|| vec![*id])),
			Op::SetEntry { slot, component, .. } => vec![match slot {
				Slot::Own(id) => LockKey::component(*id, None, component),
				Slot::Override { instance, target } => LockKey::component(*instance, Some(*target), component),
			}],
			Op::Replace { id, entity } => {
				let mut ids = entity_by_id(doc, *id).map(subtree_ids).unwrap_or_else(|| vec![*id]);
				ids.extend(subtree_ids(entity));
				ids.sort_unstable();
				ids.dedup();
				whole(ids)
			}
		}
	}
}


/// Runs ops in order; on the first error, rolls back what was applied. Returns the inverses in the order that undoes
/// the list.
pub(crate) fn apply_all(doc: &mut Document, ops: &[Op]) -> Result<Vec<Op>, String> {
	let mut inverse = Vec::with_capacity(ops.len());
	for op in ops {
		match op.apply(doc) {
			Ok(inv) => inverse.push(inv),
			Err(e) => {
				rollback(doc, inverse);
				return Err(e);
			}
		}
	}
	inverse.reverse();
	Ok(inverse)
}

/// Applies inverses collected in apply order, last first.
pub(crate) fn rollback(doc: &mut Document, applied: Vec<Op>) {
	for inv in applied.into_iter().rev() {
		let _ = inv.apply(doc);
	}
}


// Values travel as text in Mochi's RON subset, entities as one-entity documents.

#[derive(Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum WireOp {
	Insert {
		parent: Option<u64>,
		index: Option<usize>,
		entity: String,
	},
	Remove {
		id: u64,
	},
	SetEntry {
		slot: Slot,
		component: String,
		value: Option<String>,
		at: Option<usize>,
	},
	Replace {
		id: u64,
		entity: String,
	},
}

fn entity_text(entity: &EntityDocument) -> String {
	Document {
		entities: vec![entity.clone()],
	}
	.to_text()
}

fn parse_entity(src: &str) -> Result<EntityDocument, String> {
	let mut doc = Document::from_text(src).map_err(|e| e.to_string())?;
	match doc.entities.len() {
		1 => Ok(doc.entities.remove(0)),
		_ => Err("expected one entity".into()),
	}
}

impl Serialize for Op {
	fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
		let wire = match self {
			Op::Insert { parent, index, entity } => WireOp::Insert {
				parent: *parent,
				index: *index,
				entity: entity_text(entity),
			},
			Op::Remove { id } => WireOp::Remove { id: *id },
			Op::SetEntry {
				slot,
				component,
				value,
				at,
			} => WireOp::SetEntry {
				slot: slot.clone(),
				component: component.clone(),
				value: value.as_ref().map(text::to_text),
				at: *at,
			},
			Op::Replace { id, entity } => WireOp::Replace {
				id: *id,
				entity: entity_text(entity),
			},
		};
		wire.serialize(s)
	}
}

impl<'de> Deserialize<'de> for Op {
	fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
		use serde::de::Error;
		Ok(match WireOp::deserialize(d)? {
			WireOp::Insert { parent, index, entity } => Op::Insert {
				parent,
				index,
				entity: parse_entity(&entity).map_err(D::Error::custom)?,
			},
			WireOp::Remove { id } => Op::Remove { id },
			WireOp::SetEntry {
				slot,
				component,
				value,
				at,
			} => Op::SetEntry {
				slot,
				component,
				value: value.map(|v| text::from_text(&v)).transpose().map_err(D::Error::custom)?,
				at,
			},
			WireOp::Replace { id, entity } => Op::Replace {
				id,
				entity: parse_entity(&entity).map_err(D::Error::custom)?,
			},
		})
	}
}
