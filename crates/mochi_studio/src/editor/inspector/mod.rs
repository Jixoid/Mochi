// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


mod clipboard;
pub mod fields;
pub mod navigation;
pub mod reflect_ui;

use std::sync::{Arc, Mutex};

use mochi::ecs::{Component, Environment, Name};
use mochi::nav::NavigationSettings;
use mochi::rendering::ParticleEmitter;
use mochi_files::document::Document;
use nimbus::core::{Anchor, ObjectID, TaskQueue, UiTree};
use nimbus::theme::{DColor, MonetRole};
use nimbus::ui::{Button, ButtonVariant, ComboBox, Edit, Text};

use super::commands::duplicate_selected_entity;
use super::console::push_console_log;
use super::hierarchy::rebuild_hierarchy;
use super::scene_doc::{reassign_ids, set_name};
use super::state::{EditorState, clear_children, entity_display_name};
use super::viewport::{sync_gizmo_from_selection, update_header_and_status};
use fields::{insert_label, insert_section};
use reflect_ui::{build_component_section, registry, title_case};


pub fn rebuild_inspector(tree: &mut UiTree, state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue) {
	let (ids, selected_opt) = {
		let guard = state.lock().unwrap();
		let Some(ids) = guard.ids else { return };
		let selected_opt = guard
			.selected_index
			.and_then(|i| guard.scene.entities.get(i).cloned().map(|e| (i, e)));
		(ids, selected_opt)
	};

	clear_children(tree, ids.inspector_content);

	let Some((idx, entity)) = selected_opt else {
		tree.insert_child(
			ids.inspector_content,
			Text::builder()
				.text("Select an entity from the Hierarchy to inspect it.")
				.font_size(12.0)
				.color(DColor::from(MonetRole::OnSurfaceVariant))
				.build(),
		);
		insert_label(tree, ids.inspector_content, "Scene settings (sky, fog, post-process, physics, navigation) are components of the Environment entity.");
		tree.needs_layout = true;
		tree.needs_redraw = true;
		return;
	};

	// General (Name + Duplicate)
	let gen_sec = insert_section(tree, ids.inspector_content, "General", true);
	{
		let state_clone = Arc::clone(state);
		let tasks_clone = tasks.clone();
		let edit_id = tree.insert_child(
			gen_sec,
			Edit::builder()
				.title("Name")
				.text(entity_display_name(&entity, idx))
				.on_changed(move |new_name: String| {
					{
						let mut guard = state_clone.lock().unwrap();
						if let Some(e) = guard.scene.entities.get_mut(idx) {
							set_name(e, &new_name);
							guard.dirty = true;
						}
					}
					let state_inner = Arc::clone(&state_clone);
					tasks_clone.push_tree(move |tree| {
						update_header_and_status(tree, &state_inner, None);
						rebuild_hierarchy(tree, &state_inner);
					});
				})
				.build(),
		);
		tree.set_anchor(edit_id, Some(Anchor::TopFill));

		let state_dup = Arc::clone(state);
		let tasks_dup = tasks.clone();
		let dup_id = tree.insert_child(
			gen_sec,
			Button::builder()
				.text("Duplicate Entity")
				.font_size(12.0)
				.variant(ButtonVariant::Outlined)
				.on_click(move || {
					duplicate_selected_entity(&state_dup, &tasks_dup);
				})
				.build(),
		);
		tree.set_anchor(dup_id, Some(Anchor::TopFill));

		let state_prefab = Arc::clone(state);
		let tasks_prefab = tasks.clone();
		let prefab_btn = tree.insert_child(
			gen_sec,
			Button::builder()
				.text("Save as Prefab (.mprefab.ron)")
				.font_size(12.0)
				.variant(ButtonVariant::Outlined)
				.on_click(move || {
					let res: Result<String, String> = {
						let guard = state_prefab.lock().unwrap();
						let Some(ent) = guard.scene.entities.get(idx).cloned() else {
							return;
						};
						let raw_name = entity_display_name(&ent, idx);
						let safe_stem: String = raw_name
							.chars()
							.map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' })
							.collect();
						let mut root = ent;
						reassign_ids(&mut root);
						let prefab = Document { entities: vec![root] };
						let prefabs_dir = guard.entry.project_dir.join("prefabs");
						let out_path = prefabs_dir.join(format!("{safe_stem}.mprefab.ron"));
						std::fs::create_dir_all(&prefabs_dir)
							.map_err(|e| format!("Failed to create prefabs/ folder: {e}"))
							.and_then(|()| std::fs::write(&out_path, prefab.to_text()).map_err(|e| format!("Failed to write prefab: {e}")))
							.map(|()| format!("prefabs/{safe_stem}.mprefab.ron"))
					};
					let st = Arc::clone(&state_prefab);
					tasks_prefab.push_tree(move |tree| match res {
						Ok(rel) => {
							super::asset_browser::populate_asset_browser(tree, &st);
							push_console_log(tree, &st, "INFO", &format!("Prefab saved: {rel}"));
							update_header_and_status(tree, &st, Some(format!("Prefab saved: {rel}")));
						}
						Err(err) => {
							push_console_log(tree, &st, "ERROR", &err);
						}
					});
				})
				.build(),
		);
		tree.set_anchor(prefab_btn, Some(Anchor::TopFill));
		clipboard::build_clipboard_row(tree, gen_sec, idx, state, tasks);
	}

	if let Some(prefab) = &entity.prefab {
		insert_label(tree, ids.inspector_content, &format!("Prefab instance of {prefab}; components below are applied on top of it."));
	}

	for (name, value) in entity.components.iter().filter(|(n, _)| n != Name::NAME) {
		let Some(info) = registry().get(name) else {
			insert_label(tree, ids.inspector_content, &format!("Unknown component '{name}' (kept when saving)"));
			continue;
		};
		let section = build_component_section(tree, ids.inspector_content, idx, info, value, state, tasks);
		if name == NavigationSettings::NAME {
			navigation::build_bake_row(tree, section, state, tasks);
		} else if name == ParticleEmitter::NAME {
			insert_restart_button(tree, section, state);
		}
		insert_remove_button(tree, section, idx, info.name(), state, tasks);
	}

	build_add_component_section(tree, ids.inspector_content, &entity, state, tasks);

	tree.needs_layout = true;
	tree.needs_redraw = true;
}


fn insert_restart_button(tree: &mut UiTree, parent: ObjectID, state: &Arc<Mutex<EditorState>>) {
	let state = Arc::clone(state);
	let id = tree.insert_child(
		parent,
		Button::builder()
			.text("Restart Preview")
			.font_size(12.0)
			.variant(ButtonVariant::Tonal)
			.on_click(move || {
				let guard = state.lock().unwrap();
				if let Some(idx) = guard.selected_index {
					guard.vp_ctrl.restart_particle_emitter(idx);
				}
			})
			.build(),
	);
	tree.set_anchor(id, Some(Anchor::TopFill));
}


fn insert_remove_button(tree: &mut UiTree, parent: ObjectID, idx: usize, name: &'static str, state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue) {
	let state = Arc::clone(state);
	let tasks = tasks.clone();
	let id = tree.insert_child(
		parent,
		Button::builder()
			.text(format!("Remove {}", title_case(name)))
			.font_size(12.0)
			.variant(ButtonVariant::Outlined)
			.on_click(move || {
				{
					let mut guard = state.lock().unwrap();
					guard.record_undo(format!("Remove {name}"));
					if let Some(e) = guard.scene.entities.get_mut(idx)
						&& e.remove_component(name).is_some()
					{
						guard.dirty = true;
						guard.vp_ctrl.remove_component(idx, name);
					}
				}
				refresh_after_structure_change(&state, &tasks, format!("Removed {} component", title_case(name)));
			})
			.build(),
	);
	tree.set_anchor(id, Some(Anchor::TopFill));
}


fn refresh_after_structure_change(state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue, msg: String) {
	let state = Arc::clone(state);
	let tasks_inner = tasks.clone();
	tasks.push_tree(move |tree| {
		push_console_log(tree, &state, "ECS", &msg);
		update_header_and_status(tree, &state, Some(msg));
		rebuild_hierarchy(tree, &state);
		rebuild_inspector(tree, &state, &tasks_inner);
		sync_gizmo_from_selection(tree, &state);
	});
}


fn build_add_component_section(
	tree: &mut UiTree,
	parent: ObjectID,
	entity: &mochi_files::document::EntityDocument,
	state: &Arc<Mutex<EditorState>>,
	tasks: &TaskQueue,
) {
	// The Environment marker belongs to one entity per scene; it is added with the scene, not by hand.
	let mut missing: Vec<&'static str> = registry()
		.iter()
		.map(|info| info.name())
		.filter(|name| !entity.has(name) && *name != Name::NAME && *name != Environment::NAME)
		.collect();
	missing.sort_unstable();
	if missing.is_empty() {
		return;
	}

	let labels: Vec<String> = missing.iter().map(|n| title_case(n)).collect();
	let selected = {
		let mut guard = state.lock().unwrap();
		if guard.add_component_choice >= missing.len() {
			guard.add_component_choice = 0;
		}
		guard.add_component_choice
	};

	let sec = insert_section(tree, parent, "+ Add Component", false);

	let state_sel = Arc::clone(state);
	let cb_id = tree.insert_child(
		sec,
		ComboBox::builder()
			.title("Component Type")
			.items(labels)
			.selected(selected)
			.on_changed(move |sel: usize, _label: String| {
				state_sel.lock().unwrap().add_component_choice = sel;
			})
			.build(),
	);
	tree.set_anchor(cb_id, Some(Anchor::TopFill));

	let state_add = Arc::clone(state);
	let tasks_add = tasks.clone();
	let add_btn = tree.insert_child(
		sec,
		Button::builder()
			.text("+ Add Selected Component")
			.variant(ButtonVariant::Tonal)
			.on_click(move || {
				let name = {
					let mut guard = state_add.lock().unwrap();
					let Some(idx) = guard.selected_index else {
						return;
					};
					let name = missing[guard.add_component_choice.min(missing.len() - 1)];
					let Some(info) = registry().get(name) else {
						return;
					};
					guard.record_undo(format!("Add {name}"));
					let default = info.default_value();
					if let Some(e) = guard.scene.entities.get_mut(idx) {
						e.set_component(name, default.minimal(&default));
						guard.dirty = true;
						guard.vp_ctrl.set_component(idx, name, default);
					}
					name
				};
				refresh_after_structure_change(&state_add, &tasks_add, format!("Added {} component", title_case(name)));
			})
			.build(),
	);
	tree.set_anchor(add_btn, Some(Anchor::TopFill));
}
