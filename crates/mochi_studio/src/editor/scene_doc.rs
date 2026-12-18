// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use mochi::asset::{read_component, write_component};
use mochi::ecs::{Component, EntityId, LocalTransform, Name};
use mochi::math::Vec3;
use mochi::reflect::Value;
use mochi_files::document::EntityDocument;


/// `(name, value)` of a component for a document entity, without what matches the default.
pub fn component<T: Component>(c: T) -> (String, Value) {
	(T::NAME.to_string(), c.to_value().minimal(&T::default().to_value()))
}

/// A new entity with a fresh id, a name and a position.
pub fn new_entity(name: impl Into<String>, translation: Vec3<f32>, mut components: Vec<(String, Value)>) -> EntityDocument {
	let mut all = vec![component(Name::new(name)), component(LocalTransform::new(translation))];
	all.append(&mut components);
	EntityDocument {
		id: Some(EntityId::new().raw()),
		components: all,
		..Default::default()
	}
}

pub fn transform(entity: &EntityDocument) -> LocalTransform {
	read_component(entity).unwrap_or_default()
}

pub fn set_transform(entity: &mut EntityDocument, transform: &LocalTransform) {
	write_component(entity, transform);
}

pub fn set_name(entity: &mut EntityDocument, name: &str) {
	write_component(entity, &Name::new(name));
}

/// Gives the entity and its children new ids, as a copy must not share them with the original.
pub fn reassign_ids(entity: &mut EntityDocument) {
	entity.id = Some(EntityId::new().raw());
	entity.children.iter_mut().for_each(reassign_ids);
}
