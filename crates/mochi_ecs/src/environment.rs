// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use hecs::{Entity, World};

use crate::{Component, Name};


/// Marks the entity that holds scene-wide settings: components that exist once per scene, such as post-processing,
/// sky and fog (`mochi_rendering`), gravity (`mochi_physics`) or navmesh baking (`mochi_nav`).
#[derive(Component, Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct Environment;

/// The scene's setting of type `T`, or its default when the scene has none.
pub fn environment<T: Clone + Default + Send + Sync + 'static>(world: &World) -> T {
	world.query::<&T>().iter().next().map(|(_, v)| v.clone()).unwrap_or_default()
}

/// The scene's setting of type `T`, created on the [`Environment`] entity (spawned if needed) when missing.
pub fn environment_mut<T: Default + Send + Sync + 'static>(world: &mut World) -> &mut T {
	let entity = match world.query_mut::<&T>().into_iter().next() {
		Some((e, _)) => e,
		None => {
			let env = environment_entity(world);
			let _ = world.insert_one(env, T::default());
			env
		}
	};
	world.query_one_mut::<&mut T>(entity).expect("environment entity holds the setting")
}

fn environment_entity(world: &mut World) -> Entity {
	match world.query_mut::<&Environment>().into_iter().next() {
		Some((e, _)) => e,
		None => world.spawn((Environment, Name::new("Environment"))),
	}
}
