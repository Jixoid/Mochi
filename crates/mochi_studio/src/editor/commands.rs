// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::sync::{Arc, Mutex};

use nimbus::core::TaskQueue;
use nimbus::ui::{Toast, ToastKind};

use super::console::push_console_log;
use super::hierarchy::rebuild_hierarchy;
use super::inspector::rebuild_inspector;
use super::inspector::reflect_ui::holds_scene_settings;
use super::scene_doc::{reassign_ids, set_name, set_transform, transform};
use super::state::{EditorState, EntityPreset, HistorySnapshot, entity_display_name};
use super::viewport::{sync_gizmo_from_selection, update_header_and_status, update_viewport_hud};


pub fn save_scene(state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue) {
	let res = {
		let mut guard = state.lock().unwrap();
		let path = guard.entry.scene_path.clone();
		let res_write = std::fs::write(&path, guard.scene.to_text()).map_err(|e| format!("{e}"));
		match res_write {
			Ok(()) => {
				guard.dirty = false;
				Ok(format!("Saved: {}", guard.entry.display_path))
			}
			Err(e) => Err(format!("Save error: {e}")),
		}
	};
	let state = Arc::clone(state);
	tasks.push_tree(move |tree| {
		let (title, msg, kind, level) = match res {
			Ok(m) => ("Scene Saved", m, ToastKind::Success, "OK"),
			Err(m) => ("Save Error", m, ToastKind::Error, "ERR"),
		};
		Toast::builder().title(title).message(msg.clone()).kind(kind).show(tree);
		push_console_log(tree, &state, level, &msg);
		update_header_and_status(tree, &state, Some(msg));
	});
}


pub fn add_entity_preset(state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue, preset: EntityPreset) {
	let new_name = {
		let mut guard = state.lock().unwrap();
		guard.record_undo("Add Entity");
		let idx = guard.scene.entities.len() + 1;
		let entity = preset.build_entity(idx);
		let name = entity_display_name(&entity, idx - 1);
		guard.scene.entities.push(entity.clone());
		guard.selected_index = Some(guard.scene.entities.len() - 1);
		guard.dirty = true;
		guard.vp_ctrl.add_entity(entity);
		guard.vp_ctrl.set_selection(guard.selected_index);
		name
	};

	let state = Arc::clone(state);
	let tasks_inner = tasks.clone();
	tasks.push_tree(move |tree| {
		let msg = format!("Added new entity: {new_name}");
		push_console_log(tree, &state, "ECS", &msg);
		update_header_and_status(tree, &state, Some(msg));
		rebuild_hierarchy(tree, &state);
		rebuild_inspector(tree, &state, &tasks_inner);
		sync_gizmo_from_selection(tree, &state);
		update_viewport_hud(tree, &state);
	});
}


pub fn duplicate_selected_entity(state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue) {
	let dup_name = {
		let mut guard = state.lock().unwrap();
		let Some(idx) = guard.selected_index else {
			return;
		};
		let Some(mut cloned) = guard.scene.entities.get(idx).cloned() else {
			return;
		};
		if holds_scene_settings(&cloned) {
			drop(guard);
			refuse(state, tasks, "The Environment entity holds the scene settings; a scene has only one");
			return;
		}
		guard.record_undo("Duplicate Entity");
		let base = entity_display_name(&cloned, idx);
		let new_name = format!("{base}_Copy");
		set_name(&mut cloned, &new_name);
		let mut tf = transform(&cloned);
		tf.translation.x += 1.0;
		set_transform(&mut cloned, &tf);
		reassign_ids(&mut cloned);
		guard.scene.entities.push(cloned.clone());
		guard.selected_index = Some(guard.scene.entities.len() - 1);
		guard.dirty = true;
		guard.vp_ctrl.add_entity(cloned);
		guard.vp_ctrl.set_selection(guard.selected_index);
		new_name
	};

	let state = Arc::clone(state);
	let tasks_inner = tasks.clone();
	tasks.push_tree(move |tree| {
		let msg = format!("Duplicated entity: {dup_name}");
		push_console_log(tree, &state, "ECS", &msg);
		update_header_and_status(tree, &state, Some(msg));
		rebuild_hierarchy(tree, &state);
		rebuild_inspector(tree, &state, &tasks_inner);
		sync_gizmo_from_selection(tree, &state);
		update_viewport_hud(tree, &state);
	});
}


/// Tells the user why an action on the selection did nothing.
fn refuse(state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue, reason: &'static str) {
	let state = Arc::clone(state);
	tasks.push_tree(move |tree| {
		push_console_log(tree, &state, "WARN", reason);
		update_header_and_status(tree, &state, Some(reason.to_string()));
	});
}

pub fn delete_selected_entity(state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue) {
	let removed_name = {
		let mut guard = state.lock().unwrap();
		if guard.selected_node().is_some_and(|n| holds_scene_settings(&n.entity)) {
			drop(guard);
			refuse(state, tasks, "The Environment entity holds the scene settings and cannot be deleted");
			return;
		}
		if !guard.selected_positions().is_empty() {
			let removable = guard.selected_node().filter(|n| n.source != super::prefabs::NodeSource::ReadOnly);
			removable.and_then(|child| {
				guard.record_undo("Delete Entity");
				guard.remove_selected_child().then(|| entity_display_name(&child.entity, 0))
			})
		} else if let Some(idx) = guard.selected_index
			&& idx < guard.scene.entities.len()
		{
			guard.record_undo("Delete Entity");
			let removed = guard.scene.entities.remove(idx);
			guard.dirty = true;
			guard.vp_ctrl.remove_entity(idx);
			guard.selected_index = if guard.scene.entities.is_empty() {
				None
			} else {
				Some(idx.min(guard.scene.entities.len() - 1))
			};
			guard.vp_ctrl.set_selection(guard.selected_index);
			Some(entity_display_name(&removed, idx))
		} else {
			None
		}
	};

	if let Some(name) = removed_name {
		let state = Arc::clone(state);
		let tasks_inner = tasks.clone();
		tasks.push_tree(move |tree| {
			let msg = format!("Deleted entity: {name}");
			push_console_log(tree, &state, "ECS", &msg);
			update_header_and_status(tree, &state, Some(msg));
			rebuild_hierarchy(tree, &state);
			rebuild_inspector(tree, &state, &tasks_inner);
			sync_gizmo_from_selection(tree, &state);
			update_viewport_hud(tree, &state);
		});
	}
}


pub fn undo(state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue) {
	let label = {
		let mut guard = state.lock().unwrap();
		let Some(prev) = guard.history.undo.pop() else {
			return;
		};
		let current = HistorySnapshot {
			scene: guard.scene.clone(),
			selected_index: guard.selected_index,
			label: prev.label.clone(),
		};
		guard.history.redo.push(current);
		guard.scene = prev.scene;
		guard.selected_index = prev.selected_index;
		guard.dirty = true;
		guard.vp_ctrl.set_selection(guard.selected_index);
		guard.reload_viewport_scene();
		prev.label
	};

	let state = Arc::clone(state);
	let tasks_inner = tasks.clone();
	tasks.push_tree(move |tree| {
		let msg = format!("Undid: {label}");
		push_console_log(tree, &state, "UNDO", &msg);
		update_header_and_status(tree, &state, Some(msg));
		rebuild_hierarchy(tree, &state);
		rebuild_inspector(tree, &state, &tasks_inner);
		sync_gizmo_from_selection(tree, &state);
		update_viewport_hud(tree, &state);
	});
}


pub fn redo(state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue) {
	let label = {
		let mut guard = state.lock().unwrap();
		let Some(next) = guard.history.redo.pop() else {
			return;
		};
		let current = HistorySnapshot {
			scene: guard.scene.clone(),
			selected_index: guard.selected_index,
			label: next.label.clone(),
		};
		guard.history.undo.push(current);
		guard.scene = next.scene;
		guard.selected_index = next.selected_index;
		guard.dirty = true;
		guard.vp_ctrl.set_selection(guard.selected_index);
		guard.reload_viewport_scene();
		next.label
	};

	let state = Arc::clone(state);
	let tasks_inner = tasks.clone();
	tasks.push_tree(move |tree| {
		let msg = format!("Redid: {label}");
		push_console_log(tree, &state, "UNDO", &msg);
		update_header_and_status(tree, &state, Some(msg));
		rebuild_hierarchy(tree, &state);
		rebuild_inspector(tree, &state, &tasks_inner);
		sync_gizmo_from_selection(tree, &state);
		update_viewport_hud(tree, &state);
	});
}


pub fn reparent_viewport_to_pane(
	tree: &mut nimbus::core::UiTree,
	viewport_id: nimbus::core::ObjectID,
	target_pane_id: nimbus::core::ObjectID,
) {
	if let Some(old_parent) = tree.nodes.get(viewport_id).and_then(|n| n.parent) {
		if old_parent == target_pane_id {
			return;
		}
		if let Some(parent_node) = tree.nodes.get_mut(old_parent) {
			parent_node.children.retain(|&c| c != viewport_id);
		}
	}
	if let Some(vp_node) = tree.nodes.get_mut(viewport_id) {
		vp_node.parent = Some(target_pane_id);
	}
	if let Some(target_node) = tree.nodes.get_mut(target_pane_id)
		&& !target_node.children.contains(&viewport_id)
	{
		target_node.children.push(viewport_id);
	}
	tree.needs_layout = true;
	tree.needs_redraw = true;
}


pub fn open_scene_in_viewport_tab(state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue, scene_path: std::path::PathBuf) {
	let res = state.lock().unwrap().open_or_focus_scene(scene_path);
	let st = Arc::clone(state);
	let tk = tasks.clone();
	tasks.push_tree(move |tree| match res {
		Ok(msg) => {
			let pane_info = {
				let g = st.lock().unwrap();
				g.ids.and_then(|ids| {
					let tab = g.open_scenes.get(g.active_scene_tab)?;
					Some((
						ids.dock_area,
						ids.initial_scene_pane,
						ids.main_viewport,
						g.active_scene_tab,
						tab.dock_pane_id,
						tab.entry.title.clone(),
					))
				})
			};

			if let Some((dock_id, anchor_pane, viewport_id, tab_idx, existing_pane, title)) = pane_info {
				let target_pane = if let Some(pane_id) = existing_pane {
					pane_id
				} else {
					let pane_id = tree.insert_child(
						dock_id,
						nimbus::ext::dock::DockPane::builder()
							.title(title)
							.closable(true)
							.slot(nimbus::ext::dock::DockZone::Center)
							.padding(0.0)
							.build(),
					);
					if let Some(dock) = tree.get_widget_mut::<nimbus::ext::dock::DockArea>(dock_id)
						&& !dock.root.move_pane_to(pane_id, anchor_pane, nimbus::ext::dock::DockZone::Center)
					{
						dock.dock_pane(pane_id, nimbus::ext::dock::DockZone::Center);
					}
					if let Some(tab) = st.lock().unwrap().open_scenes.get_mut(tab_idx) {
						tab.dock_pane_id = Some(pane_id);
					}
					pane_id
				};

				reparent_viewport_to_pane(tree, viewport_id, target_pane);
				if let Some(dock) = tree.get_widget_mut::<nimbus::ext::dock::DockArea>(dock_id) {
					dock.activate_pane(target_pane);
				}
			}

			rebuild_hierarchy(tree, &st);
			rebuild_inspector(tree, &st, &tk);
			sync_gizmo_from_selection(tree, &st);
			update_header_and_status(tree, &st, Some(msg.clone()));
			update_viewport_hud(tree, &st);
			push_console_log(tree, &st, "VFS", &msg);
		}
		Err(err) => {
			Toast::builder()
				.title("Failed to Open Scene")
				.message(err.clone())
				.kind(ToastKind::Error)
				.show(tree);
			push_console_log(tree, &st, "ERR", &err);
		}
	});
}


pub fn activate_scene_pane_by_title(tree: &mut nimbus::core::UiTree, state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue, title: &str) {
	let target = {
		let mut g = state.lock().unwrap();
		let Some(ids) = g.ids else { return };
		let Some(idx) = g.open_scenes.iter().position(|t| t.entry.title == title) else {
			return;
		};
		let pane_id = g.open_scenes[idx].dock_pane_id;
		let switched = g.switch_to_scene_tab(idx);
		Some((ids.main_viewport, pane_id, switched))
	};

	if let Some((viewport_id, Some(pane_id), switched)) = target {
		reparent_viewport_to_pane(tree, viewport_id, pane_id);
		if switched {
			rebuild_hierarchy(tree, state);
			rebuild_inspector(tree, state, tasks);
			sync_gizmo_from_selection(tree, state);
			update_header_and_status(tree, state, None);
			update_viewport_hud(tree, state);
		}
	}
}


pub fn close_scene_pane_by_title(tree: &mut nimbus::core::UiTree, state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue, title: &str) -> bool {
	let remaining = {
		let mut g = state.lock().unwrap();
		let Some(ids) = g.ids else { return false };
		let Some(idx) = g.open_scenes.iter().position(|t| t.entry.title == title) else {
			return false;
		};
		if !g.close_scene_tab(idx) {
			return false;
		}
		let active_pane = g.open_scenes.get(g.active_scene_tab).and_then(|t| t.dock_pane_id);
		Some((ids.dock_area, ids.main_viewport, active_pane))
	};

	if let Some((dock_id, viewport_id, Some(active_pane))) = remaining {
		reparent_viewport_to_pane(tree, viewport_id, active_pane);
		if let Some(dock) = tree.get_widget_mut::<nimbus::ext::dock::DockArea>(dock_id) {
			dock.activate_pane(active_pane);
		}
		rebuild_hierarchy(tree, state);
		rebuild_inspector(tree, state, tasks);
		sync_gizmo_from_selection(tree, state);
		update_header_and_status(tree, state, None);
		update_viewport_hud(tree, state);
		return true;
	}
	false
}
