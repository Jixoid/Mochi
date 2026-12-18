// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use mochi_ecs::ComponentRegistry;


/// Every component the engine can save, load and edit, by name.
pub fn engine_components() -> ComponentRegistry {
	let mut registry = ComponentRegistry::default();
	mochi_ecs::register(&mut registry);
	mochi_rendering::register(&mut registry);
	mochi_animation::register(&mut registry);
	mochi_physics::register(&mut registry);
	mochi_nav::register(&mut registry);
	mochi_audio::register(&mut registry);
	mochi_script::register(&mut registry);
	registry
}
