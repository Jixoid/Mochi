// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::collections::HashSet;

use hecs::{Entity, World};
use mochi_math::{Mat4x4, Transform};

use crate::{LocalTransform, WorldTransform};


/// The entity's parent. Maintained by [`set_parent`] and [`remove_parent`] together with [`Children`].
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct Parent(Entity);

impl Parent {
	pub fn get(&self) -> Entity {
		self.0
	}
}

/// The entity's children in order. Maintained by [`set_parent`] and [`remove_parent`] together with [`Parent`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Children(Vec<Entity>);

impl Children {
	pub fn as_slice(&self) -> &[Entity] {
		&self.0
	}
}


/// Reparents `child` under `parent`. Returns `false` (and changes nothing) if either entity is missing, they are the
/// same entity, or `child` is an ancestor of `parent`.
pub fn set_parent(world: &mut World, child: Entity, parent: Entity) -> bool {
	if child == parent || !world.contains(child) || !world.contains(parent) {
		return false;
	}
	let mut cursor = Some(parent);
	while let Some(e) = cursor {
		if e == child {
			return false;
		}
		cursor = world.get::<&Parent>(e).ok().map(|p| p.0);
	}

	remove_parent(world, child);
	let _ = world.insert_one(child, Parent(parent));
	if let Ok(mut children) = world.get::<&mut Children>(parent) {
		children.0.push(child);
	} else {
		let _ = world.insert_one(parent, Children(vec![child]));
	}
	true
}

/// Detaches `child` from its parent, making it a root entity.
pub fn remove_parent(world: &mut World, child: Entity) {
	let Ok(parent) = world.remove_one::<Parent>(child) else {
		return;
	};
	if let Ok(mut children) = world.get::<&mut Children>(parent.0) {
		children.0.retain(|&c| c != child);
	}
}

/// Despawns `entity` and its whole subtree.
pub fn despawn_recursive(world: &mut World, entity: Entity) {
	remove_parent(world, entity);
	let mut stack = vec![entity];
	while let Some(e) = stack.pop() {
		if let Ok(children) = world.get::<&Children>(e) {
			stack.extend_from_slice(&children.0);
		}
		let _ = world.despawn(e);
	}
}

/// Recomputes [`WorldTransform`] for every entity under a root that has a [`LocalTransform`]. Children without a
/// local transform inherit their parent's placement.
/// The entity's world pose composed from the local transforms up the hierarchy. Unlike [`WorldTransform`] it is
/// current between propagations and keeps translation, rotation and scale apart.
pub fn world_pose(world: &World, entity: Entity) -> Transform<f32> {
	let local = |e| world.get::<&LocalTransform>(e).map(|t| t.0).unwrap_or(Transform::IDENTITY);
	let mut pose = local(entity);
	let mut cursor = world.get::<&Parent>(entity).ok().map(|p| p.get());
	while let Some(parent) = cursor {
		pose = local(parent) * pose;
		cursor = world.get::<&Parent>(parent).ok().map(|p| p.get());
	}
	pose
}

pub fn propagate_transforms(world: &mut World) {
	let mut stack: Vec<(Entity, Mat4x4<f32>)> = world
		.query::<(&LocalTransform, Option<&Parent>)>()
		.iter()
		.filter(|(_, (_, parent))| parent.is_none_or(|p| !world.contains(p.0)))
		.map(|(e, (tf, _))| (e, tf.matrix()))
		.collect();

	let mut updates: Vec<(Entity, Mat4x4<f32>)> = Vec::with_capacity(stack.len());
	let mut visited: HashSet<Entity> = HashSet::new();
	while let Some((entity, world_mat)) = stack.pop() {
		if !visited.insert(entity) {
			continue;
		}
		updates.push((entity, world_mat));
		if let Ok(children) = world.get::<&Children>(entity) {
			for &child in &children.0 {
				let local = world.get::<&LocalTransform>(child).map(|t| t.matrix()).unwrap_or(Mat4x4::IDENTITY);
				stack.push((child, world_mat * local));
			}
		}
	}

	for (entity, matrix) in updates {
		if let Ok(mut existing) = world.get::<&mut WorldTransform>(entity) {
			existing.0 = matrix;
		} else {
			let _ = world.insert_one(entity, WorldTransform(matrix));
		}
	}
}
