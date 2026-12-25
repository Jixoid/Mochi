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
pub mod params;
pub mod reflect_ui;

use std::sync::{Arc, Mutex};

use mochi::ecs::{Component, Environment, Name};
use mochi::reflect::Reflect;
use mochi::nav::NavigationSettings;
use mochi::rendering::{Model, ParticleEmitter};
use nimbus::core::{Anchor, ObjectID, TaskQueue, UiTree};
use nimbus::theme::{DColor, MonetRole};
use nimbus::ui::{Button, ButtonVariant, ComboBox, Edit, Text};

use super::console::push_console_log;
use super::hierarchy::rebuild_hierarchy;
use super::scene::NodeSource;
use super::state::{EditorState, clear_children, entity_display_name};
use super::viewport::{sync_gizmo_from_selection, update_header_and_status};
use fields::{insert_label, insert_section};
use reflect_ui::{build_component_section, registry, title_case};


/// Who else is on this entity: editing which components, or just looking at it.
fn others_on(state: &EditorState, node: &super::scene::Node, reference: Option<&str>) -> String {
	let me = state.session.link().actor().session;
	let mut editing: Vec<String> = Vec::new();
	if let (NodeSource::Own(_), Some(id)) = (&node.source, node.entity.id) {
		for lock in state.scene.locks().iter().filter(|l| l.holder.session != me && l.key.entity == id) {
			let what = lock.key.component.clone().map_or_else(|| "the whole entity".to_string(), |c| title_case(&c));
			editing.push(format!("{} is editing {what}", lock.holder.label()));
		}
	}
	let watching: Vec<String> = state
		.scene
		.presence()
		.iter()
		.filter(|p| p.actor.session != me && p.entity.as_deref() == reference && reference.is_some())
		.map(|p| p.actor.label())
		.collect();
	if !watching.is_empty() {
		editing.push(format!("Also selected by {}", watching.join(", ")));
	}
	editing.join(". ")
}


pub fn rebuild_inspector(tree: &mut UiTree, state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue) {
	let (ids, selected, others) = {
		let mut guard = state.lock().unwrap();
		let Some(ids) = guard.ids else { return };
		let selected = guard.selected_index.zip(guard.selected_node());
		let reference = guard.selected_ref();
		let key = guard.scene.key().clone();
		guard.session.show_selection(&key, reference.clone());
		let others = selected.as_ref().map(|(_, node)| others_on(&guard, node, reference.as_deref())).unwrap_or_default();
		(ids, selected, others)
	};

	clear_children(tree, ids.inspector_content);

	let Some((idx, node)) = selected else {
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
	let source = node.source.clone();
	let top_level = source == NodeSource::Own(vec![idx]);
	let environment = top_level && node.entity.prefab.is_none() && node.entity.has(Environment::NAME);
	let settings_allowed = environment && !state.lock().unwrap().editing_prefab();

	if !others.is_empty() {
		insert_label(tree, ids.inspector_content, &others);
	}
	let gen_sec = insert_section(tree, ids.inspector_content, "General", true);
	if source != NodeSource::ReadOnly {
		let state_clone = Arc::clone(state);
		let tasks_clone = tasks.clone();
		let source_name = source.clone();
		let edit_id = tree.insert_child(
			gen_sec,
			Edit::builder()
				.title("Name")
				.text(entity_display_name(&node.entity, idx))
				.on_changed(move |new_name: String| {
					let refused = {
						let mut guard = state_clone.lock().unwrap();
						let merge = Some(format!("name:{source_name:?}"));
						guard.set_node_component("Rename Entity", merge, &source_name, Name::NAME, Name::new(new_name).to_value()).err()
					};
					let state_inner = Arc::clone(&state_clone);
					tasks_clone.push_tree(move |tree| {
						update_header_and_status(tree, &state_inner, refused);
						rebuild_hierarchy(tree, &state_inner);
					});
				})
				.build(),
		);
		tree.set_anchor(edit_id, Some(Anchor::TopFill));
	}
	if environment {
		insert_label(tree, gen_sec, "The scene's settings: only this entity holds scene-wide components such as sky, fog and physics.");
	}
	if top_level && !environment {
		let state_dup = Arc::clone(state);
		insert_button(tree, gen_sec, "Duplicate Entity", move || super::actions::run(&state_dup, "EditDuplicateEntity"));
		clipboard::build_clipboard_row(tree, gen_sec, idx, state, tasks);
	}

	match (&source, &node.entity.prefab) {
		(NodeSource::Own(path), Some(prefab)) => build_instance_section(tree, ids.inspector_content, path, prefab, state, tasks),
		(NodeSource::Own(_), None) if environment => {}
		(NodeSource::Own(path), None) => {
			let (state, tasks, path) = (Arc::clone(state), tasks.clone(), path.clone());
			insert_button(tree, gen_sec, "Save as Prefab", move || {
				let res = {
					let mut guard = state.lock().unwrap();
					guard.session.local_files().and_then(|()| guard.edit("Save as Prefab", None, |tx| tx.save_as_prefab(&path)))
				};
				let msg = res.map(|rel| format!("Saved prefab {rel}; the entity is now an instance of it"));
				super::asset_browser::refresh_after(&state, &tasks, msg);
			});
		}
		(NodeSource::Inner { .. }, _) => {
			insert_label(tree, ids.inspector_content, "Entity of a prefab instance: changes are saved as overrides of the instance. Delete leaves it out of this instance.");
		}
		(NodeSource::ReadOnly, _) => {
			insert_label(tree, ids.inspector_content, "Inside a prefab nested in another prefab: open that prefab to edit it.");
		}
	}

	for (name, value) in node.entity.components.iter().filter(|(n, _)| n != Name::NAME) {
		let Some(info) = registry().get(name) else {
			insert_label(tree, ids.inspector_content, &format!("Unknown component '{name}' (kept when saving)"));
			continue;
		};
		if source == NodeSource::ReadOnly {
			insert_label(tree, ids.inspector_content, &title_case(name));
			continue;
		}
		let value = &info.complete(value).map_or_else(|_| value.clone(), |full| state.lock().unwrap().shown_value(&source, name, full));
		let overridden = node.overridden.contains(name);
		let section = build_component_section(tree, ids.inspector_content, &source, info, value, overridden, state, tasks);
		if name == NavigationSettings::NAME {
			navigation::build_bake_row(tree, section, state, tasks);
		} else if name == ParticleEmitter::NAME {
			insert_restart_button(tree, section, state);
		} else if name == Model::NAME {
			let (st, tk, src) = (Arc::clone(state), tasks.clone(), source.clone());
			insert_button(tree, section, "Extract Materials", move || {
				let res = {
					let mut guard = st.lock().unwrap();
					guard.session.local_files().and_then(|()| guard.edit("Extract Materials", None, |tx| tx.extract_materials(&src)))
				};
				super::asset_browser::refresh_after(&st, &tk, res);
			});
		}
		if overridden {
			let (st, tk, src, name) = (Arc::clone(state), tasks.clone(), source.clone(), info.name());
			insert_button(tree, section, "Revert to Prefab", move || {
				let res = st.lock().unwrap().edit(&format!("Revert {name}"), None, |tx| tx.revert_node_component(&src, name));
				refresh_after_structure_change(&st, &tk, res.map(|()| format!("Reverted {}", title_case(name))));
			});
		}
		insert_remove_button(tree, section, &source, info.name(), state, tasks);
	}
	// Components the instance removed from a prefab entity can be brought back.
	for name in node.overridden.iter().filter(|n| !node.entity.has(n)) {
		let (st, tk, src) = (Arc::clone(state), tasks.clone(), source.clone());
		let Some(name) = registry().get(name).map(|i| i.name()) else { continue };
		insert_button(tree, ids.inspector_content, &format!("Restore removed {}", title_case(name)), move || {
			let res = st.lock().unwrap().edit(&format!("Restore {name}"), None, |tx| tx.revert_node_component(&src, name));
			refresh_after_structure_change(&st, &tk, res.map(|()| format!("Restored {}", title_case(name))));
		});
	}

	if source != NodeSource::ReadOnly {
		build_add_component_section(tree, ids.inspector_content, &node.entity, &source, settings_allowed, state, tasks);
	}

	tree.needs_layout = true;
	tree.needs_redraw = true;
}


/// Open, apply, revert and unpack for the prefab instance at the document path `path`.
fn build_instance_section(tree: &mut UiTree, parent: ObjectID, path: &[usize], prefab: &str, state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue) {
	let sec = insert_section(tree, parent, "Prefab Instance", true);
	insert_label(tree, sec, &format!("Instance of {prefab}. Components marked (overridden) differ from the prefab."));
	{
		let (st, tk) = (Arc::clone(state), tasks.clone());
		let file = st.lock().unwrap().entry.project_dir.join(prefab);
		insert_button(tree, sec, "Open Prefab", move || super::commands::open_scene_in_viewport_tab(&st, &tk, file.clone()));
	}
	type Action = fn(&mut EditorState, &[usize]) -> Result<String, String>;
	let actions: [(&str, Action); 3] = [
		("Apply Overrides to Prefab", |s, p| {
			s.session.local_files()?;
			let rel = s.edit("Apply to prefab", None, |tx| tx.apply_instance_to_prefab(p))?;
			s.respawn_instances_of(&rel);
			Ok(format!("Applied overrides to {rel}"))
		}),
		("Revert All Overrides", |s, p| {
			s.edit("Revert overrides", None, |tx| tx.revert_instance(p))?;
			Ok("Reverted the instance to its prefab".into())
		}),
		("Unpack Instance", |s, p| {
			s.edit("Unpack prefab", None, |tx| tx.unpack_instance(p))?;
			Ok("Unpacked the instance into plain entities".into())
		}),
	];
	for (text, action) in actions {
		let (st, tk, path) = (Arc::clone(state), tasks.clone(), path.to_vec());
		insert_button(tree, sec, text, move || {
			let res = action(&mut st.lock().unwrap(), &path);
			super::asset_browser::refresh_after(&st, &tk, res);
		});
	}
}


fn insert_button(tree: &mut UiTree, parent: ObjectID, text: &str, on_click: impl Fn() + Send + Sync + 'static) {
	let id = tree.insert_child(
		parent,
		Button::builder()
			.text(text)
			.font_size(12.0)
			.variant(ButtonVariant::Outlined)
			.on_click(on_click)
			.build(),
	);
	tree.set_anchor(id, Some(Anchor::TopFill));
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


fn insert_remove_button(tree: &mut UiTree, parent: ObjectID, source: &NodeSource, name: &'static str, state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue) {
	let state = Arc::clone(state);
	let tasks = tasks.clone();
	let source = source.clone();
	let id = tree.insert_child(
		parent,
		Button::builder()
			.text(format!("Remove {}", title_case(name)))
			.font_size(12.0)
			.variant(ButtonVariant::Outlined)
			.on_click(move || {
				let res = state.lock().unwrap().edit(&format!("Remove {name}"), None, |tx| tx.remove_node_component(&source, name));
				refresh_after_structure_change(&state, &tasks, res.map(|()| format!("Removed {} component", title_case(name))));
			})
			.build(),
	);
	tree.set_anchor(id, Some(Anchor::TopFill));
}


fn refresh_after_structure_change(state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue, msg: Result<String, String>) {
	let state = Arc::clone(state);
	let tasks_inner = tasks.clone();
	tasks.push_tree(move |tree| {
		let (level, msg) = match msg {
			Ok(m) => ("ECS", m),
			Err(e) => ("WARN", e),
		};
		push_console_log(tree, &state, level, &msg);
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
	source: &NodeSource,
	settings_allowed: bool,
	state: &Arc<Mutex<EditorState>>,
	tasks: &TaskQueue,
) {
	let source = source.clone();
	// The Environment marker belongs to one entity per scene; it is added with the scene, not by hand.
	let mut missing: Vec<&'static str> = registry()
		.iter()
		.filter(|info| settings_allowed || !info.is_scene_setting())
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
				let res = {
					let mut guard = state_add.lock().unwrap();
					let name = missing[guard.add_component_choice.min(missing.len() - 1)];
					let Some(info) = registry().get(name) else {
						return;
					};
					guard
						.set_node_component(&format!("Add {name}"), None, &source, name, info.default_value())
						.map(|()| format!("Added {} component", title_case(name)))
				};
				refresh_after_structure_change(&state_add, &tasks_add, res);
			})
			.build(),
	);
	tree.set_anchor(add_btn, Some(Anchor::TopFill));
}
