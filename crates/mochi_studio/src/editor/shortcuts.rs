// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın
use std::sync::{Arc, Mutex};

use nimbus::core::{Anchor, ObjectID, TaskQueue, UiTree};
use nimbus::math::Color;
use nimbus::theme::{DColor, MonetRole};
use nimbus::ui::{Dialog, HBox, Text, VBox};

use super::actions::COMMANDS;


/// The list of every keyboard shortcut.
pub(super) fn open_shortcuts(tree: &mut UiTree, tasks: &TaskQueue) {
	let Some(&root_id) = tree.roots.first() else {
		return;
	};
	let slot: Arc<Mutex<Option<ObjectID>>> = Arc::new(Mutex::new(None));
	let (tasks, open) = (tasks.clone(), Arc::clone(&slot));
	let dialog = Dialog::builder()
		.title("Keyboard Shortcuts")
		.open(true)
		.closable(true)
		.close_on_backdrop(true)
		.width(760.0)
		.on_close(move || {
			if let Some(id) = open.lock().unwrap().take() {
				tasks.push_tree(move |tree| {
					tree.remove(id);
					tree.needs_layout = true;
				});
			}
		})
		.build();
	let dialog = tree.insert_overlay(root_id, dialog);
	*slot.lock().unwrap() = Some(dialog);
	let viewport = [
		("Orbit, pan", "Middle drag, Shift+Middle drag"),
		("Fly", "Right drag + W A S D Q E"),
		("Move, turn, scale", "W, E, R"),
		("Focus", "F"),
		("Add to the selection", "Shift+Click"),
		("What lies behind", "Click again"),
	];
	let commands = COMMANDS.iter().filter(|c| c.shortcut.len() > 1).map(|c| (c.title, c.shortcut));
	let rows: Vec<_> = commands.chain(viewport).collect();
	let columns = tree.insert_child(dialog, HBox::builder().spacing(28.0).color(Color::TRANSPARENT).build());
	tree.set_anchor(columns, Some(Anchor::TopFill));
	for half in rows.chunks(rows.len().div_ceil(2)) {
		let column = tree.insert_child(columns, VBox::builder().spacing(5.0).color(Color::TRANSPARENT).build());
		tree.set_anchor(column, Some(Anchor::Fill));
		for (title, keys) in half {
			let row = tree.insert_child(column, HBox::builder().color(Color::TRANSPARENT).build());
			tree.set_anchor(row, Some(Anchor::TopFill));
			let name = tree.insert_child(row, Text::builder().text(*title).font_size(12.5).build());
			tree.set_anchor(name, Some(Anchor::Fill));
			tree.insert_child(row, Text::builder().text(*keys).font_size(12.5).color(DColor::from(MonetRole::Primary)).build());
		}
	}
	tree.needs_layout = true;
	tree.needs_redraw = true;
}
