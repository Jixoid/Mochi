// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::any::TypeId;
use std::collections::HashMap;
use std::fmt;

use hecs::{Entity, World};
use mochi_except::mochi_panic;
use mochi_reflect::{Reflect, ReflectError, TypeInfo, Value};


/// Data that can be stored in scene files, edited in Studio and reached from prefab overrides.
///
/// Derive it with `#[derive(Component)]`, which also derives `Reflect`. Runtime-only state (backend handles, caches,
/// derived data such as [`crate::WorldTransform`]) is not a `Component`: keep it in a separate plain struct, or mark
/// the field `#[reflect(skip)]`.
pub trait Component: Reflect + Default + Send + Sync + 'static {
	/// Stable name used in scene files. Renaming it breaks existing scenes.
	const NAME: &'static str;
	/// The group that Studio offers it in.
	const CATEGORY: &'static str = "Other";
	/// Its doc comment, the description in Studio.
	const ABOUT: &'static str = "";
	/// A scene-wide setting: allowed only on the scene's [`Environment`](crate::Environment) entity, at most once per scene.
	const SCENE_SETTING: bool = false;
}


#[derive(Debug, Clone, PartialEq)]
pub enum ComponentError {
	NoSuchEntity,
	Missing(&'static str),
	Reflect(ReflectError),
}

impl fmt::Display for ComponentError {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		match self {
			Self::NoSuchEntity => write!(f, "entity does not exist"),
			Self::Missing(name) => write!(f, "entity has no {name} component"),
			Self::Reflect(e) => write!(f, "{e}"),
		}
	}
}

impl std::error::Error for ComponentError {}

impl From<ReflectError> for ComponentError {
	fn from(e: ReflectError) -> Self {
		Self::Reflect(e)
	}
}


/// Type-erased access to one registered component type.
pub struct ComponentInfo {
	name: &'static str,
	category: &'static str,
	about: &'static str,
	scene_setting: bool,
	type_id: TypeId,
	type_info: fn() -> TypeInfo,
	has: fn(&World, Entity) -> bool,
	get: fn(&World, Entity) -> Option<Value>,
	apply: fn(&World, Entity, &Value) -> Result<(), ComponentError>,
	insert: fn(&mut World, Entity, &Value) -> Result<(), ComponentError>,
	insert_default: fn(&mut World, Entity) -> Result<(), ComponentError>,
	default_value: fn() -> Value,
	complete: fn(&Value) -> Result<Value, ComponentError>,
	remove: fn(&mut World, Entity) -> bool,
}

impl ComponentInfo {
	fn of<T: Component>() -> Self {
		Self {
			name: T::NAME,
			category: T::CATEGORY,
			about: T::ABOUT,
			scene_setting: T::SCENE_SETTING,
			type_id: TypeId::of::<T>(),
			type_info: T::type_info,
			has: |world, entity| world.satisfies::<&T>(entity).unwrap_or(false),
			get: |world, entity| world.get::<&T>(entity).ok().map(|c| c.to_value()),
			apply: |world, entity, value| {
				let mut c = world.get::<&mut T>(entity).map_err(|e| match e {
					hecs::ComponentError::NoSuchEntity => ComponentError::NoSuchEntity,
					hecs::ComponentError::MissingComponent(_) => ComponentError::Missing(T::NAME),
				})?;
				Ok(c.apply(value)?)
			},
			insert: |world, entity, value| {
				let mut c = T::default();
				c.apply(value)?;
				world.insert_one(entity, c).map_err(|_| ComponentError::NoSuchEntity)
			},
			insert_default: |world, entity| world.insert_one(entity, T::default()).map_err(|_| ComponentError::NoSuchEntity),
			default_value: || T::default().to_value(),
			complete: |value| {
				let mut c = T::default();
				c.apply(value)?;
				Ok(c.to_value())
			},
			remove: |world, entity| world.remove_one::<T>(entity).is_ok(),
		}
	}

	pub fn name(&self) -> &'static str {
		self.name
	}

	pub fn category(&self) -> &'static str {
		self.category
	}

	pub fn about(&self) -> &'static str {
		self.about
	}

	pub fn is_scene_setting(&self) -> bool {
		self.scene_setting
	}

	pub fn type_id(&self) -> TypeId {
		self.type_id
	}

	pub fn type_info(&self) -> TypeInfo {
		(self.type_info)()
	}

	pub fn has(&self, world: &World, entity: Entity) -> bool {
		(self.has)(world, entity)
	}

	pub fn get(&self, world: &World, entity: Entity) -> Option<Value> {
		(self.get)(world, entity)
	}

	/// Applies a (possibly partial) value to the entity's existing component.
	pub fn apply(&self, world: &World, entity: Entity, value: &Value) -> Result<(), ComponentError> {
		(self.apply)(world, entity, value)
	}

	/// Inserts the component built from its default plus `value`, replacing an existing one.
	pub fn insert(&self, world: &mut World, entity: Entity, value: &Value) -> Result<(), ComponentError> {
		(self.insert)(world, entity, value)
	}

	pub fn insert_default(&self, world: &mut World, entity: Entity) -> Result<(), ComponentError> {
		(self.insert_default)(world, entity)
	}

	/// The value of a default-constructed component.
	pub fn default_value(&self) -> Value {
		(self.default_value)()
	}

	/// The full value of a component built from the default with `value` applied (which may list only some fields).
	pub fn complete(&self, value: &Value) -> Result<Value, ComponentError> {
		(self.complete)(value)
	}

	pub fn remove(&self, world: &mut World, entity: Entity) -> bool {
		(self.remove)(world, entity)
	}
}

impl fmt::Debug for ComponentInfo {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		f.debug_struct("ComponentInfo").field("name", &self.name).finish_non_exhaustive()
	}
}


/// Every component type the engine knows by name, in registration order.
#[derive(Debug, Default)]
pub struct ComponentRegistry {
	entries: Vec<ComponentInfo>,
	by_name: HashMap<&'static str, usize>,
	by_type: HashMap<TypeId, usize>,
}

impl ComponentRegistry {
	pub fn new() -> Self {
		Self::default()
	}

	/// Registering the same type twice is a no-op; two types with the same name is a bug and panics.
	pub fn register<T: Component>(&mut self) {
		let type_id = TypeId::of::<T>();
		if self.by_type.contains_key(&type_id) {
			return;
		}
		if self.by_name.contains_key(T::NAME) {
			mochi_panic!("Two component types are registered as `{}`", T::NAME);
		}
		let index = self.entries.len();
		self.entries.push(ComponentInfo::of::<T>());
		self.by_name.insert(T::NAME, index);
		self.by_type.insert(type_id, index);
	}

	pub fn get(&self, name: &str) -> Option<&ComponentInfo> {
		self.by_name.get(name).map(|&i| &self.entries[i])
	}

	pub fn get_type<T: Component>(&self) -> Option<&ComponentInfo> {
		self.by_type.get(&TypeId::of::<T>()).map(|&i| &self.entries[i])
	}

	/// The component whose name is most like `name`, which none has.
	pub fn like(&self, name: &str) -> Option<&ComponentInfo> {
		let name = name.to_lowercase();
		let distance = |info: &&ComponentInfo| {
			let other = info.name.to_lowercase();
			if other.starts_with(&name) || name.starts_with(&other) { 0 } else { edits(&name, &other) }
		};
		self.iter().min_by_key(distance).filter(|info| distance(info) <= name.len() / 3)
	}

	pub fn iter(&self) -> impl Iterator<Item = &ComponentInfo> {
		self.entries.iter()
	}

	/// The registered components present on `entity`, in registration order.
	pub fn of_entity<'a>(&'a self, world: &'a World, entity: Entity) -> impl Iterator<Item = &'a ComponentInfo> {
		self.entries.iter().filter(move |info| info.has(world, entity))
	}
}

/// How many letters have to be added, removed or changed to get from `a` to `b`.
fn edits(a: &str, b: &str) -> usize {
	let b: Vec<char> = b.chars().collect();
	let mut row: Vec<usize> = (0..=b.len()).collect();
	for (i, x) in a.chars().enumerate() {
		let mut diagonal = std::mem::replace(&mut row[0], i + 1);
		for (j, &y) in b.iter().enumerate() {
			let changed = diagonal + usize::from(x != y);
			diagonal = row[j + 1];
			row[j + 1] = changed.min(diagonal + 1).min(row[j] + 1);
		}
	}
	row[b.len()]
}
