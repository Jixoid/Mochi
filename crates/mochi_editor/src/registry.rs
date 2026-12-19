// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::sync::OnceLock;

use mochi_ecs::{Component, ComponentRegistry, Environment};
use mochi_files::document::EntityDocument;


/// The components scenes can hold.
pub fn registry() -> &'static ComponentRegistry {
	static REGISTRY: OnceLock<ComponentRegistry> = OnceLock::new();
	REGISTRY.get_or_init(mochi_asset::engine_components)
}

/// Whether `name` may only be on a scene's Environment entity: the marker itself or a scene setting.
pub fn is_scene_setting(name: &str) -> bool {
	name == Environment::NAME || registry().get(name).is_some_and(|i| i.is_scene_setting())
}

/// Whether `entity` or one of its children holds scene settings: such a subtree is never copied or saved as a prefab.
pub fn holds_scene_settings(entity: &EntityDocument) -> bool {
	entity.components.iter().any(|(name, _)| is_scene_setting(name)) || entity.children.iter().any(holds_scene_settings)
}
