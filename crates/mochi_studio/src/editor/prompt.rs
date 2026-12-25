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
use nimbus::ui::{Button, ButtonVariant, Dialog, Edit, HBox, Spacer, Text, VBox};

use super::actions::COMMANDS;


pub struct Prompt {
	pub title: String,
	/// Text above the buttons.
	pub message: String,
	/// The initial text of the input field; `None` for a question without one.
	pub input: Option<String>,
	pub ok: &'static str,
}

/// Asks for a text or for a yes; `on_ok` gets the text (empty without an input field).
pub fn open_prompt(tree: &mut UiTree, tasks: &TaskQueue, prompt: Prompt, on_ok: impl Fn(String) + Send + Sync + 'static) {
	let Some(&root_id) = tree.roots.first() else {
		return;
	};
	let dialog_slot: Arc<Mutex<Option<ObjectID>>> = Arc::new(Mutex::new(None));
	let close = {
		let (tasks, slot) = (tasks.clone(), Arc::clone(&dialog_slot));
		Arc::new(move || {
			let open = slot.lock().unwrap().take();
			if let Some(id) = open {
				tasks.push_tree(move |tree| {
					tree.remove(id);
					tree.needs_layout = true;
					tree.needs_redraw = true;
				});
			}
			open.is_some()
		})
	};
	let on_close = Arc::clone(&close);
	let dlg_id = tree.insert_overlay(
		root_id,
		Dialog::builder()
			.title(prompt.title)
			.open(true)
			.closable(true)
			.close_on_backdrop(true)
			.width(460.0)
			.spacing(12.0)
			.padding(18.0)
			.on_close(move || {
				on_close();
			})
			.build(),
	);
	*dialog_slot.lock().unwrap() = Some(dlg_id);

	let body = tree.insert_child(dlg_id, VBox::builder().spacing(12.0).color(Color::TRANSPARENT).build());
	tree.set_anchor(body, Some(Anchor::TopFill));
	for line in prompt.message.lines() {
		tree.insert_child(body, Text::builder().text(line).font_size(12.5).color(DColor::from(MonetRole::OnSurfaceVariant)).build());
	}
	let text = Arc::new(Mutex::new(prompt.input.clone().unwrap_or_default()));
	let accept = {
		let (text, close) = (Arc::clone(&text), Arc::clone(&close));
		Arc::new(move || {
			if close() {
				on_ok(text.lock().unwrap().trim().to_string());
			}
		})
	};
	let mut focus = None;
	if let Some(input) = prompt.input {
		let on_enter = Arc::clone(&accept);
		let mut edit = Edit::builder()
			.text(input)
			.on_changed(move |new: String| *text.lock().unwrap() = new)
			.on_enter(move || on_enter())
			.build();
		edit.editor.select_all();
		let edit = tree.insert_child(body, edit);
		tree.set_anchor(edit, Some(Anchor::TopFill));
		focus = Some(edit);
	}

	let actions = tree.insert_child(body, HBox::builder().spacing(8.0).color(Color::TRANSPARENT).build());
	tree.set_anchor(actions, Some(Anchor::TopFill));
	let spacer = tree.insert_child(actions, Spacer::default());
	tree.set_anchor(spacer, Some(Anchor::Fill));
	tree.insert_child(
		actions,
		Button::builder()
			.text("Cancel")
			.variant(ButtonVariant::Outlined)
			.on_click(move || {
				close();
			})
			.build(),
	);
	let ok = tree.insert_child(actions, Button::builder().text(prompt.ok).on_click(move || accept()).build());
	tree.set_focus(Some(focus.unwrap_or(ok)));
	tree.needs_layout = true;
	tree.needs_redraw = true;
}

/// The list of every keyboard shortcut.
pub fn open_shortcuts(tree: &mut UiTree, tasks: &TaskQueue) {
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
