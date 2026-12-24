// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::sync::{Arc, Mutex};

use mochi::project::ProjectConfig;
use mochi::core::Binding;
use nimbus::core::{Anchor, ObjectID, TaskQueue, UiTree};
use nimbus::math::Color;
use nimbus::theme::{DColor, MonetRole};
use nimbus::ui::{Button, ButtonVariant, Edit, HBox, Text, VBox};

use super::state::clear_children;


/// An action as it is typed: its name and its bindings, with commas between them.
#[derive(Clone)]
struct Row {
	name: String,
	bindings: String,
}

impl Row {
	/// The bindings, or what is wrong with them.
	fn parse(&self) -> Result<Vec<Binding>, String> {
		self.bindings.split(',').map(str::trim).filter(|b| !b.is_empty()).map(str::parse).collect()
	}
}

/// The rows of the editor and what it changes.
#[derive(Clone)]
struct Editor {
	container: ObjectID,
	rows: Arc<Mutex<Vec<Row>>>,
	draft: Arc<Mutex<ProjectConfig>>,
	tasks: TaskQueue,
}

/// Editor of `input` for Project Settings.
pub(super) fn build_input_actions_section(tree: &mut UiTree, body: ObjectID, draft: &Arc<Mutex<ProjectConfig>>, tasks: &TaskQueue) {
	let rows = draft
		.lock()
		.unwrap()
		.input
		.0
		.iter()
		.map(|(name, bindings)| Row {
			name: name.clone(),
			bindings: bindings.iter().map(Binding::to_string).collect::<Vec<_>>().join(", "),
		})
		.collect();
	let container = tree.insert_child(body, VBox::builder().spacing(8.0).color(Color::TRANSPARENT).build());
	tree.set_anchor(container, Some(Anchor::TopFill));
	Editor {
		container,
		rows: Arc::new(Mutex::new(rows)),
		draft: Arc::clone(draft),
		tasks: tasks.clone(),
	}
	.rebuild(tree);
}

impl Editor {
	/// Changes the rows and writes the ones without mistakes to the draft.
	fn edit(&self, f: impl FnOnce(&mut Vec<Row>)) {
		let mut rows = self.rows.lock().unwrap();
		f(&mut rows);
		self.draft.lock().unwrap().input.0 = rows
			.iter()
			.filter(|row| !row.name.trim().is_empty())
			.filter_map(|row| Some((row.name.trim().to_owned(), row.parse().ok()?)))
			.collect();
	}

	/// As `edit`, for changes of the number of rows.
	fn restructure(&self, f: impl FnOnce(&mut Vec<Row>)) {
		self.edit(f);
		let this = self.clone();
		self.tasks.push_tree(move |tree| {
			this.rebuild(tree);
			tree.needs_layout = true;
			tree.needs_redraw = true;
		});
	}

	fn rebuild(&self, tree: &mut UiTree) {
		clear_children(tree, self.container);
		let rows = self.rows.lock().unwrap().clone();
		for (i, row) in rows.iter().enumerate() {
			self.build_row(tree, i, row);
		}

		let this = self.clone();
		let add = tree.insert_child(
			self.container,
			Button::builder()
				.text("+ Add Action")
				.variant(ButtonVariant::Outlined)
				.on_click(move || {
					this.restructure(|rows| {
						let name = (1..).map(|n| format!("action{n}")).find(|name| !rows.iter().any(|r| r.name == *name));
						rows.push(Row {
							name: name.unwrap_or_default(),
							bindings: String::new(),
						});
					});
				})
				.build(),
		);
		tree.set_anchor(add, Some(Anchor::TopFill));
	}

	fn build_row(&self, tree: &mut UiTree, i: usize, row: &Row) {
		let line = tree.insert_child(self.container, HBox::builder().spacing(8.0).color(Color::TRANSPARENT).build());
		tree.set_anchor(line, Some(Anchor::TopFill));
		let problem = tree.insert_child(
			self.container,
			Text::builder()
				.text(row.parse().err().unwrap_or_default())
				.font_size(11.5)
				.color(DColor::from(MonetRole::Error))
				.build(),
		);
		tree.set_anchor(problem, Some(Anchor::TopFill));

		let this = self.clone();
		let name = tree.insert_child(
			line,
			Edit::builder()
				.title("Action")
				.text(row.name.clone())
				.on_changed(move |text: String| this.edit(|rows| rows[i].name = text))
				.build(),
		);
		tree.set_anchor(name, Some(Anchor::Fill));

		let this = self.clone();
		let bindings = tree.insert_child(
			line,
			Edit::builder()
				.title("Space, Mouse Left, Pad South…")
				.text(row.bindings.clone())
				.on_changed(move |text: String| {
					let message = Row {
						name: String::new(),
						bindings: text.clone(),
					}
					.parse()
					.err()
					.unwrap_or_default();
					this.edit(|rows| rows[i].bindings = text);
					this.tasks.push_tree(move |tree| {
						if let Some(label) = tree.get_widget_mut::<Text>(problem) {
							label.text = message;
						}
						tree.needs_layout = true;
						tree.needs_redraw = true;
					});
				})
				.build(),
		);
		tree.set_anchor(bindings, Some(Anchor::Fill));

		let this = self.clone();
		tree.insert_child(
			line,
			Button::builder()
				.text("Delete")
				.variant(ButtonVariant::Outlined)
				.on_click(move || {
					this.restructure(|rows| {
						rows.remove(i);
					});
				})
				.build(),
		);
	}
}
