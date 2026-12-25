// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


//! "Go to Anything": every command, project file and entity, found by typing a part of the name.


use std::sync::{Arc, Mutex};

use mochi_nimbus::AssetKind;
use nimbus::core::{TaskQueue, UiTree};
use nimbus::ext::inspector::{PickerItem, SearchPicker};

use super::actions::{self, COMMANDS};
use super::state::EditorState;


pub fn open_palette(tree: &mut UiTree, state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue) {
	let mut items = Vec::new();
	let mut add = |id: String, title: &str, category: &str, note: &str| {
		items.push(PickerItem { id, title: title.to_string(), category: category.to_string(), about: String::new(), note: note.to_string() });
	};
	for c in COMMANDS.iter().filter(|c| c.id != "CommandPalette") {
		add(format!("run:{}", c.id), c.title, "Command", if c.shortcut.is_empty() { "Command" } else { c.shortcut });
	}
	{
		let mut s = state.lock().unwrap();
		for (i, node) in s.view().iter().enumerate() {
			add(format!("entity:{i}"), &super::state::entity_display_name(&node.entity, i), "Entity", "Entity");
		}
		let dir = s.entry.project_dir.clone();
		for file in super::asset_browser::scan_project_assets(&dir, None, "") {
			let rel = file.vfs_uri.trim_start_matches("res://");
			add(format!("file:{rel}"), rel, "File", AssetKind::from_path(rel).badge());
		}
	}
	let (state, tasks) = (Arc::clone(state), tasks.clone());
	SearchPicker::new(items, move |id| choose(&state, &tasks, id)).hint("Type a command, file or entity...").open(tree);
}

fn choose(state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue, id: &str) {
	let Some((kind, what)) = id.split_once(':') else { return };
	match kind {
		"run" => actions::run(state, what),
		"file" => super::files::open_file(state, tasks, what),
		_ => {
			let Ok(index) = what.parse::<usize>() else { return };
			let (state, own) = (Arc::clone(state), tasks.clone());
			tasks.push_tree(move |tree| {
				state.lock().unwrap().select_paths(vec![vec![index]]);
				super::commands::refresh_scene_ui(tree, &state, &own, None);
				super::viewport::focus_selected_entity(tree, &state);
			});
		}
	}
}
