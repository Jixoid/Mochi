// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::sync::{Arc, Mutex};

use mochi::ecs::{Component, Environment, LocalTransform, Name};
use mochi::reflect::Value;
use mochi_files::document::EntityDocument;
use nimbus::core::{Anchor, ObjectID, TaskQueue, UiTree};
use nimbus::math::Color;
use nimbus::ui::{Button, ButtonVariant, HBox};

use super::super::console::push_console_log;
use super::super::hierarchy::rebuild_hierarchy;
use super::super::state::EditorState;
use super::super::viewport::{sync_gizmo_from_selection, update_header_and_status};
use super::rebuild_inspector;
use super::reflect_ui::is_scene_setting;


/// The components an entity's "Copy Components" takes: everything but its identity and placement.
fn copyable(entity: &EntityDocument) -> Vec<(String, Value)> {
	entity
		.components
		.iter()
		.filter(|(name, _)| name != Name::NAME && name != LocalTransform::NAME && name != Environment::NAME)
		.cloned()
		.collect()
}

/// Replaces components of the same type and adds the rest; scene settings go only onto an Environment entity. Returns
/// how many were applied.
pub(super) fn paste_components(target: &mut EntityDocument, comps: &[(String, Value)]) -> usize {
	let environment = target.has(Environment::NAME);
	let mut applied = 0;
	for (name, value) in comps.iter().filter(|(name, _)| environment || !is_scene_setting(name)) {
		target.set_component(name, value.clone());
		applied += 1;
	}
	applied
}

pub(super) fn build_clipboard_row(tree: &mut UiTree, parent: ObjectID, idx: usize, state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue) {
	let (own_count, clip_count) = {
		let guard = state.lock().unwrap();
		let own = guard.scene.entities.get(idx).map_or(0, |e| copyable(e).len());
		(own, guard.component_clipboard.len())
	};

	let row = tree.insert_child(parent, HBox::builder().spacing(8.0).color(Color::TRANSPARENT).build());
	tree.set_anchor(row, Some(Anchor::TopFill));

	{
		let state = Arc::clone(state);
		let tasks = tasks.clone();
		tree.insert_child(
			row,
			Button::builder()
				.text(format!("Copy Components ({own_count})"))
				.font_size(12.0)
				.variant(ButtonVariant::Outlined)
				.on_click(move || {
					let count = {
						let mut guard = state.lock().unwrap();
						let comps = guard.scene.entities.get(idx).map(copyable).unwrap_or_default();
						let n = comps.len();
						guard.component_clipboard = comps;
						n
					};
					let st = Arc::clone(&state);
					let tk = tasks.clone();
					tasks.push_tree(move |tree| {
						update_header_and_status(tree, &st, Some(format!("Copied {count} components to clipboard")));
						rebuild_inspector(tree, &st, &tk);
					});
				})
				.build(),
		);
	}

	if clip_count > 0 {
		let state = Arc::clone(state);
		let tasks = tasks.clone();
		tree.insert_child(
			row,
			Button::builder()
				.text(format!("Paste ({clip_count})"))
				.font_size(12.0)
				.variant(ButtonVariant::Tonal)
				.on_click(move || {
					let applied = {
						let mut guard = state.lock().unwrap();
						let clip = guard.component_clipboard.clone();
						guard.record_undo("Paste Components");
						let applied = guard.scene.entities.get_mut(idx).map_or(0, |e| paste_components(e, &clip));
						if applied > 0 {
							guard.dirty = true;
							guard.reload_viewport_scene();
						}
						applied
					};
					let st = Arc::clone(&state);
					let tk = tasks.clone();
					tasks.push_tree(move |tree| {
						let msg = format!("Pasted {applied} components");
						push_console_log(tree, &st, "ECS", &msg);
						update_header_and_status(tree, &st, Some(msg));
						rebuild_hierarchy(tree, &st);
						rebuild_inspector(tree, &st, &tk);
						sync_gizmo_from_selection(tree, &st);
					});
				})
				.build(),
		);
	}
}


#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn paste_replaces_same_type_and_adds_new() {
		let height = |h: f64| ("CharacterController".to_string(), Value::Struct(vec![("height".into(), Value::Float(h))]));
		let mut target = EntityDocument {
			components: vec![height(1.0), ("Name".into(), Value::String("A".into()))],
			..Default::default()
		};
		let clip = vec![height(2.5), ("Camera".into(), Value::Struct(Vec::new()))];

		assert_eq!(paste_components(&mut target, &clip), 2);
		assert_eq!(target.components.len(), 3);
		assert_eq!(target.component("CharacterController"), Some(&height(2.5).1));
		assert_eq!(target.name(), Some("A"));

		let fog = vec![("Fog".to_string(), Value::Struct(Vec::new()))];
		assert_eq!(paste_components(&mut target, &fog), 0, "scene settings stay off ordinary entities");
		let mut environment = EntityDocument { components: vec![("Environment".into(), Value::Struct(Vec::new()))], ..Default::default() };
		assert_eq!(paste_components(&mut environment, &fog), 1);
		assert!(copyable(&target).iter().all(|(n, _)| n != "Name"));
	}
}
