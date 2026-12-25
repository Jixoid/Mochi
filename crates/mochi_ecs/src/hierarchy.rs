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

use crate::{Component, LocalTransform, WorldTransform};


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


/// Switches the entity off, with everything below it: it is not drawn, gives no light, sound or particles, has no body
/// and its scripts do not run. See [`set_active`].
#[derive(Component, Copy, Clone, Debug, Default, PartialEq, Eq)]
#[component(category = "General")]
pub struct Inactive;

/// On every entity that is [`Inactive`] or is below one that is. Derived data, never saved: kept by [`set_active`] and
/// [`propagate_transforms`]. Systems leave out the entities that have it.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct InactiveInHierarchy;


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

/// Switches `entity` and everything below it on or off, at once; see [`Inactive`].
pub fn set_active(world: &mut World, entity: Entity, active: bool) {
	if active {
		let _ = world.remove_one::<Inactive>(entity);
	} else {
		let _ = world.insert_one(entity, Inactive);
	}
	let above = world
		.get::<&Parent>(entity)
		.is_ok_and(|p| world.get::<&InactiveInHierarchy>(p.0).is_ok());
	mark_inactive(world, vec![(entity, above)]);
}

/// Sets [`InactiveInHierarchy`] below the given entities; each comes with whether the ones above it are inactive.
fn mark_inactive(world: &mut World, mut stack: Vec<(Entity, bool)>) {
	let mut visited: HashSet<Entity> = HashSet::new();
	while let Some((entity, above)) = stack.pop() {
		if !visited.insert(entity) {
			continue;
		}
		let inactive = above || world.get::<&Inactive>(entity).is_ok();
		let marked = world.get::<&InactiveInHierarchy>(entity).is_ok();
		if inactive && !marked {
			let _ = world.insert_one(entity, InactiveInHierarchy);
		} else if !inactive && marked {
			let _ = world.remove_one::<InactiveInHierarchy>(entity);
		}
		if let Ok(children) = world.get::<&Children>(entity) {
			stack.extend(children.0.iter().map(|&child| (child, inactive)));
		}
	}
}

/// Brings [`InactiveInHierarchy`] up to date with the [`Inactive`] components and the hierarchy of the whole world.
fn propagate_inactive(world: &mut World) {
	let any = world.query::<&Inactive>().iter().next().is_some() || world.query::<&InactiveInHierarchy>().iter().next().is_some();
	if !any {
		return;
	}
	let roots = world.iter().map(|e| e.entity()).filter(|&e| {
		let parent = world.get::<&Parent>(e).ok().map(|p| p.0);
		parent.is_none_or(|p| !world.contains(p))
	});
	let roots = roots.map(|e| (e, false)).collect();
	mark_inactive(world, roots);
}

/// Recomputes [`WorldTransform`] for every entity under a root that has a [`LocalTransform`]; children without a
/// local transform inherit their parent's placement. Does the same for [`InactiveInHierarchy`].
pub fn propagate_transforms(world: &mut World) {
	propagate_inactive(world);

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
