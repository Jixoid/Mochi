// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::any::{Any, TypeId};
use std::collections::HashMap;

use hecs::{DynamicBundle, Entity, NoSuchEntity, World};

use crate::hierarchy;


/// Scene-wide singletons owned by the feature crates (the navmesh, running tweens, ...), one value per type.
#[derive(Default)]
pub struct Resources {
	map: HashMap<TypeId, Box<dyn Any + Send + Sync>>,
}

impl Resources {
	pub fn insert<T: Any + Send + Sync>(&mut self, value: T) -> Option<T> {
		self
			.map
			.insert(TypeId::of::<T>(), Box::new(value))
			.and_then(|old| old.downcast().ok().map(|b| *b))
	}

	pub fn remove<T: Any + Send + Sync>(&mut self) -> Option<T> {
		self.map.remove(&TypeId::of::<T>()).and_then(|old| old.downcast().ok().map(|b| *b))
	}

	pub fn get<T: Any + Send + Sync>(&self) -> Option<&T> {
		self.map.get(&TypeId::of::<T>()).and_then(|b| b.downcast_ref())
	}

	pub fn get_mut<T: Any + Send + Sync>(&mut self) -> Option<&mut T> {
		self.map.get_mut(&TypeId::of::<T>()).and_then(|b| b.downcast_mut())
	}

	pub fn get_or_default<T: Any + Send + Sync + Default>(&mut self) -> &mut T {
		self
			.map
			.entry(TypeId::of::<T>())
			.or_insert_with(|| Box::new(T::default()))
			.downcast_mut()
			.expect("resource stored under its own TypeId")
	}

	/// Two different resources at once.
	pub fn get2_mut<A: Any + Send + Sync, B: Any + Send + Sync>(&mut self) -> (Option<&mut A>, Option<&mut B>) {
		let [a, b] = self.map.get_disjoint_mut([&TypeId::of::<A>(), &TypeId::of::<B>()]);
		(a.and_then(|a| a.downcast_mut()), b.and_then(|b| b.downcast_mut()))
	}
}


/// An entity world plus its scene-wide resources.
#[derive(Default)]
pub struct Scene {
	world: World,
	resources: Resources,
}

impl Scene {
	pub fn new() -> Self {
		Self::default()
	}

	pub fn world(&self) -> &World {
		&self.world
	}

	pub fn world_mut(&mut self) -> &mut World {
		&mut self.world
	}

	pub fn resources(&self) -> &Resources {
		&self.resources
	}

	pub fn resources_mut(&mut self) -> &mut Resources {
		&mut self.resources
	}

	/// The world and the resources borrowed separately, for systems that need both.
	pub fn split_mut(&mut self) -> (&mut World, &mut Resources) {
		(&mut self.world, &mut self.resources)
	}

	pub fn resource<T: Any + Send + Sync>(&self) -> Option<&T> {
		self.resources.get()
	}

	pub fn resource_mut<T: Any + Send + Sync>(&mut self) -> Option<&mut T> {
		self.resources.get_mut()
	}

	pub fn spawn(&mut self, components: impl DynamicBundle) -> Entity {
		self.world.spawn(components)
	}

	/// Despawns `entity` and its whole subtree.
	pub fn despawn(&mut self, entity: Entity) -> Result<(), NoSuchEntity> {
		if !self.world.contains(entity) {
			return Err(NoSuchEntity);
		}
		hierarchy::despawn_recursive(&mut self.world, entity);
		Ok(())
	}

	pub fn set_parent(&mut self, child: Entity, parent: Entity) -> bool {
		hierarchy::set_parent(&mut self.world, child, parent)
	}

	pub fn remove_parent(&mut self, child: Entity) {
		hierarchy::remove_parent(&mut self.world, child);
	}

	pub fn propagate_transforms(&mut self) {
		hierarchy::propagate_transforms(&mut self.world);
	}
}
