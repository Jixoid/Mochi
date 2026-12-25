// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


//! The open scene as the panels see it, and every change to it. Edits apply to Studio's copy at once and go to the
//! host; what others change comes back through [`drain_host_events`].


use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

use mochi::math::Transform;
use mochi::reflect::Value;
use mochi_editor::scene_doc::transform;
use mochi_editor::{DocChange, Tx, find, holds_scene_settings, node_ref, registry};
use mochi_files::document::EntityDocument;
use mochi_server::{HostMsg, Received};
use nimbus::core::{TaskQueue, UiTree};

use super::commands::refresh_scene_ui;
use super::console::push_console_log;
use super::state::EditorState;
use super::viewport::update_header_and_status;

pub use mochi_editor::{Node, NodeSource, entity_at};


impl EditorState {
	/// The hierarchy of the open scene.
	pub fn view(&mut self) -> Vec<Node> {
		self.scene.doc_mut().view()
	}

	/// The hierarchy below one scene entity.
	pub fn root_view(&mut self, index: usize) -> Option<Node> {
		self.scene.doc_mut().root_view(index)
	}

	/// Hierarchy positions of the selection below its scene entity (empty when the scene entity itself is selected).
	pub fn selected_positions(&self) -> &[usize] {
		match (&self.selected_child, self.selected_index) {
			(Some((root, positions)), Some(index)) if *root == index => positions,
			_ => &[],
		}
	}

	pub fn selected_node(&mut self) -> Option<Node> {
		let index = self.selected_index?;
		let positions = self.selected_positions().to_vec();
		self.scene.doc_mut().node_at(index, &positions)
	}

	/// The reference of the selection, which survives entities moving around.
	pub fn selected_ref(&mut self) -> Option<String> {
		let node = self.selected_node()?;
		node_ref(&self.scene, &node.source)
	}

	/// Selects what `reference` names; when it is gone, the entity now at the selected index.
	fn reselect(&mut self, reference: Option<String>) {
		match reference.and_then(|r| find(self.scene.doc_mut(), &r).ok()) {
			Some(found) => self.select_paths(vec![[vec![found.root], found.positions].concat()]),
			None => {
				let len = self.scene.entities.len();
				let next = self.selected_index.filter(|_| len > 0).map(|i| vec![i.min(len - 1)]);
				self.select_paths(next.into_iter().collect());
			}
		}
	}

	/// The saved value of a node's component, with what its prefab gives it.
	pub fn node_component(&mut self, source: &NodeSource, name: &str) -> Option<Value> {
		self.scene.doc_mut().node_component(source, name)
	}

	/// The placement of the parent of the node at a hierarchy position, its own local one, and where it is stored.
	pub fn node_placement(&mut self, path: &[usize]) -> Option<(Transform<f32>, Transform<f32>, NodeSource)> {
		let (&root, rest) = path.split_first()?;
		let posing = self.posing.as_ref().filter(|_| self.posing_here().is_some());
		let shown = |path: &[usize], own: Transform<f32>| posing.map_or(own, |p| p.transform(path, own));
		let mut node = &self.scene.doc_mut().root_view(root)?;
		let mut parent = Transform::default();
		for (depth, &i) in rest.iter().enumerate() {
			parent = parent * shown(&path[..=depth], transform(&node.entity).0);
			node = node.children.get(i)?;
		}
		Some((parent, shown(path, transform(&node.entity).0), node.source.clone()))
	}

	pub fn ensure_editable(&self) -> Result<(), String> {
		if self.is_playing {
			return Err("The scene is playing; stop it before editing".into());
		}
		if !self.has_scene() {
			return Err("Open a scene first".into());
		}
		Ok(())
	}

	/// Changes the open scene. Edits with the same `merge` key in a short while share one undo step.
	pub fn edit<R>(&mut self, label: &str, merge: Option<String>, f: impl FnOnce(&mut Tx) -> Result<R, String>) -> Result<R, String> {
		self.ensure_editable()?;
		self.active_asset = None;
		let selected = self.selected_ref();
		let (result, changes) = self.scene.edit(self.session.link(), label, merge, f)?;
		self.show_changes(&changes, selected);
		Ok(result)
	}

	/// Shows changes of the open scene in the viewport, keeping the selection on the same entity.
	pub fn show_changes(&mut self, changes: &[DocChange], selected: Option<String>) {
		let len = self.scene.entities.len();
		let structural: Vec<&DocChange> = changes
			.iter()
			.filter(|c| matches!(c, DocChange::RootInserted(_) | DocChange::RootRemoved(_) | DocChange::Reloaded))
			.collect();
		let mut respawn = BTreeSet::new();
		match structural.as_slice() {
			[] => {}
			[DocChange::RootInserted(i)] if *i + 1 == len => self.vp_ctrl.add_entity(self.scene.entities[*i].clone()),
			[DocChange::RootRemoved(i)] => self.vp_ctrl.remove_entity(*i),
			_ => {
				self.reload_viewport_scene();
				self.reselect(selected);
				self.refresh_posing();
				return;
			}
		}
		for change in changes {
			match change {
				DocChange::RootChanged(root) => {
					respawn.insert(*root);
				}
				DocChange::ComponentSet { root, component } => {
					let Some(info) = registry().get(component) else { continue };
					let Some(entity) = self.scene.entities.get(*root) else { continue };
					match entity.component(component) {
						Some(value) => match info.complete(value) {
							Ok(full) => self.vp_ctrl.set_component(*root, info.name(), full),
							Err(_) => {
								respawn.insert(*root);
							}
						},
						None => self.vp_ctrl.remove_component(*root, info.name()),
					}
				}
				_ => {}
			}
		}
		for root in respawn {
			self.respawn(Some(root));
		}
		if !structural.is_empty() {
			self.reselect(selected);
		}
		self.refresh_posing();
	}

	/// Spawns a scene entity again in the viewport.
	pub fn respawn(&self, index: Option<usize>) {
		if let Some(index) = index
			&& let Some(entity) = self.scene.entities.get(index)
		{
			self.vp_ctrl.replace_entity(index, entity.clone());
		}
	}

	/// Spawns again every scene entity that uses the prefab at `path`, which changed on disk.
	pub fn respawn_instances_of(&mut self, path: &str) {
		self.scene.doc_mut().forget_prefab(path);
		for root in self.scene.doc_mut().roots_using_prefab(path) {
			self.respawn(Some(root));
		}
	}

	/// Adds `entity` at the end of the scene, or of the children of the document entity at `parent`. Returns its
	/// document path.
	pub fn add_entity(&mut self, parent: Option<&[usize]>, entity: EntityDocument) -> Result<Vec<usize>, String> {
		let settings = holds_scene_settings(&entity);
		if settings && (parent.is_some() || self.editing_prefab() || self.scene.entities.iter().any(holds_scene_settings)) {
			return Err("Scene settings live on the scene's single Environment entity".into());
		}
		let label = if parent.is_some() { "Add Child Entity" } else { "Add Entity" };
		self.edit(label, None, |tx| tx.insert_entity(parent, entity))
	}

	/// Removes a scene entity, a child entity, or a prefab entity from its instance. Returns the removed entity's name.
	pub fn remove_entity(&mut self, source: &NodeSource) -> Result<String, String> {
		self.edit("Delete Entity", None, |tx| tx.remove_node(source))
	}

	/// Sets a node's component to its full value.
	pub fn set_node_component(
		&mut self,
		label: &str,
		merge: Option<String>,
		source: &NodeSource,
		name: &str,
		full: Value,
	) -> Result<(), String> {
		let Some(full) = self.take_keys(source, name, full)? else { return Ok(()) };
		self.edit(label, merge, |tx| tx.set_node_component(source, name, full))
	}

	/// Writes the open scene to its file (on the host).
	pub fn save_scene_file(&mut self) -> Result<String, String> {
		if !self.has_scene() {
			return Err("No scene is open".into());
		}
		self.session.save(self.scene.key())?;
		Ok(format!("Saved: {}", self.entry.display_path))
	}

	pub fn step_history(&mut self, redo: bool) {
		if self.has_scene() {
			self.session.undo(self.scene.key(), redo);
		}
	}
}


/// Takes in what the host sent: others' edits, undo results, locks and people, file changes.
pub fn drain_host_events(tree: &mut UiTree, state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue) {
	let mut logs: Vec<(&'static str, String)> = Vec::new();
	let mut refresh = false;
	let mut header = false;
	{
		let mut guard = state.lock().unwrap();
		let messages = guard.session.inbox().take();
		let me = guard.session.link().actor().session;
		for msg in messages {
			match &msg {
				HostMsg::Notice { text } => {
					logs.push(("WARN", text.clone()));
					continue;
				}
				HostMsg::FilesChanged { .. } => {
					if guard.session.is_remote() {
						guard.session.refresh_mirror();
					}
					continue;
				}
				_ => {}
			}
			let selected = guard.selected_ref();
			match guard.scene.receive(&msg) {
				Received::Changes(changes) => {
					if let HostMsg::Changed { actor, label, .. } = &msg {
						match actor.session == me {
							true => logs.push(("UNDO", label.clone())),
							false => logs.push(("EDIT", format!("{}: {label}", actor.label()))),
						}
					}
					guard.show_changes(&changes, selected);
					refresh = true;
				}
				Received::People | Received::Saved => header = true,
				Received::Resync(why) => {
					logs.push(("WARN", format!("Reloading the scene from the host ({why})")));
					match guard.session.open_scene(&guard.scene.key().path.clone()) {
						Ok(scene) => {
							guard.scene = scene;
							guard.reload_viewport_scene();
							guard.reselect(selected);
							refresh = true;
						}
						Err(e) => logs.push(("ERR", e)),
					}
				}
				Received::Failed(e) => logs.push(("ERR", e)),
				Received::Nothing => {
					if let HostMsg::Reply { result: Err(e), .. } = &msg {
						logs.push(("WARN", e.clone()));
					}
					let others = guard.open_scenes.iter_mut().filter_map(|t| t.scene.as_mut());
					for scene in others {
						if let Received::Resync(_) = scene.receive(&msg) {
							logs.push(("WARN", format!("{} is out of step; reopen it", scene.key().path)));
						}
					}
				}
			}
		}
	}
	let last = logs.last().map(|(_, m)| m.clone());
	for (level, msg) in &logs {
		push_console_log(tree, state, level, msg);
	}
	if refresh {
		refresh_scene_ui(tree, state, tasks, None);
		update_header_and_status(tree, state, last);
	} else if header || last.is_some() {
		update_header_and_status(tree, state, last);
	}
}


#[cfg(test)]
mod tests {
	use super::*;
	use mochi::math::Vec3;
	use mochi_editor::scene_doc::new_entity;
	use mochi_files::document::Document;

	fn state_with(names: &[&str]) -> EditorState {
		let scene = Document {
			entities: names.iter().map(|n| new_entity(*n, Vec3::ZERO, Vec::new())).collect(),
		};
		crate::editor::test_state(std::env::temp_dir(), scene)
	}

	/// Takes in what the host sent until `done` holds.
	fn settle(state: &mut EditorState, done: impl Fn(&EditorState) -> bool) {
		for _ in 0..100 {
			for msg in state.session.inbox().take() {
				let selected = state.selected_ref();
				if let Received::Changes(changes) = state.scene.receive(&msg) {
					state.show_changes(&changes, selected);
				}
			}
			if done(state) {
				return;
			}
			std::thread::sleep(std::time::Duration::from_millis(10));
		}
		panic!("the host did not answer");
	}

	#[test]
	fn removing_an_earlier_entity_keeps_the_selection() {
		let mut state = state_with(&["A", "B", "C"]);
		state.selected_index = Some(2);
		state.remove_entity(&NodeSource::Own(vec![0])).unwrap();
		assert_eq!(state.selected_index, Some(1));
		assert_eq!(state.scene.entities[1].name(), Some("C"));
	}

	#[test]
	fn edits_go_through_the_host_and_undo_comes_back() {
		let mut state = state_with(&["Root"]);
		let path = state.add_entity(Some(&[0]), new_entity("Kid", Vec3::ZERO, Vec::new())).unwrap();
		assert_eq!(path, [0, 0]);
		assert!(state.scene.dirty());
		state.step_history(false);
		settle(&mut state, |s| s.scene.entities[0].children.is_empty());
		state.step_history(true);
		settle(&mut state, |s| s.scene.entities[0].children.len() == 1);
		state.save_scene_file().unwrap();
		settle(&mut state, |s| !s.scene.dirty());
		let saved = std::fs::read_to_string(&state.entry.scene_path).unwrap();
		assert!(saved.contains("Kid"));
	}

	#[test]
	fn edits_are_refused_while_playing() {
		let mut state = state_with(&["A"]);
		state.is_playing = true;
		assert!(state.add_entity(None, new_entity("B", Vec3::ZERO, Vec::new())).is_err());
	}
}
