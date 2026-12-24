// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


//! Entity/component core shared by every engine crate: the [`Component`] trait and [`ComponentRegistry`], the
//! transform and hierarchy components, and stable [`EntityId`]s. Domain components (lights, bodies, ...) live in
//! their own crates and register themselves through a `register(&mut ComponentRegistry)` function.


extern crate self as mochi_ecs;

mod component;
mod environment;
mod hierarchy;
mod id;
mod meta;
mod scene;
mod schedule;
mod transform;


pub use hecs::{self, Entity, NoSuchEntity, World};
pub use mochi_reflect as reflect;
pub use mochi_reflect_derive::Component;

pub use component::{Component, ComponentError, ComponentInfo, ComponentRegistry};
pub use environment::{Environment, environment, environment_mut};
pub use hierarchy::{
	Children, Inactive, InactiveInHierarchy, Parent, despawn_recursive, propagate_transforms, remove_parent, set_active, set_parent,
	world_pose,
};
pub use id::EntityId;
pub use meta::{Name, Tag};
pub use scene::{Resources, Scene};
pub use schedule::{Order, Schedule, Stage};
pub use transform::{LocalTransform, WorldTransform};


/// Registers the components defined in this crate.
pub fn register(registry: &mut ComponentRegistry) {
	registry.register::<Name>();
	registry.register::<Environment>();
	registry.register::<Tag>();
	registry.register::<Inactive>();
	registry.register::<LocalTransform>();
}
