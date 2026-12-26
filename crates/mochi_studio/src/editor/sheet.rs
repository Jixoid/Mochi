// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın
//! A large dialog with an index on the left, a page on the right and a row of buttons below.


use std::sync::{Arc, Mutex};

use nimbus::core::{Anchor, ObjectID, TaskQueue, UiTree};
use nimbus::math::Color;
use nimbus::theme::{DColor, MonetRole};
use nimbus::ui::{Dialog, HBox, VBox, VBoxBuilder};


const SIDE: f32 = 176.0;

#[derive(Clone)]
pub(super) struct Sheet {
	/// The row above the index and the page.
	pub top: ObjectID,
	/// The scrolling column on the left; for a `PageList`.
	pub side: ObjectID,
	/// The space on the right.
	pub page: ObjectID,
	pub footer: ObjectID,
	/// Closes the dialog; `false` when it was closed already.
	pub close: Arc<dyn Fn() -> bool + Send + Sync>,
}

/// Opens the dialog; `on_close` runs when it is closed with its X.
pub(super) fn open_sheet(tree: &mut UiTree, tasks: &TaskQueue, title: &str, on_close: impl Fn() + Send + Sync + 'static) -> Option<Sheet> {
	let root = *tree.roots.first()?;
	let room = tree.bounds(root).size();
	let (width, height) = ((room.x - 32.0).min(880.0), (room.y - 32.0).min(640.0));
	let open: Arc<Mutex<Option<ObjectID>>> = Arc::default();
	let close: Arc<dyn Fn() -> bool + Send + Sync> = {
		let (open, tasks) = (Arc::clone(&open), tasks.clone());
		Arc::new(move || {
			let dialog = open.lock().unwrap().take();
			if let Some(id) = dialog {
				tasks.push_tree(move |tree| {
					tree.remove(id);
					tree.needs_layout = true;
					tree.needs_redraw = true;
				});
			}
			dialog.is_some()
		})
	};
	let closed = Arc::clone(&close);
	let dialog = Dialog::builder().title(title).open(true).closable(true).close_on_backdrop(false).size(width, height).spacing(10.0).padding(16.0);
	let dialog = dialog.on_close(move || {
		if closed() {
			on_close();
		}
	});
	let dialog = tree.insert_overlay(root, dialog.build());
	*open.lock().unwrap() = Some(dialog);

	let row = || HBox::builder().spacing(8.0).color(Color::TRANSPARENT);
	let body = VBox::builder().spacing(10.0).color(Color::TRANSPARENT).height(height - 32.0 - 42.0).build();
	let body = tree.insert_child(dialog, body);
	tree.set_anchor(body, Some(Anchor::TopFill));
	let top = tree.insert_child(body, row().build());
	tree.set_anchor(top, Some(Anchor::TopFill));
	let middle = tree.insert_child(body, row().spacing(14.0).build());
	tree.set_anchor(middle, Some(Anchor::Fill));
	let side = tree.insert_child(middle, soft_box().padding(6.0).width(SIDE + 12.0).scrollable(true).build());
	tree.set_anchor(side, Some(Anchor::LeftFill));
	let page = tree.insert_child(middle, VBox::builder().color(Color::TRANSPARENT).build());
	tree.set_anchor(page, Some(Anchor::Fill));
	let footer = tree.insert_child(body, row().build());
	tree.set_anchor(footer, Some(Anchor::BottomFill));
	tree.needs_layout = true;
	tree.needs_redraw = true;
	Some(Sheet { top, side, page, footer, close })
}

/// A box a little apart from the dialog.
pub(super) fn soft_box() -> VBoxBuilder {
	VBox::builder().color(soft_color()).corner_radius(6.0)
}

/// For `SurfaceContainerHigh`, the color of dialogs: the full color of a lower surface is too strong on it.
pub(super) fn soft_color() -> DColor {
	DColor::new_monet(MonetRole::SurfaceContainerLow, 0.5)
}

/// A scrolling column for the settings of one page.
pub(super) fn insert_page(tree: &mut UiTree, parent: ObjectID) -> ObjectID {
	let page = tree.insert_child(parent, VBox::builder().spacing(12.0).padding(4.0).scrollable(true).color(Color::TRANSPARENT).build());
	tree.set_anchor(page, Some(Anchor::Fill));
	page
}
