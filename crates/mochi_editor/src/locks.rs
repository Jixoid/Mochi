// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


//! Component locks. Editing a component takes it for a short lease, renewed by every edit; an open step (a gizmo drag)
//! holds its locks until it ends. Removing or replacing an entity takes the whole entity and its children.


use std::collections::HashMap;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::{Actor, SessionId};


/// How long an edit keeps its components after the last change.
pub const LEASE: Duration = Duration::from_secs(3);


#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct LockKey {
	/// A document entity: the entity itself, or the prefab instance when `target` is set.
	pub entity: u64,
	/// A prefab entity of the instance, by its id in the prefab.
	pub target: Option<u64>,
	/// `None`: every component (and, without `target`, the entity's place in the scene).
	pub component: Option<String>,
}

impl LockKey {
	pub fn entity(id: u64) -> Self {
		Self {
			entity: id,
			target: None,
			component: None,
		}
	}

	pub fn component(entity: u64, target: Option<u64>, component: &str) -> Self {
		Self {
			entity,
			target,
			component: Some(component.to_string()),
		}
	}

	fn is_whole(&self) -> bool {
		self.target.is_none() && self.component.is_none()
	}

	pub fn overlaps(&self, other: &LockKey) -> bool {
		self.entity == other.entity
			&& (self.is_whole()
				|| other.is_whole()
				|| (self.target == other.target && (self.component.is_none() || other.component.is_none() || self.component == other.component)))
	}
}


/// A held lock, as clients see it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Lock {
	pub key: LockKey,
	pub holder: Actor,
}

/// The first lock in `locks` held by another session that overlaps one of `keys`.
pub fn conflict<'a>(locks: &'a [Lock], keys: &[LockKey], me: SessionId) -> Option<&'a Lock> {
	locks
		.iter()
		.find(|l| l.holder.session != me && keys.iter().any(|k| k.overlaps(&l.key)))
}


struct Lease {
	holder: Actor,
	until: Instant,
	pinned: bool,
}

#[derive(Default)]
pub(crate) struct LockTable {
	leases: HashMap<LockKey, Lease>,
}

impl LockTable {
	pub(crate) fn conflict(&self, keys: &[LockKey], me: SessionId, now: Instant) -> Option<&Actor> {
		self
			.leases
			.iter()
			.filter(|(_, l)| l.holder.session != me && (l.pinned || l.until > now))
			.find(|(k, _)| keys.iter().any(|key| key.overlaps(k)))
			.map(|(_, l)| &l.holder)
	}

	/// Takes or renews the keys for `actor`. Returns whether the set of locks changed.
	pub(crate) fn take(&mut self, keys: &[LockKey], actor: &Actor, now: Instant, pinned: bool) -> bool {
		let mut changed = false;
		for key in keys {
			match self.leases.get_mut(key) {
				Some(l) if l.holder.session == actor.session => {
					l.until = now + LEASE;
					l.pinned |= pinned;
				}
				_ => {
					self.leases.insert(
						key.clone(),
						Lease {
							holder: actor.clone(),
							until: now + LEASE,
							pinned,
						},
					);
					changed = true;
				}
			}
		}
		changed
	}

	/// Lets pinned locks of the session run out with their lease.
	pub(crate) fn unpin(&mut self, session: SessionId, now: Instant) {
		for l in self.leases.values_mut().filter(|l| l.holder.session == session && l.pinned) {
			l.pinned = false;
			l.until = now + LEASE;
		}
	}

	pub(crate) fn release_session(&mut self, session: SessionId) -> bool {
		let before = self.leases.len();
		self.leases.retain(|_, l| l.holder.session != session);
		before != self.leases.len()
	}

	pub(crate) fn expire(&mut self, now: Instant) -> bool {
		let before = self.leases.len();
		self.leases.retain(|_, l| l.pinned || l.until > now);
		before != self.leases.len()
	}

	pub(crate) fn list(&self) -> Vec<Lock> {
		self
			.leases
			.iter()
			.map(|(k, l)| Lock {
				key: k.clone(),
				holder: l.holder.clone(),
			})
			.collect()
	}
}


#[cfg(test)]
mod tests {
	use super::*;
	use crate::{ActorKind, UserId};

	fn actor(session: u64) -> Actor {
		Actor::new(UserId::new(format!("u{session}")), ActorKind::Human, SessionId(session), "x")
	}

	#[test]
	fn components_lock_separately_and_entities_lock_whole() {
		let light = LockKey::component(1, None, "PointLight");
		let transform = LockKey::component(1, None, "Transform");
		assert!(!light.overlaps(&transform));
		assert!(light.overlaps(&LockKey::entity(1)));
		assert!(!light.overlaps(&LockKey::entity(2)));
		let inner = LockKey::component(1, Some(7), "PointLight");
		assert!(!inner.overlaps(&light));
		assert!(inner.overlaps(&LockKey::entity(1)));
	}

	#[test]
	fn leases_run_out_unless_pinned() {
		let mut table = LockTable::default();
		let now = Instant::now();
		let key = [LockKey::component(1, None, "Transform")];
		table.take(&key, &actor(1), now, false);
		assert!(table.conflict(&key, SessionId(2), now).is_some());
		assert!(table.conflict(&key, SessionId(1), now).is_none());
		assert!(table.conflict(&key, SessionId(2), now + LEASE * 2).is_none());

		table.take(&key, &actor(1), now, true);
		assert!(table.conflict(&key, SessionId(2), now + LEASE * 2).is_some());
		table.unpin(SessionId(1), now);
		assert!(table.expire(now + LEASE * 2));
		assert!(table.list().is_empty());
	}
}
