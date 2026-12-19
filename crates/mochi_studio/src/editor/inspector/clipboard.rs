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
						guard.edit("Paste Components", None, |tx| tx.paste_components(&[idx], &clip))
					};
					let st = Arc::clone(&state);
					let tk = tasks.clone();
					tasks.push_tree(move |tree| {
						let msg = match applied {
							Ok(n) => format!("Pasted {n} components"),
							Err(e) => e,
						};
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
		let target = EntityDocument {
			components: vec![height(1.0), ("Name".into(), Value::String("A".into()))],
			..Default::default()
		};
		let environment = EntityDocument { components: vec![("Environment".into(), Value::Struct(Vec::new()))], ..Default::default() };
		let document = mochi_files::document::Document { entities: vec![target, environment] };
		let mut doc = mochi_editor::SceneDoc::new(std::env::temp_dir(), "t.mscene.ron", document);
		let mut tx = mochi_editor::Tx::new(&mut doc);
		let clip = vec![height(2.5), ("Camera".into(), Value::Struct(Vec::new()))];
		let fog = vec![("Fog".to_string(), Value::Struct(Vec::new()))];
		assert_eq!(tx.paste_components(&[0], &clip), Ok(2));
		assert_eq!(tx.paste_components(&[0], &fog), Ok(0), "scene settings stay off ordinary entities");
		assert_eq!(tx.paste_components(&[1], &fog), Ok(1));
		tx.finish();

		let target = &doc.entities[0];
		assert_eq!(target.components.len(), 3);
		assert_eq!(target.component("CharacterController"), Some(&height(2.5).1));
		assert_eq!(target.name(), Some("A"));
		assert!(copyable(target).iter().all(|(n, _)| n != "Name"));
	}
}
