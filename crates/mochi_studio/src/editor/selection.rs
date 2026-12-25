// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın
//! What is done to the selected entities: one, or several picked in the hierarchy.


use std::sync::{Arc, Mutex};

use mochi_editor::scene_doc::{new_entity, reassign_ids, set_transform, transform};
use mochi_editor::{entity_at, holds_scene_settings, locate};
use mochi::ecs::{Component, LocalTransform, Name};
use mochi::math::{Transform, Vec3};
use mochi::reflect::Reflect;
use mochi_files::document::EntityDocument;
use nimbus::core::{TaskQueue, UiTree};
use nimbus::ext::inspector::{Prompt, open_prompt};
use nimbus::math::Vec2;
use nimbus::ui::{ContextMenu, PopupItem};

use super::actions::{self, shortcut_of};
use super::commands::{push_refresh, refuse};
use super::scene::NodeSource;
use super::state::EditorState;


impl EditorState {
	/// Hierarchy positions (scene entity first) of everything selected; what is inside another selected entity is
	/// left out.
	pub fn selected_paths(&self) -> Vec<Vec<usize>> {
		let Some(index) = self.selected_index else { return Vec::new() };
		let primary = [&[index], self.selected_positions()].concat();
		if !self.multi_selection.contains(&primary) {
			return vec![primary];
		}
		let all = &self.multi_selection;
		all.iter().filter(|p| !all.iter().any(|o| o != *p && p.starts_with(o))).cloned().collect()
	}

	pub fn select_paths(&mut self, paths: Vec<Vec<usize>>) {
		let Some(primary) = paths.last().cloned() else {
			self.selected_index = None;
			self.selected_child = None;
			self.multi_selection.clear();
			self.vp_ctrl.set_selection(Vec::new());
			return;
		};
		self.selected_index = primary.first().copied();
		self.selected_child = (primary.len() > 1).then(|| (primary[0], primary[1..].to_vec()));
		let roots: Vec<usize> = paths.iter().filter_map(|p| p.first().copied()).collect();
		self.multi_selection = if paths.len() > 1 { paths } else { Vec::new() };
		self.vp_ctrl.set_selection(roots);
	}

	/// Selects what was clicked at `at`: the first of `hits`, or on another click at the same place the next one.
	/// Returns what to tell the user.
	pub fn select_picked(&mut self, at: [f32; 2], hits: Vec<usize>, add: bool) -> String {
		let again = self.last_pick.take().is_some_and(|(p, old)| (p[0] - at[0]).hypot(p[1] - at[1]) < 4.0 && old == hits);
		let current = hits.iter().position(|&h| Some(h) == self.selected_index).filter(|_| again && !add);
		let hit = current.map_or(hits.first(), |i| hits.get((i + 1) % hits.len())).copied();
		self.last_pick = Some((at, hits));
		let mut paths = if add { self.selected_paths() } else { Vec::new() };
		if let Some(hit) = hit {
			match paths.iter().position(|p| *p == [hit]) {
				Some(i) => {
					paths.remove(i);
				}
				None => paths.push(vec![hit]),
			}
		}
		self.select_paths(paths);
		match (self.selected_paths().len(), self.selected_node()) {
			(0, _) | (_, None) => "Nothing selected".to_string(),
			(1, Some(node)) => format!("Selected: {}", node.entity.name().unwrap_or("Entity")),
			(n, _) => format!("{n} entities selected"),
		}
	}

	/// Places the last selected entity at `placed` in the scene; the others move, turn and scale with it.
	pub fn place_selection(&mut self, placed: Transform<f32>) -> Result<(), String> {
		let paths = self.selected_paths();
		let Some(last) = paths.last().and_then(|p| self.node_placement(p)) else { return Ok(()) };
		let old = last.0 * last.1;
		if old == placed {
			return Ok(());
		}
		let change = placed * old.inverse();
		let one = paths.len() == 1;
		let moved: Vec<(NodeSource, Transform<f32>)> = paths
			.iter()
			.filter_map(|p| self.node_placement(p))
			.map(|(parent, local, source)| (source, parent.inverse() * if one { placed } else { change * (parent * local) }))
			.collect();
		let mut kept = Vec::new();
		for (source, t) in moved {
			if let Some(value) = self.take_keys(&source, LocalTransform::NAME, LocalTransform(t).to_value())? {
				kept.push((source, value));
			}
		}
		if kept.is_empty() {
			return Ok(());
		}
		self.edit("Move Entity", Some(format!("gizmo:{paths:?}")), |tx| {
			kept.into_iter().try_for_each(|(source, value)| tx.set_node_component(&source, LocalTransform::NAME, value))
		})
	}

	fn select_ids(&mut self, ids: &[u64]) {
		// An entity's own children come first among its node's children only without a prefab, so go through the view.
		let mut paths = Vec::new();
		for &id in ids {
			if let Ok(found) = mochi_editor::find(self.scene.doc_mut(), &id.to_string()) {
				paths.push([vec![found.root], found.positions].concat());
			}
		}
		self.select_paths(paths);
	}

	pub fn selected_sources(&mut self) -> Vec<NodeSource> {
		let paths = self.selected_paths();
		paths.iter().filter_map(|p| self.scene.doc_mut().node_at(p[0], &p[1..])).map(|n| n.source).collect()
	}

	/// Document paths of the selected entities that belong to this scene.
	fn selected_own(&mut self) -> Vec<Vec<usize>> {
		let sources = self.selected_sources();
		sources.into_iter().filter_map(|s| if let NodeSource::Own(path) = s { Some(path) } else { None }).collect()
	}

	fn selected_ids(&mut self) -> Vec<u64> {
		let paths = self.selected_own();
		paths.iter().filter_map(|p| entity_at(&self.scene, p)?.id).collect()
	}

	/// Copies the selection, placed as in the scene.
	pub fn copy_selection(&mut self) -> usize {
		let mut copies = Vec::new();
		for path in self.selected_own() {
			let placed = self.document_world_transform(&path);
			if let Some(mut entity) = entity_at(&self.scene, &path).filter(|e| !holds_scene_settings(e)).cloned() {
				set_transform(&mut entity, &LocalTransform(placed));
				copies.push(entity);
			}
		}
		if !copies.is_empty() {
			self.entity_clipboard = copies;
		}
		self.entity_clipboard.len()
	}

	pub fn document_world_transform(&self, path: &[usize]) -> Transform<f32> {
		(1..=path.len())
			.filter_map(|n| entity_at(&self.scene, &path[..n]))
			.fold(Transform::default(), |parent, e| parent * transform(e).0)
	}

	pub fn paste_entities(&mut self, as_children: bool) -> Result<usize, String> {
		let mut copies = self.entity_clipboard.clone();
		if copies.is_empty() {
			return Err("Nothing copied yet".into());
		}
		copies.iter_mut().for_each(reassign_ids);
		let ids: Vec<u64> = copies.iter().filter_map(|e| e.id).collect();
		let parent = if as_children { Some(self.selected_own().pop().ok_or("Select the new parent first")?) } else { None };
		self.edit("Paste Entities", None, |tx| {
			copies.into_iter().try_for_each(|e| tx.insert_at_world(parent.as_deref(), e).map(|_| ()))
		})?;
		self.select_ids(&ids);
		Ok(ids.len())
	}

	pub fn delete_selection(&mut self) -> Result<usize, String> {
		let sources = self.selected_sources();
		let count = self.edit("Delete Entities", None, |tx| tx.remove_nodes(&sources))?;
		let left = self.scene.entities.len();
		let next = self.selected_index.filter(|_| left > 0).map(|i| vec![i.min(left - 1)]);
		self.select_paths(next.into_iter().collect());
		Ok(count)
	}

	pub fn duplicate_selection(&mut self) -> Result<usize, String> {
		let ids = self.selected_ids();
		let copies = self.edit("Duplicate Entities", None, |tx| {
			let copy = |id: &u64| tx_duplicate(tx, *id);
			ids.iter().map(copy).collect::<Result<Vec<u64>, String>>()
		})?;
		self.select_ids(&copies);
		Ok(copies.len())
	}

	pub fn group_selection(&mut self) -> Result<(), String> {
		let ids = self.selected_ids();
		let group = self.edit("Group Entities", None, |tx| tx.group(&ids, "Group"))?;
		self.select_ids(&[group]);
		Ok(())
	}

	/// Puts the selection under `parent`, or at the top of the scene.
	pub fn move_selection(&mut self, parent: Option<u64>) -> Result<(), String> {
		let ids = self.selected_ids();
		self.edit("Move in Hierarchy", None, |tx| tx.move_entities(&ids, parent))?;
		self.select_ids(&ids);
		Ok(())
	}

	/// The id of the document entity at a hierarchy position.
	pub fn id_at(&mut self, positions: &[usize]) -> Option<u64> {
		let (root, rest) = positions.split_first()?;
		match self.scene.doc_mut().node_at(*root, rest)?.source {
			NodeSource::Own(path) => entity_at(&self.scene, &path)?.id,
			_ => None,
		}
	}

	pub fn add_child_entity(&mut self) -> Result<(), String> {
		let parent = self.selected_own().pop().ok_or("Select the parent first")?;
		let mut child = new_entity("Entity", Vec3::ZERO, Vec::new());
		mochi_editor::ensure_ids(&mut child);
		let id = child.id;
		self.add_entity(Some(&parent), child)?;
		self.select_ids(&id.into_iter().collect::<Vec<_>>());
		Ok(())
	}
}

fn tx_duplicate(tx: &mut mochi_editor::Tx, id: u64) -> Result<u64, String> {
	let path = locate(tx.doc(), id).ok_or("The entity does not exist")?;
	tx.duplicate(&path)
}


/// Runs an edit command on the selection and shows what it did.
pub fn run(state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue, command: &str) {
	let many = |n: usize| if n == 1 { "1 entity".to_string() } else { format!("{n} entities") };
	let result = {
		let mut s = state.lock().unwrap();
		match command {
			"EditCut" => {
				s.copy_selection();
				s.delete_selection().map(|n| format!("Cut {}", many(n)))
			}
			"EditCopy" => Ok(format!("Copied {}", many(s.copy_selection()))),
			"EditPaste" => s.paste_entities(false).map(|n| format!("Pasted {}", many(n))),
			"EditPasteChild" => s.paste_entities(true).map(|n| format!("Pasted {}", many(n))),
			"EditDuplicateEntity" => s.duplicate_selection().map(|n| format!("Duplicated {}", many(n))),
			"EditDeleteEntity" => s.delete_selection().map(|n| format!("Deleted {}", many(n))),
			"EditGroup" => s.group_selection().map(|()| "Grouped the selection".to_string()),
			"EditUnparent" => s.move_selection(None).map(|()| "Moved to the top of the scene".to_string()),
			"CreateChild" => s.add_child_entity().map(|()| "Added a child entity".to_string()),
			"EditSelectAll" => {
				let all = (0..s.scene.entities.len()).map(|i| vec![i]).collect::<Vec<_>>();
				let n = all.len();
				s.select_paths(all);
				Ok(format!("Selected {}", many(n)))
			}
			"EditSavePrefab" => {
				let path = s.selected_own().pop().ok_or_else(|| "Select an entity of this scene first".to_string());
				path
					.and_then(|path| s.session.local_files().and_then(|()| s.edit("Save as Prefab", None, |tx| tx.save_as_prefab(&path))))
					.map(|rel| format!("Saved prefab {rel}; the entity is now an instance of it"))
			}
			_ => return,
		}
	};
	match result {
		Ok(msg) if command == "EditSavePrefab" => super::asset_browser::refresh_after(state, tasks, Ok(msg)),
		Ok(msg) => push_refresh(state, tasks, "ECS", msg),
		Err(e) => refuse(state, tasks, e),
	}
}

pub fn open_rename(tree: &mut UiTree, state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue) {
	let Some((source, name)) = ({
		let mut s = state.lock().unwrap();
		s.selected_node().map(|n| (n.source.clone(), n.entity.name().unwrap_or_default().to_string()))
	}) else {
		return;
	};
	let prompt = Prompt { title: "Rename Entity".into(), message: String::new(), input: Some(name), ok: "Rename".into() };
	let (state, tasks_ok) = (Arc::clone(state), tasks.clone());
	open_prompt(tree, prompt, move |name| {
		let result = state.lock().unwrap().set_node_component("Rename Entity", None, &source, Name::NAME, Name::new(name.clone()).to_value());
		match result {
			Ok(()) => push_refresh(&state, &tasks_ok, "ECS", format!("Renamed to {name}")),
			Err(e) => refuse(&state, &tasks_ok, e),
		}
	});
}

/// A drop in the hierarchy: `moved` and `parent` are tree item ids; `parent` is `root` for the scene itself.
pub fn drop_in_hierarchy(state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue, moved: &str, parent: &str) {
	let result = {
		let mut s = state.lock().unwrap();
		let moved = super::hierarchy::parse_item_id(moved);
		if let Some(moved) = moved.filter(|m| !s.selected_paths().contains(m)) {
			s.select_paths(vec![moved]);
		}
		match super::hierarchy::parse_item_id(parent) {
			None => s.move_selection(None),
			Some(path) => match s.id_at(&path) {
				Some(id) => s.move_selection(Some(id)),
				None => Err("Entities of a prefab take no children here; open the prefab".to_string()),
			},
		}
	};
	match result {
		Ok(()) => push_refresh(state, tasks, "ECS", "Moved in the hierarchy".to_string()),
		Err(e) => {
			// The tree already moved the item.
			push_refresh(state, tasks, "WARN", e);
		}
	}
}

pub fn menu_item(text: &str, id: &str) -> PopupItem {
	let shortcut = Some(shortcut_of(id).to_string()).filter(|s| !s.is_empty());
	PopupItem { text: text.to_string(), action: Some(id.to_string()), shortcut, ..Default::default() }
}

/// The right-click menu of the hierarchy and the viewport.
pub fn open_entity_menu(tree: &mut UiTree, state: &Arc<Mutex<EditorState>>, at: Vec2<f32>) {
	let (any, clip) = {
		let s = state.lock().unwrap();
		(s.selected_index.is_some(), !s.entity_clipboard.is_empty())
	};
	let on = |item: PopupItem, enabled: bool| if enabled { item } else { item.disabled() };
	let items = vec![
		menu_item("New Entity", "CreateEmpty"),
		on(menu_item("New Child Entity", "CreateChild"), any),
		PopupItem::separator(),
		on(menu_item("Cut", "EditCut"), any),
		on(menu_item("Copy", "EditCopy"), any),
		on(menu_item("Paste", "EditPaste"), clip),
		on(menu_item("Paste as Children", "EditPasteChild"), clip && any),
		on(menu_item("Duplicate", "EditDuplicateEntity"), any),
		PopupItem::separator(),
		on(menu_item("Add Component...", "EditAddComponent"), any),
		on(menu_item("Rename...", "EditRenameEntity"), any),
		on(menu_item("Group", "EditGroup"), any),
		on(menu_item("Move to the Top", "EditUnparent"), any),
		on(menu_item("Save as Prefab", "EditSavePrefab"), any),
		on(menu_item("Focus", "ViewFocusSelected"), any),
		PopupItem::separator(),
		on(menu_item("Delete", "EditDeleteEntity"), any),
	];
	let state = Arc::clone(state);
	ContextMenu::open(tree, at, items, move |id: String| actions::run(&state, &id));
}

pub type EntityClipboard = Vec<EntityDocument>;


#[cfg(test)]
mod tests {
	use mochi_files::document::Document;

	use super::*;

	fn state() -> EditorState {
		let entities = ["A", "B", "C"].map(|n| new_entity(n, Vec3::new(1.0, 0.0, 0.0), Vec::new())).to_vec();
		crate::editor::test_state(std::env::temp_dir(), Document { entities })
	}

	fn names(s: &EditorState) -> Vec<&str> {
		s.scene.entities.iter().filter_map(|e| e.name()).collect()
	}

	#[test]
	fn several_entities_are_edited_in_one_step() {
		let mut s = state();
		s.select_paths(vec![vec![0], vec![2]]);
		assert_eq!(s.duplicate_selection(), Ok(2));
		assert_eq!(names(&s), ["A", "B", "C", "A 2", "C 2"]);
		assert_eq!(s.selected_paths(), [[3], [4]]);
		s.group_selection().unwrap();
		assert_eq!(names(&s), ["A", "B", "C", "Group"]);
		assert_eq!(s.selected_paths(), [[3]]);
		assert_eq!(s.scene.entities[3].children.len(), 2);

		s.select_paths(vec![vec![3, 1]]);
		assert_eq!(s.copy_selection(), 1);
		s.select_paths(vec![vec![0]]);
		assert_eq!(s.paste_entities(true), Ok(1));
		assert_eq!(s.document_world_transform(&[0, 0]).translation.x, 1.0);

		s.select_paths(vec![vec![0], vec![0, 0], vec![1]]);
		assert_eq!(s.delete_selection(), Ok(2), "a child goes with its parent");
		assert_eq!(names(&s), ["C", "Group"]);
	}
}
