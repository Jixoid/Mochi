// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use mochi_files::document::Document;
use mochi_files::import::{move_asset, rename_references};
use nimbus::core::{Anchor, ObjectID, TaskQueue, UiTree};
use nimbus::math::Color;
use nimbus::ui::{Button, ButtonVariant, Dialog, Edit, HBox, Spacer, VBox};

use super::state::EditorState;


/// Asks for a new path for the project file or folder `rel` and moves it (see [`EditorState::move_project_file`]).
pub fn open_move_dialog(tree: &mut UiTree, state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue, rel: String) {
	let Some(&root_id) = tree.roots.first() else {
		return;
	};
	let dialog_slot: Arc<Mutex<Option<ObjectID>>> = Arc::new(Mutex::new(None));
	let close = {
		let tasks = tasks.clone();
		let slot = Arc::clone(&dialog_slot);
		Arc::new(move || {
			if let Some(id) = slot.lock().unwrap().take() {
				tasks.push_tree(move |tree| {
					tree.remove(id);
					tree.needs_layout = true;
					tree.needs_redraw = true;
				});
			}
		})
	};
	let dlg = {
		let on_close = Arc::clone(&close);
		Dialog::builder()
			.title("Move or Rename")
			.open(true)
			.closable(true)
			.close_on_backdrop(true)
			.width(520.0)
			.spacing(12.0)
			.padding(18.0)
			.on_close(move || on_close())
			.build()
	};
	let dlg_id = tree.insert_overlay(root_id, dlg);
	*dialog_slot.lock().unwrap() = Some(dlg_id);

	let body = tree.insert_child(dlg_id, VBox::builder().spacing(12.0).color(Color::TRANSPARENT).build());
	tree.set_anchor(body, Some(Anchor::TopFill));
	let target = Arc::new(Mutex::new(rel.clone()));
	{
		let target = Arc::clone(&target);
		let edit = tree.insert_child(
			body,
			Edit::builder()
				.title(format!("New path for {rel} (references in the project are updated)"))
				.text(rel.clone())
				.on_changed(move |text: String| *target.lock().unwrap() = text)
				.build(),
		);
		tree.set_anchor(edit, Some(Anchor::TopFill));
	}

	let actions = tree.insert_child(body, HBox::builder().spacing(8.0).color(Color::TRANSPARENT).build());
	tree.set_anchor(actions, Some(Anchor::TopFill));
	let spacer = tree.insert_child(actions, Spacer::default());
	tree.set_anchor(spacer, Some(Anchor::Fill));
	{
		let on_cancel = Arc::clone(&close);
		tree.insert_child(
			actions,
			Button::builder()
				.text("Cancel")
				.variant(ButtonVariant::Outlined)
				.on_click(move || on_cancel())
				.build(),
		);
	}
	{
		let (state, tasks) = (Arc::clone(state), tasks.clone());
		tree.insert_child(
			actions,
			Button::builder()
				.text("Move")
				.on_click(move || {
					let to = target.lock().unwrap().trim().to_string();
					let result = state.lock().unwrap().move_project_file(&rel, &to);
					close();
					super::asset_browser::refresh_after(&state, &tasks, result);
				})
				.build(),
		);
	}
	tree.needs_layout = true;
	tree.needs_redraw = true;
}


impl EditorState {
	/// Moves a project file or folder, rewrites references to it in the project and in the scenes open in the editor,
	/// and follows open scenes that moved.
	pub fn move_project_file(&mut self, from: &str, to: &str) -> Result<String, String> {
		self.session.local_files()?;
		let project_dir = self.entry.project_dir.clone();
		self.sync_active_tab_from_live();
		if let Some(tab) = self.open_scenes.iter().find(|t| moved_path(&project_dir, &t.entry.scene_path, from, to).is_some()) {
			return Err(format!("{} is open; close it before moving it", tab.entry.display_path));
		}
		let report = move_asset(&project_dir, from, to)?;
		let rewrite = |tx: &mut mochi_editor::Tx| -> Result<(), String> {
			let Some(text) = rename_references(&tx.doc().to_text(), from, to) else { return Ok(()) };
			let moved = Document::from_text(&text).map_err(|e| e.to_string())?;
			for (before, after) in tx.doc().entities.clone().iter().zip(moved.entities) {
				if *before != after {
					tx.replace_entity(after)?;
				}
			}
			Ok(())
		};
		self.edit(&format!("Move {from}"), None, rewrite)?;
		let link = self.session.link();
		for scene in self.open_scenes.iter_mut().filter_map(|t| t.scene.as_mut()) {
			scene.edit(link, &format!("Move {from}"), None, rewrite)?;
		}
		self.reload_viewport_scene();
		Ok(format!("Moved {from} to {to}; updated {} file(s)", report.updated.len()))
	}
}

/// Where `path` is after moving `from` to `to` (both relative to `project_dir`), if it moved.
fn moved_path(project_dir: &Path, path: &Path, from: &str, to: &str) -> Option<PathBuf> {
	let rel = path.strip_prefix(project_dir).ok()?.to_string_lossy().replace('\\', "/");
	let rest = if rel == from { "" } else { rel.strip_prefix(&format!("{from}/"))? };
	Some(project_dir.join(if rest.is_empty() { to.to_string() } else { format!("{to}/{rest}") }))
}
