// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use mochi_asset::engine_components;
use mochi_reflect::text;


/// Every registered component round-trips its default through the text format, and no two share a name.
#[test]
fn every_component_round_trips_through_text() {
	let registry = engine_components();
	let mut world = mochi_ecs::World::new();
	let mut names = Vec::new();
	for info in registry.iter() {
		names.push(info.name());
		let entity = world.spawn(());
		info.insert_default(&mut world, entity).unwrap();
		let value = info.get(&world, entity).unwrap();
		let src = text::to_text(&value);
		let parsed = text::from_text(&src).unwrap_or_else(|e| panic!("{}: {e}\n{src}", info.name()));
		let other = world.spawn(());
		info.insert(&mut world, other, &parsed).unwrap_or_else(|e| panic!("{}: {e}\n{src}", info.name()));
		assert_eq!(info.get(&world, other), Some(value), "{}", info.name());
	}
	let count = names.len();
	names.sort_unstable();
	names.dedup();
	assert_eq!(names.len(), count);
	assert!(count >= 25, "{count} components registered");
}

#[test]
fn a_wrong_name_finds_the_component_it_is_like() {
	let registry = engine_components();
	let like = |name| registry.like(name).map(|info| info.name());
	assert_eq!(like("camera"), Some("Camera"));
	assert_eq!(like("Rigidbody3D"), Some("RigidBody"));
	assert_eq!(like("Transfrom"), Some("Transform"));
	assert_eq!(like("Zzzz"), None);
}
