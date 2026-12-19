// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


//! A client's copy of a hosted scene. Its own edits apply at once and go to the host; the host's order wins: edits
//! from others are applied under the client's edits that are still on their way (those are taken back, the others
//! applied, then they are applied again). Locks keep two clients off the same component, so that order rarely matters.


use std::collections::VecDeque;
use std::ops::Deref;
use std::path::Path;

use mochi_editor::{Actor, DocChange, Lock, LockKey, Op, Presence, SceneDoc, SessionId, Tx};

use crate::link::HostLink;
use crate::wire::{ClientMsg, HostMsg, SceneKey, Snapshot};


struct Pending {
	req: u64,
	ops: Vec<Op>,
	/// Undoes `ops`, applied in order.
	inverse: Vec<Op>,
}


/// What a host message did to the copy.
#[derive(Debug, PartialEq)]
pub enum Received {
	/// Not about this scene, or nothing visible changed.
	Nothing,
	Changes(Vec<DocChange>),
	/// Locks or presence changed.
	People,
	Saved,
	/// The copy is out of step: open the scene again.
	Resync(String),
	/// A request failed; the copy is fine.
	Failed(String),
}


pub struct ClientScene {
	key: SceneKey,
	doc: SceneDoc,
	version: u64,
	dirty: bool,
	pending: VecDeque<Pending>,
	locks: Vec<Lock>,
	presence: Vec<Presence>,
	me: SessionId,
}

impl Deref for ClientScene {
	type Target = SceneDoc;

	fn deref(&self) -> &SceneDoc {
		&self.doc
	}
}

impl ClientScene {
	pub fn new(project_dir: &Path, snapshot: Snapshot, me: SessionId) -> Result<Self, String> {
		let doc = SceneDoc::from_text(project_dir, &snapshot.scene.path, &snapshot.text)?;
		Ok(Self {
			key: snapshot.scene,
			doc,
			version: snapshot.version,
			dirty: snapshot.dirty,
			pending: VecDeque::new(),
			locks: snapshot.locks,
			presence: snapshot.presence,
			me,
		})
	}

	pub fn key(&self) -> &SceneKey {
		&self.key
	}

	/// For reading views (they cache prefabs).
	pub fn doc_mut(&mut self) -> &mut SceneDoc {
		&mut self.doc
	}

	pub fn dirty(&self) -> bool {
		self.dirty
	}

	pub fn locks(&self) -> &[Lock] {
		&self.locks
	}

	pub fn presence(&self) -> &[Presence] {
		&self.presence
	}

	/// Who else holds a lock overlapping `key`.
	pub fn locked_by(&self, key: &LockKey) -> Option<&Actor> {
		mochi_editor::conflict(&self.locks, std::slice::from_ref(key), self.me).map(|l| &l.holder)
	}

	/// Runs an edit on the copy and sends it to the host. Refused at once when someone else holds what it touches.
	pub fn edit<R>(
		&mut self,
		link: &HostLink,
		label: &str,
		merge: Option<String>,
		f: impl FnOnce(&mut Tx) -> Result<R, String>,
	) -> Result<(R, Vec<DocChange>), String> {
		let mut tx = Tx::new(&mut self.doc);
		let result = match f(&mut tx) {
			Ok(r) => r,
			Err(e) => {
				tx.rollback();
				return Err(e);
			}
		};
		let out = tx.finish();
		if let Some(lock) = mochi_editor::conflict(&self.locks, &out.keys, self.me) {
			let msg = format!("{} is editing it", lock.holder.label());
			for inv in out.inverses.into_iter().rev() {
				let _ = self.apply(&inv);
			}
			return Err(msg);
		}
		if out.ops.is_empty() {
			return Ok((result, Vec::new()));
		}
		let req = link.next_req();
		let mut inverse = out.inverses;
		inverse.reverse();
		self.pending.push_back(Pending {
			req,
			ops: out.ops.clone(),
			inverse,
		});
		self.dirty = true;
		link.send(ClientMsg::Edit {
			req,
			scene: self.key.clone(),
			label: label.to_string(),
			merge,
			ops: out.ops,
		});
		Ok((result, out.changes))
	}

	fn apply(&mut self, op: &Op) -> Result<(Op, DocChange), String> {
		let mut tx = Tx::new(&mut self.doc);
		tx.push(op.clone())?;
		let out = tx.finish();
		Ok((
			out.inverses.into_iter().next().expect("one op"),
			out.changes.into_iter().next().expect("one op"),
		))
	}

	/// Takes in a host message about this scene.
	pub fn receive(&mut self, msg: &HostMsg) -> Received {
		match msg {
			HostMsg::Changed {
				scene,
				version,
				actor,
				origin,
				ops,
				dirty,
				..
			} if *scene == self.key => {
				if *version <= self.version {
					return Received::Nothing;
				}
				if *version != self.version + 1 {
					return Received::Resync("missed an update".into());
				}
				self.version = *version;
				if actor.session == self.me && self.pending.front().is_some_and(|p| Some(p.req) == *origin) {
					self.pending.pop_front();
					self.dirty = *dirty || !self.pending.is_empty();
					return Received::Nothing;
				}
				match self.rebase(ops) {
					Ok(changes) => {
						self.dirty = *dirty || !self.pending.is_empty();
						Received::Changes(changes)
					}
					Err(e) => Received::Resync(e),
				}
			}
			HostMsg::Locks { scene, locks } if *scene == self.key => {
				self.locks = locks.clone();
				Received::People
			}
			HostMsg::Presence { scene, presence } if *scene == self.key => {
				self.presence = presence.clone();
				Received::People
			}
			HostMsg::Saved { scene, .. } if *scene == self.key => {
				self.dirty = !self.pending.is_empty();
				Received::Saved
			}
			HostMsg::Reply { req, result: Err(e) } if self.pending.iter().any(|p| p.req == *req) => {
				self.pending.clear();
				Received::Resync(e.clone())
			}
			_ => Received::Nothing,
		}
	}

	/// Applies the host's ops under the edits still on their way.
	fn rebase(&mut self, ops: &[Op]) -> Result<Vec<DocChange>, String> {
		let mut changes = Vec::new();
		let pending: Vec<Pending> = self.pending.drain(..).collect();
		for p in pending.iter().rev() {
			for inv in &p.inverse {
				changes.push(self.apply(inv)?.1);
			}
		}
		for op in ops {
			changes.push(self.apply(op)?.1);
		}
		for p in pending {
			let mut inverse = Vec::with_capacity(p.ops.len());
			for op in &p.ops {
				let (inv, change) = self.apply(op)?;
				inverse.push(inv);
				changes.push(change);
			}
			inverse.reverse();
			self.pending.push_back(Pending {
				req: p.req,
				ops: p.ops,
				inverse,
			});
		}
		Ok(changes)
	}
}
