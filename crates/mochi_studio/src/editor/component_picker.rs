// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın
//! The window that offers components to add, by category.


use std::cell::Cell;

use nimbus::core::{
	BoxConstraints, ButtonState, DrawCtx, EventCtx, EventResponse, ImeInputType, ImeState, InputEvent, LayoutCtx, TaskQueue, UiTree, Widget,
};
use nimbus::math::{Color, Rect, Vec2};
use nimbus::render2d::{Canvas2D, Font, RectShape, TextShape};
use nimbus::theme::MonetRole;
use nimbus::ui::{LineStyle, TextEdit, TextEditor};

use super::inspector::reflect_ui::{registry, title_case};


const SIZE: Vec2<f32> = Vec2::new(620.0, 470.0);
const HEAD: f32 = 46.0;
const FOOT: f32 = 62.0;
const SIDE: f32 = 160.0;
const ROW: f32 = 26.0;
const ALL: &str = "All";
const SCENE: &str = "Scene Settings";
/// Categories in the order they are listed; others follow by name, and the settings of the scene come last.
const ORDER: [&str; 9] = ["Rendering", "Lights", "2D", "Physics", "Animation", "Audio", "Navigation", "Scripting", "General"];

struct Item {
	name: &'static str,
	title: String,
	category: &'static str,
	about: String,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Row {
	Heading(&'static str),
	Item(usize),
}

pub struct ComponentPicker {
	items: Vec<Item>,
	categories: Vec<&'static str>,
	category: usize,
	rows: Vec<Row>,
	/// The chosen row.
	current: usize,
	scroll: f32,
	hovered: Option<Vec2<f32>>,
	editor: TextEditor,
	scroll_x: Cell<f32>,
	card: Rect<f32>,
	on_choose: Box<dyn Fn(&'static str)>,
	tasks: TaskQueue,
}

/// Offers the components `names`; `on_choose` gets the one to add.
pub fn open_component_picker(tree: &mut UiTree, tasks: &TaskQueue, names: &[&'static str], on_choose: impl Fn(&'static str) + 'static) {
	let mut picker = ComponentPicker::new(names, tasks, on_choose);
	picker.list();
	let id = tree.insert_root(picker);
	tree.set_focus(Some(id));
	tree.needs_layout = true;
	tree.needs_redraw = true;
}

/// The first paragraph of a doc comment as plain text: `[`Sprite`](path)` becomes `Sprite`.
fn plain(doc: &str) -> String {
	let paragraph = doc.split("\n\n").next().unwrap_or_default();
	let mut out = String::with_capacity(paragraph.len());
	let mut chars = paragraph.chars().peekable();
	while let Some(c) = chars.next() {
		match c {
			'`' | '[' => {}
			']' if chars.peek() == Some(&'(') => while chars.next().is_some_and(|c| c != ')') {},
			']' => {}
			'\n' => out.push(' '),
			_ => out.push(c),
		}
	}
	out.split_whitespace().collect::<Vec<_>>().join(" ")
}

impl ComponentPicker {
	fn new(names: &[&'static str], tasks: &TaskQueue, on_choose: impl Fn(&'static str) + 'static) -> Self {
		let mut items: Vec<Item> = registry()
			.iter()
			.filter(|info| names.contains(&info.name()))
			.map(|info| Item {
				name: info.name(),
				title: title_case(info.name()),
				category: if info.is_scene_setting() { SCENE } else { info.category() },
				about: plain(info.about()),
			})
			.collect();
		let place = |category: &str| match ORDER.iter().position(|c| *c == category) {
			Some(i) => i,
			None if category == SCENE => usize::MAX,
			None => ORDER.len(),
		};
		items.sort_by(|a, b| (place(a.category), a.category, &a.title).cmp(&(place(b.category), b.category, &b.title)));
		let mut categories = vec![ALL];
		categories.extend(items.iter().map(|item| item.category));
		categories.dedup();
		Self {
			items,
			categories,
			category: 0,
			rows: Vec::new(),
			current: 0,
			scroll: 0.0,
			hovered: None,
			editor: TextEditor::new(""),
			scroll_x: Cell::new(0.0),
			card: Rect::ZERO,
			on_choose: Box::new(on_choose),
			tasks: tasks.clone(),
		}
	}

	/// Lists what fits the search text, in all categories, or the chosen category.
	fn list(&mut self) {
		let words = self.editor.text().to_lowercase();
		let words: Vec<&str> = words.split_whitespace().collect();
		let category = self.categories[self.category];
		self.rows.clear();
		if words.is_empty() {
			let mut last = "";
			for (i, item) in self.items.iter().enumerate().filter(|(_, item)| category == ALL || item.category == category) {
				if category == ALL && item.category != last {
					self.rows.push(Row::Heading(item.category));
					last = item.category;
				}
				self.rows.push(Row::Item(i));
			}
		} else {
			let rank = |item: &Item| {
				let (title, name) = (item.title.to_lowercase(), item.name.to_lowercase());
				let in_name = words.iter().all(|w| title.contains(w) || name.contains(w));
				let about = item.about.to_lowercase();
				let in_all = in_name || words.iter().all(|w| title.contains(w) || about.contains(w) || item.category.to_lowercase().contains(w));
				in_all.then_some(if title.starts_with(words[0]) { 0 } else { 2 - usize::from(in_name) })
			};
			let mut found: Vec<(usize, usize)> = self.items.iter().enumerate().filter_map(|(i, item)| Some((rank(item)?, i))).collect();
			found.sort_unstable();
			self.rows.extend(found.into_iter().map(|(_, i)| Row::Item(i)));
		}
		self.current = self.rows.iter().position(|r| matches!(r, Row::Item(_))).unwrap_or(0);
		self.scroll = 0.0;
	}

	fn is_searching(&self) -> bool {
		!self.editor.text().trim().is_empty()
	}

	fn field(&self) -> Rect<f32> {
		Rect::new(self.card.x() + 16.0, self.card.y() + 4.0, self.card.width() - 32.0, HEAD - 4.0)
	}

	fn side(&self) -> f32 {
		SIDE.min(self.card.width() * 0.35)
	}

	fn category_rect(&self, i: usize) -> Rect<f32> {
		Rect::new(self.card.x() + 6.0, self.card.y() + HEAD + 6.0 + i as f32 * ROW, self.side() - 12.0, ROW)
	}

	fn list_rect(&self) -> Rect<f32> {
		let (x, y) = (self.card.x() + self.side(), self.card.y() + HEAD + 1.0);
		Rect::new(x, y, self.card.max.x - x, self.card.max.y - FOOT - y)
	}

	fn row_rect(&self, i: usize) -> Rect<f32> {
		let list = self.list_rect();
		Rect::new(list.x() + 6.0, list.y() + 5.0 + i as f32 * ROW - self.scroll, list.width() - 12.0, ROW)
	}

	fn button_rect(&self) -> Rect<f32> {
		Rect::new(self.card.max.x - 92.0, self.card.max.y - FOOT + 14.0, 78.0, 34.0)
	}

	fn item_at(&self, p: Vec2<f32>) -> Option<usize> {
		if !self.list_rect().contains_point(p) {
			return None;
		}
		(0..self.rows.len()).find(|&i| matches!(self.rows[i], Row::Item(_)) && self.row_rect(i).contains_point(p))
	}

	fn max_scroll(&self) -> f32 {
		(self.rows.len() as f32 * ROW + 10.0 - self.list_rect().height()).max(0.0)
	}

	fn step(&mut self, by: isize) {
		let mut at = self.current as isize;
		for _ in 0..by.unsigned_abs() {
			let mut next = at + by.signum();
			while matches!(self.rows.get(next as usize), Some(Row::Heading(_))) {
				next += by.signum();
			}
			if next < 0 || next as usize >= self.rows.len() {
				break;
			}
			at = next;
		}
		self.current = at as usize;
		let top = self.current as f32 * ROW;
		let least = top + ROW + 10.0 - self.list_rect().height();
		// The heading above the first item stays in view.
		let most = if self.current <= 1 { 0.0 } else { top };
		self.scroll = self.scroll.clamp(least.min(most), most);
	}

	fn show_category(&mut self, category: usize) {
		self.category = category;
		self.editor = TextEditor::new("");
		self.list();
	}

	fn chosen(&self) -> Option<&Item> {
		match self.rows.get(self.current)? {
			Row::Item(i) => self.items.get(*i),
			Row::Heading(_) => None,
		}
	}

	fn close(&self, ctx: &EventCtx) {
		let id = ctx.node_id();
		self.tasks.push_tree(move |tree: &mut UiTree| {
			tree.remove(id);
			tree.needs_redraw = true;
		});
	}

	fn choose(&self, ctx: &EventCtx) {
		if let Some(item) = self.chosen() {
			(self.on_choose)(item.name);
			self.close(ctx);
		}
	}

	fn press(&mut self, ctx: &EventCtx, p: Vec2<f32>) {
		if !self.card.contains_point(p) {
			self.close(ctx);
		} else if let Some(i) = self.item_at(p) {
			self.current = i;
			if ctx.click_count() == 2 {
				self.choose(ctx);
			}
		} else if let Some(i) = (0..self.categories.len()).find(|&i| self.category_rect(i).contains_point(p)) {
			self.show_category(i);
		} else if self.button_rect().contains_point(p) {
			self.choose(ctx);
		}
	}
}

impl Widget for ComponentPicker {
	fn layout(&mut self, _ctx: &mut LayoutCtx, constraints: BoxConstraints) -> Vec2<f32> {
		let size = constraints.constrain(constraints.max_size());
		let card = Vec2::new(SIZE.x.min(size.x - 24.0), SIZE.y.min(size.y - 24.0));
		self.card = Rect::new(((size.x - card.x) * 0.5).round(), ((size.y - card.y) * 0.4).round(), card.x, card.y);
		self.scroll = self.scroll.clamp(0.0, self.max_scroll());
		size
	}

	fn draw(&self, ctx: &DrawCtx, canvas: &mut Canvas2D) {
		let (monet, radius) = (&ctx.theme.monet, ctx.theme.radius);
		canvas.draw(
			RectShape::new(self.card, monet[MonetRole::SurfaceContainerHigh])
				.radius(radius.large)
				.shadow(Color::new(0.0, 0.0, 0.0, 0.5), Vec2::new(0.0, 8.0), 28.0)
				.border(monet[MonetRole::Primary], ctx.theme.stroke.thin),
		);
		let write = |canvas: &mut Canvas2D, text: &str, size: f32, x: f32, middle: f32, color: Color| {
			let font = Font::of(None, size);
			canvas.draw(TextShape::new(text, font, size, Vec2::new(x, middle - font.measure_text(text).1 * 0.5), color));
		};
		let (text, dim, line) = (monet[MonetRole::OnSurface], monet[MonetRole::OnSurfaceVariant], monet[MonetRole::SurfaceOutlineVariant]);
		let is_hovered = |r: Rect<f32>| self.hovered.is_some_and(|p| r.contains_point(p));

		let field = self.field();
		if self.editor.text().is_empty() {
			write(canvas, "Search components...", 16.0, field.x(), field.center().y, dim);
		}
		self.editor.draw_line(ctx, canvas, field, &LineStyle { font: None, font_size: 16.0, mask: None }, &self.scroll_x);
		let list = self.list_rect();
		canvas.draw(RectShape::new(Rect::new(self.card.x(), list.y() - 1.0, self.card.width(), 1.0), line));
		canvas.draw(RectShape::new(Rect::new(self.card.x(), list.max.y, self.card.width(), 1.0), line));
		canvas.draw(RectShape::new(Rect::new(list.x(), list.y(), 1.0, list.height()), line));

		for (i, category) in self.categories.iter().enumerate() {
			let r = self.category_rect(i);
			let is_on = i == self.category && !self.is_searching();
			if is_on || is_hovered(r) {
				let role = if is_on { MonetRole::SurfaceContainerHighest } else { MonetRole::SurfaceContainer };
				canvas.draw(RectShape::new(r, monet[role]).radius(radius.small));
			}
			write(canvas, category, 13.0, r.x() + 10.0, r.center().y, if is_on { monet[MonetRole::Primary] } else { text });
		}

		canvas.push_clip(list);
		for (i, row) in self.rows.iter().enumerate() {
			let r = self.row_rect(i);
			if r.max.y < list.y() || r.y() > list.max.y {
				continue;
			}
			match row {
				Row::Heading(category) => write(canvas, category, 11.5, r.x() + 10.0, r.center().y + 2.0, monet[MonetRole::Primary]),
				Row::Item(item) => {
					let (item, is_on) = (&self.items[*item], i == self.current);
					if is_on || is_hovered(r) {
						let role = if is_on { MonetRole::Primary } else { MonetRole::SurfaceContainerHighest };
						canvas.draw(RectShape::new(r, monet[role]).radius(radius.small));
					}
					let color = if is_on { monet[MonetRole::OnPrimary] } else { text };
					write(canvas, &item.title, 13.5, r.x() + 10.0, r.center().y, color);
					if self.is_searching() {
						let (w, _) = Font::of(None, 11.5).measure_text(item.category);
						write(canvas, item.category, 11.5, r.max.x - w - 10.0, r.center().y, if is_on { color } else { dim });
					}
				}
			}
		}
		canvas.pop_clip();
		if self.rows.is_empty() {
			write(canvas, "Nothing found", 13.0, list.x() + 16.0, list.y() + 18.0, dim);
		}

		let button = self.button_rect();
		if let Some(item) = self.chosen() {
			let area = Rect::new(self.card.x() + 16.0, list.max.y + 8.0, button.x() - self.card.x() - 32.0, FOOT - 14.0);
			let (font, height) = (Font::of(None, 12.0), 16.0);
			let mut lines: Vec<String> = Vec::new();
			for word in item.about.split_whitespace() {
				match lines.last_mut() {
					Some(line) if font.measure_text(&format!("{line} {word}")).0 <= area.width() => {
						line.push(' ');
						line.push_str(word);
					}
					_ => lines.push(word.to_string()),
				}
			}
			if lines.len() > 3 {
				lines.truncate(3);
				lines[2].push_str("...");
			}
			for (i, line) in lines.iter().enumerate() {
				write(canvas, line, 12.0, area.x(), area.y() + height * (i as f32 + 0.5), dim);
			}
			let mut fill = monet[MonetRole::Primary];
			fill.a *= if is_hovered(button) { 0.85 } else { 1.0 };
			canvas.draw(RectShape::new(button, fill).radius(radius.medium));
			let (w, _) = Font::of(None, 13.5).measure_text("Add");
			write(canvas, "Add", 13.5, button.center().x - w * 0.5, button.center().y, monet[MonetRole::OnPrimary]);
		}
	}

	fn ime_state(&self) -> Option<ImeState> {
		Some(self.editor.ime_state(ImeInputType::Text))
	}

	fn handle_event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResponse {
		match event {
			InputEvent::PointerButton { state: ButtonState::Pressed, position, .. } => self.press(ctx, *position),
			InputEvent::PointerScroll { delta } => self.scroll = (self.scroll - delta.y).clamp(0.0, self.max_scroll()),
			InputEvent::PointerMoved { position } => self.hovered = Some(*position),
			InputEvent::PointerLeft => self.hovered = None,
			InputEvent::Key { key_name, text, pressed: true } => match key_name.as_str() {
				"Escape" => self.close(ctx),
				"Enter" => self.choose(ctx),
				"ArrowDown" => self.step(1),
				"ArrowUp" => self.step(-1),
				"PageDown" => self.step(10),
				"PageUp" => self.step(-10),
				"Tab" => {
					let (n, back) = (self.categories.len(), ctx.modifiers().shift);
					self.show_category((self.category + if back { n - 1 } else { 1 }) % n);
				}
				_ => {
					if self.editor.handle_key(ctx, key_name, text.as_deref(), |_, _| true) == TextEdit::Changed {
						self.list();
					}
				}
			},
			InputEvent::ImeSetSelection { start_utf16, end_utf16 } => self.editor.set_ime_selection(*start_utf16, *end_utf16),
			InputEvent::Click { .. } | InputEvent::FocusGained => {}
			_ => return EventResponse::Ignored,
		}
		ctx.request_redraw();
		EventResponse::Handled
	}
}


#[cfg(test)]
mod tests {
	use super::*;

	fn picker() -> ComponentPicker {
		let names: Vec<_> = registry().iter().map(|info| info.name()).collect();
		let mut picker = ComponentPicker::new(&names, &TaskQueue::new(), |_| {});
		picker.card = Rect::new(0.0, 0.0, SIZE.x, SIZE.y);
		picker.list();
		picker
	}

	#[test]
	fn every_component_has_a_category_and_a_description() {
		for item in &picker().items {
			assert!(ORDER.contains(&item.category) || item.category == SCENE, "{}: {}", item.name, item.category);
			assert!(!item.about.is_empty() && !item.about.contains(['`', '[']), "{}: {:?}", item.name, item.about);
		}
	}

	#[test]
	fn a_search_covers_all_categories_and_keys_skip_headings() {
		let mut picker = picker();
		assert_eq!(picker.rows[0], Row::Heading("Rendering"));
		assert_eq!(picker.current, 1);
		picker.step(-1);
		assert_eq!(picker.current, 1);
		picker.step(1000);
		assert_eq!(picker.current, picker.rows.len() - 1);
		assert!((picker.scroll - picker.max_scroll()).abs() < 0.01);
		picker.category = 1;
		picker.editor = TextEditor::new("box coll");
		picker.list();
		assert_eq!(picker.chosen().unwrap().name, "BoxCollider");
		picker.editor = TextEditor::new("nothing like this");
		picker.list();
		assert!(picker.chosen().is_none());
	}

	#[test]
	fn descriptions_are_plain() {
		assert_eq!(plain("On the [`Sprite`](crate::Sprite)\nof `it`.\n\nMore."), "On the Sprite of it.");
	}
}
