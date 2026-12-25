// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın
//! A large dialog with an index on the left, a page on the right and a row of buttons below.


use std::cell::Cell;
use std::sync::{Arc, Mutex};

use nimbus::core::{
	Anchor, BoxConstraints, ButtonState, Cursor, DrawCtx, EventCtx, EventResponse, InputEvent, LayoutCtx, ObjectID, TaskQueue, UiTree, Widget,
};
use nimbus::math::{Color, Rect, Vec2};
use nimbus::render2d::{Canvas2D, Font, RectShape, TextShape};
use nimbus::theme::{DColor, MonetRole};
use nimbus::ui::{Dialog, HBox, VBox, VBoxBuilder};


const SIDE: f32 = 176.0;
const ROW: f32 = 30.0;

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Entry {
	Heading(&'static str),
	Page(usize, String),
	/// A page about something that is not available.
	Dim(usize, String),
}

/// The list of pages.
pub(super) struct Index {
	entries: Vec<Entry>,
	pub selected: usize,
	hovered: Option<usize>,
	/// Where it was drawn.
	bounds: Cell<Rect<f32>>,
	on_select: Box<dyn Fn(usize)>,
}

impl Index {
	pub(super) fn new(entries: Vec<Entry>, selected: usize, on_select: impl Fn(usize) + 'static) -> Self {
		Self { entries, selected, hovered: None, bounds: Cell::new(Rect::ZERO), on_select: Box::new(on_select) }
	}

	pub(super) fn set_entries(&mut self, entries: Vec<Entry>) {
		self.entries = entries;
		self.hovered = None;
	}

	fn row(&self, i: usize) -> Rect<f32> {
		let bounds = self.bounds.get();
		Rect::new(bounds.x(), bounds.y() + i as f32 * ROW, bounds.width(), ROW)
	}

	fn page_at(&self, at: Vec2<f32>) -> Option<usize> {
		self.entries.iter().enumerate().find_map(|(i, entry)| match entry {
			Entry::Page(page, _) | Entry::Dim(page, _) if self.row(i).contains_point(at) => Some(*page),
			_ => None,
		})
	}
}

impl Widget for Index {
	fn layout(&mut self, _ctx: &mut LayoutCtx, constraints: BoxConstraints) -> Vec2<f32> {
		constraints.constrain(Vec2::new(SIDE, self.entries.len() as f32 * ROW))
	}

	fn draw(&self, ctx: &DrawCtx, canvas: &mut Canvas2D) {
		self.bounds.set(ctx.bounds);
		let (monet, radius) = (&ctx.theme.monet, ctx.theme.radius);
		for (i, entry) in self.entries.iter().enumerate() {
			let row = self.row(i);
			let (text, size, color) = match entry {
				Entry::Heading(text) => (*text, 11.5, monet[MonetRole::Primary]),
				Entry::Page(page, text) | Entry::Dim(page, text) => {
					let is_on = *page == self.selected;
					if is_on || self.hovered == Some(*page) {
						let role = if is_on { MonetRole::Primary } else { MonetRole::SurfaceContainerHighest };
						canvas.draw(RectShape::new(row, monet[role]).radius(radius.small));
					}
					let mut color = monet[if is_on { MonetRole::OnPrimary } else { MonetRole::OnSurface }];
					color.a *= if matches!(entry, Entry::Dim(..)) { 0.5 } else { 1.0 };
					(text.as_str(), 13.5, color)
				}
			};
			let font = Font::of(None, size);
			let y = row.center().y - font.measure_text(text).1 * 0.5;
			canvas.draw(TextShape::new(text, font, size, Vec2::new(row.x() + 10.0, y), color));
		}
	}

	fn cursor(&self) -> Cursor {
		if self.hovered.is_some() { Cursor::Pointer } else { Cursor::Default }
	}

	fn handle_event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResponse {
		let hovered = match event {
			InputEvent::PointerMoved { position } => self.page_at(*position),
			InputEvent::PointerLeft => None,
			InputEvent::PointerButton { state: ButtonState::Pressed, position, .. } => {
				if let Some(page) = self.page_at(*position) {
					self.selected = page;
					(self.on_select)(page);
					ctx.request_redraw();
				}
				return EventResponse::Handled;
			}
			_ => return EventResponse::Ignored,
		};
		if hovered != self.hovered {
			self.hovered = hovered;
			ctx.request_redraw();
		}
		EventResponse::Ignored
	}
}

#[derive(Clone)]
pub(super) struct Sheet {
	/// The row above the index and the page.
	pub top: ObjectID,
	/// The scrolling column on the left; put an [`Index`] in it.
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

/// A box a little apart from the dialog: the full color of a lower surface is too strong on it.
pub(super) fn soft_box() -> VBoxBuilder {
	VBox::builder().color(DColor::new_monet(MonetRole::SurfaceContainerLow, 0.5)).corner_radius(6.0)
}

/// A scrolling column for the settings of one page.
pub(super) fn insert_page(tree: &mut UiTree, parent: ObjectID) -> ObjectID {
	let page = tree.insert_child(parent, VBox::builder().spacing(12.0).padding(4.0).scrollable(true).color(Color::TRANSPARENT).build());
	tree.set_anchor(page, Some(Anchor::Fill));
	page
}
