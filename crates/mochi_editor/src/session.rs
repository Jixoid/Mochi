// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


//! The authoritative copy of a scene that several people and agents edit: edits arrive as ops, are checked against the
//! locks, applied in one order, recorded per user and handed back for broadcasting.


use std::collections::{BTreeMap, HashMap};
use std::time::Instant;

use serde::{Deserialize, Serialize};

use crate::doc::SceneDoc;
use crate::history::{History, Step, final_ops};
use crate::locks::{Lock, LockKey, LockTable};
use crate::ops::{Op, apply_all};
use crate::tx::Tx;
use crate::{Actor, SessionId};


/// An applied edit, for broadcasting.
#[derive(Clone, Debug)]
pub struct Committed {
	pub version: u64,
	pub actor: Actor,
	pub label: String,
	pub ops: Vec<Op>,
}


/// What a session is looking at.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Presence {
	pub actor: Actor,
	/// The selected entity's reference.
	pub entity: Option<String>,
}


pub struct SceneSession {
	doc: SceneDoc,
	version: u64,
	dirty: bool,
	history: History,
	locks: LockTable,
	locks_changed: bool,
	presence: BTreeMap<SessionId, Presence>,
	/// Steps held open (a gizmo drag), per session.
	open: HashMap<SessionId, Step>,
}

impl SceneSession {
	pub fn new(doc: SceneDoc) -> Self {
		Self {
			doc,
			version: 0,
			dirty: false,
			history: History::default(),
			locks: LockTable::default(),
			locks_changed: false,
			presence: BTreeMap::new(),
			open: HashMap::new(),
		}
	}

	pub fn doc(&self) -> &SceneDoc {
		&self.doc
	}

	/// For reading views (they cache prefabs); edits go through [`Self::submit`] and [`Self::edit`].
	pub fn doc_mut(&mut self) -> &mut SceneDoc {
		&mut self.doc
	}

	pub fn version(&self) -> u64 {
		self.version
	}

	pub fn dirty(&self) -> bool {
		self.dirty
	}

	pub fn locks(&self) -> Vec<Lock> {
		self.locks.list()
	}

	/// Whether the locks changed since the last call: then they should be sent to the clients.
	pub fn take_locks_changed(&mut self) -> bool {
		std::mem::take(&mut self.locks_changed)
	}

	pub fn presence(&self) -> Vec<Presence> {
		self.presence.values().cloned().collect()
	}

	pub fn set_presence(&mut self, actor: &Actor, entity: Option<String>) {
		self.presence.insert(
			actor.session,
			Presence {
				actor: actor.clone(),
				entity,
			},
		);
	}

	/// Applies a client's ops, all or none: an op whose entity is gone, or a component someone else holds, refuses the
	/// whole edit.
	pub fn submit(&mut self, actor: &Actor, label: &str, merge: Option<String>, ops: &[Op], now: Instant) -> Result<Committed, String> {
		let mut applied = Vec::with_capacity(ops.len());
		let mut keys = Vec::new();
		for op in ops {
			let op_keys = op.lock_keys(&self.doc);
			let result = match self.locks.conflict(&op_keys, actor.session, now) {
				Some(holder) => Err(format!("{} is editing it", holder.label())),
				None => self.doc.apply(op).map(|(inv, _)| inv),
			};
			match result {
				Ok(inv) => {
					applied.push(inv);
					keys.extend(op_keys);
				}
				Err(e) => {
					crate::ops::rollback(self.doc.document_mut(), applied);
					return Err(e);
				}
			}
		}
		applied.reverse();
		let mut step = Step::new(label.to_string(), merge, now);
		step.extend(ops.to_vec(), applied);
		Ok(self.commit(actor, step, &keys, now))
	}

	/// Runs an edit here (an MCP tool) under the same rules as [`Self::submit`]. `None` when it changed nothing.
	pub fn edit<R>(
		&mut self,
		actor: &Actor,
		label: &str,
		merge: Option<String>,
		now: Instant,
		f: impl FnOnce(&mut Tx) -> Result<R, String>,
	) -> Result<(R, Option<Committed>), String> {
		let mut tx = Tx::new(&mut self.doc);
		let result = match f(&mut tx) {
			Ok(r) => r,
			Err(e) => {
				tx.rollback();
				return Err(e);
			}
		};
		// The tx collected each op's keys from the scene before the op ran.
		let out = tx.finish();
		if let Some(holder) = self.locks.conflict(&out.keys, actor.session, now) {
			let message = format!("{} is editing it", holder.label());
			crate::ops::rollback(self.doc.document_mut(), out.inverses);
			return Err(message);
		}
		if out.ops.is_empty() {
			return Ok((result, None));
		}
		let mut inverses = out.inverses;
		inverses.reverse();
		let mut step = Step::new(label.to_string(), merge, now);
		step.extend(out.ops, inverses);
		let committed = self.commit(actor, step, &out.keys, now);
		Ok((result, Some(committed)))
	}

	/// Records `step`, already applied, in the actor's open step or history.
	fn commit(&mut self, actor: &Actor, step: Step, keys: &[LockKey], now: Instant) -> Committed {
		let pinned = self.open.contains_key(&actor.session);
		self.locks_changed |= self.locks.take(keys, actor, now, pinned);
		let committed_label = step.label.clone();
		let ops = step.forward.clone();
		match self.open.get_mut(&actor.session) {
			Some(open) => open.extend(step.forward, step.inverse),
			None => self.history.record(&actor.user, step),
		}
		self.version += 1;
		self.dirty = true;
		Committed {
			version: self.version,
			actor: actor.clone(),
			label: committed_label,
			ops,
		}
	}

	/// Undoes (or redoes) the actor's last step. A step someone else changed since is dropped with an error, so the next
	/// undo goes on to the step before it.
	pub fn undo(&mut self, actor: &Actor, redo: bool, now: Instant) -> Result<Committed, String> {
		let verb = if redo { "redo" } else { "undo" };
		let step = self.history.pop(&actor.user, redo).ok_or_else(|| format!("Nothing to {verb}"))?;
		let (done, todo) = if redo {
			(&step.inverse, &step.forward)
		} else {
			(&step.forward, &step.inverse)
		};
		if !final_ops(done).iter().all(|op| op.holds(&self.doc)) {
			return Err(format!("Cannot {verb} \"{}\": someone changed it since", step.label));
		}
		let mut keys = Vec::new();
		for op in todo {
			keys.extend(op.lock_keys(&self.doc));
		}
		if let Some(holder) = self.locks.conflict(&keys, actor.session, now) {
			let message = format!("Cannot {verb} \"{}\": {} is editing it", step.label, holder.label());
			self.history.push(&actor.user, step, redo);
			return Err(message);
		}
		let ops = todo.clone();
		apply_all(self.doc.document_mut(), &ops).map_err(|e| format!("Cannot {verb} \"{}\": {e}", step.label))?;
		let label = format!("{} {}", if redo { "Redo" } else { "Undo" }, step.label);
		self.history.push(&actor.user, step, !redo);
		self.locks_changed |= self.locks.take(&keys, actor, now, false);
		self.version += 1;
		self.dirty = true;
		Ok(Committed {
			version: self.version,
			actor: actor.clone(),
			label,
			ops,
		})
	}

	/// Collects the session's next edits into one step that holds its locks until [`Self::end_step`].
	pub fn begin_step(&mut self, actor: &Actor, label: &str, now: Instant) {
		self
			.open
			.entry(actor.session)
			.or_insert_with(|| Step::new(label.to_string(), None, now));
	}

	pub fn end_step(&mut self, actor: &Actor, now: Instant) {
		if let Some(step) = self.open.remove(&actor.session)
			&& !step.forward.is_empty()
		{
			self.history.record(&actor.user, step);
		}
		self.locks.unpin(actor.session, now);
	}

	/// Takes back the open step's edits.
	pub fn cancel_step(&mut self, actor: &Actor, now: Instant) -> Option<Committed> {
		let step = self.open.remove(&actor.session)?;
		self.locks.unpin(actor.session, now);
		if step.forward.is_empty() {
			return None;
		}
		apply_all(self.doc.document_mut(), &step.inverse).ok()?;
		self.version += 1;
		Some(Committed {
			version: self.version,
			actor: actor.clone(),
			label: format!("Cancel {}", step.label),
			ops: step.inverse,
		})
	}

	/// The session is gone: its open step is kept, its locks and presence dropped. Returns whether others should hear.
	pub fn leave(&mut self, session: SessionId, now: Instant) -> bool {
		if let Some(step) = self.open.remove(&session)
			&& let Some(user) = self.presence.get(&session).map(|p| p.actor.user.clone())
			&& !step.forward.is_empty()
		{
			self.history.record(&user, step);
		}
		let locks = self.locks.release_session(session);
		self.locks.unpin(session, now);
		self.locks_changed |= locks;
		self.presence.remove(&session).is_some() || locks
	}

	pub fn expire_locks(&mut self, now: Instant) -> bool {
		let changed = self.locks.expire(now);
		self.locks_changed |= changed;
		changed
	}

	pub fn save(&mut self) -> Result<(), String> {
		let file = self.doc.project_dir().join(self.doc.path());
		std::fs::write(&file, self.doc.to_text()).map_err(|e| format!("{}: {e}", self.doc.path()))?;
		self.dirty = false;
		Ok(())
	}
}


#[cfg(test)]
mod tests {
	use super::*;
	use crate::scene_doc::new_entity;
	use crate::{ActorKind, NodeSource, UserId};
	use mochi_files::document::Document;
	use mochi_math::Vec3;
	use mochi_reflect::Reflect;
	use mochi_rendering::PointLight;

	fn session() -> SceneSession {
		let entities = vec![new_entity("Lamp", Vec3::ZERO, Vec::new())];
		SceneSession::new(SceneDoc::new(std::env::temp_dir(), "t.mscene.ron", Document { entities }))
	}

	fn actor(n: u64) -> Actor {
		Actor::new(UserId::new(format!("user{n}")), ActorKind::Human, SessionId(n), format!("User {n}"))
	}

	fn light(s: &mut SceneSession, who: &Actor, intensity: f32, now: Instant) -> Result<Option<Committed>, String> {
		let value = PointLight {
			intensity,
			..Default::default()
		}
		.to_value();
		s.edit(who, "Light", None, now, |tx| {
			tx.set_node_component(&NodeSource::Own(vec![0]), "PointLight", value)
		})
		.map(|(_, c)| c)
	}

	fn intensity(s: &mut SceneSession) -> Option<f64> {
		let value = s.doc_mut().node_component(&NodeSource::Own(vec![0]), "PointLight")?;
		match value.field("intensity") {
			Some(mochi_reflect::Value::Float(f)) => Some(*f),
			_ => None,
		}
	}

	#[test]
	fn a_component_in_use_is_refused_to_others_until_the_lease_ends() {
		let mut s = session();
		let now = Instant::now();
		light(&mut s, &actor(1), 2.0, now).unwrap();
		assert!(light(&mut s, &actor(2), 3.0, now).unwrap_err().contains("User 1"));
		assert_eq!(intensity(&mut s), Some(2.0));
		light(&mut s, &actor(2), 3.0, now + crate::locks::LEASE * 2).unwrap();
		assert_eq!(intensity(&mut s), Some(3.0));
	}

	#[test]
	fn each_user_undoes_their_own_steps() {
		let mut s = session();
		let now = Instant::now();
		let a = actor(1);
		let b = actor(2);
		let later = now + crate::locks::LEASE * 2;
		s.edit(&a, "Add", None, now, |tx| {
			tx.insert_entity(None, new_entity("A", Vec3::ZERO, Vec::new()))
		})
		.unwrap();
		s.edit(&b, "Add", None, now, |tx| {
			tx.insert_entity(None, new_entity("B", Vec3::ZERO, Vec::new()))
		})
		.unwrap();
		s.undo(&a, false, later).unwrap();
		let names: Vec<_> = s.doc().entities.iter().filter_map(|e| e.name()).collect();
		assert_eq!(names, ["Lamp", "B"]);
		assert!(s.undo(&a, false, later).is_err());
		s.undo(&a, true, later).unwrap();
		assert_eq!(s.doc().entities.len(), 3);
	}

	#[test]
	fn undo_refuses_to_overwrite_someone_elses_later_change() {
		let mut s = session();
		let now = Instant::now();
		light(&mut s, &actor(1), 2.0, now).unwrap();
		let later = now + crate::locks::LEASE * 2;
		light(&mut s, &actor(2), 5.0, later).unwrap();
		assert!(s.undo(&actor(1), false, later + crate::locks::LEASE * 2).is_err());
		assert_eq!(intensity(&mut s), Some(5.0));
	}

	#[test]
	fn merged_edits_undo_at_once_and_open_steps_hold_locks() {
		let mut s = session();
		let now = Instant::now();
		let a = actor(1);
		for i in 0..3 {
			s.edit(&a, "Drag", Some("k".into()), now, |tx| {
				let value = PointLight {
					intensity: i as f32,
					..Default::default()
				}
				.to_value();
				tx.set_node_component(&NodeSource::Own(vec![0]), "PointLight", value)
			})
			.unwrap();
		}
		s.undo(&a, false, now).unwrap();
		assert_eq!(intensity(&mut s), None);

		s.begin_step(&a, "Gizmo", now);
		light(&mut s, &a, 9.0, now).unwrap();
		assert!(light(&mut s, &actor(2), 1.0, now + crate::locks::LEASE * 2).is_err());
		s.end_step(&a, now);
		s.undo(&a, false, now).unwrap();
		assert_eq!(intensity(&mut s), None);
	}
}
