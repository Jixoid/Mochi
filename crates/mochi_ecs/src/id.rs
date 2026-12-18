// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::hash::{BuildHasher, RandomState};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

use hecs::{Entity, World};
use mochi_reflect::{Reflect, ReflectError, TypeInfo, Value};


/// Identity of an entity that survives saving and loading, unlike [`hecs::Entity`]. Scene files, prefab overrides and
/// entity references in components use it.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct EntityId(u64);

impl EntityId {
	/// A new random id. Collisions are possible in theory, not in practice (64 random bits).
	pub fn new() -> Self {
		static COUNTER: AtomicU64 = AtomicU64::new(0);
		let n = COUNTER.fetch_add(1, Ordering::Relaxed);
		Self(RandomState::new().hash_one((n, SystemTime::now())).max(1))
	}

	pub const fn from_raw(raw: u64) -> Self {
		Self(raw)
	}

	pub const fn raw(self) -> u64 {
		self.0
	}

	/// The live entity carrying this id, if any.
	pub fn find(self, world: &World) -> Option<Entity> {
		world.query::<&EntityId>().iter().find(|(_, id)| **id == self).map(|(e, _)| e)
	}
}

impl Default for EntityId {
	fn default() -> Self {
		Self::new()
	}
}

impl Reflect for EntityId {
	fn type_info() -> TypeInfo {
		TypeInfo::Entity
	}

	fn to_value(&self) -> Value {
		Value::Entity(self.0)
	}

	fn from_value(value: &Value) -> Result<Self, ReflectError> {
		match value {
			Value::Entity(raw) => Ok(Self(*raw)),
			other => Err(ReflectError::mismatch("entity", other)),
		}
	}
}
