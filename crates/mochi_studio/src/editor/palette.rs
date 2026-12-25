// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın
//! "Go to Anything": every command, project file and entity, found by typing a part of the name.


use std::cell::Cell;
use std::sync::{Arc, Mutex};

use mochi_nimbus::{AssetKind, CommandCategory, CommandPalette, PaletteCommand};
use nimbus::core::{
	BoxConstraints, ButtonState, DrawCtx, EventCtx, EventResponse, ImeInputType, ImeState, InputEvent, LayoutCtx, TaskQueue, UiTree, Widget,
};
use nimbus::math::{Color, Rect, Vec2};
use nimbus::render2d::{Canvas2D, Font, RectShape, TextShape};
use nimbus::theme::MonetRole;
use nimbus::ui::{LineStyle, TextEdit, TextEditor};

use super::actions::{self, COMMANDS};
use super::state::EditorState;


const WIDTH: f32 = 640.0;
const FIELD: f32 = 46.0;
const ROW: f32 = 28.0;
const SHOWN: usize = 12;

pub struct Palette {
	state: Arc<Mutex<EditorState>>,
	tasks: TaskQueue,
	all: CommandPalette,
	/// The best matches, best first.
	found: Vec<PaletteCommand>,
	current: usize,
	first: usize,
	editor: TextEditor,
	scroll_x: Cell<f32>,
	card: Rect<f32>,
}

pub fn open_palette(tree: &mut UiTree, state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue) {
	let mut all = CommandPalette::new();
	let mut add = |id: String, title: String, category, shortcut: &str| {
		let shortcut = (!shortcut.is_empty()).then(|| shortcut.to_string());
		all.register(PaletteCommand { id, title, category, shortcut });
	};
	for c in COMMANDS.iter().filter(|c| c.id != "CommandPalette") {
		add(format!("run:{}", c.id), c.title.to_string(), CommandCategory::Action, c.shortcut);
	}
	{
		let mut s = state.lock().unwrap();
		for (i, node) in s.view().iter().enumerate() {
			let name = super::state::entity_display_name(&node.entity, i);
			add(format!("entity:{i}"), name, CommandCategory::Entity, "");
		}
		let dir = s.entry.project_dir.clone();
		for file in super::asset_browser::scan_project_assets(&dir, None, "") {
			let rel = file.vfs_uri.trim_start_matches("res://").to_string();
			let category = if file.kind == AssetKind::Scene { CommandCategory::Scene } else { CommandCategory::Asset };
			add(format!("file:{rel}"), rel, category, "");
		}
	}
	let mut palette = Palette {
		state: Arc::clone(state),
		tasks: tasks.clone(),
		all,
		found: Vec::new(),
		current: 0,
		first: 0,
		editor: TextEditor::new(""),
		scroll_x: Cell::new(0.0),
		card: Rect::ZERO,
	};
	palette.search();
	let id = tree.insert_root(palette);
	tree.set_focus(Some(id));
	tree.needs_layout = true;
	tree.needs_redraw = true;
}

impl Palette {
	fn search(&mut self) {
		self.found = self.all.search(self.editor.text()).into_iter().take(200).cloned().collect();
		(self.current, self.first) = (0, 0);
	}

	fn field(&self) -> Rect<f32> {
		Rect::new(self.card.x() + 16.0, self.card.y() + 4.0, self.card.width() - 32.0, FIELD - 4.0)
	}

	fn row(&self, shown: usize) -> Rect<f32> {
		Rect::new(self.card.x() + 6.0, self.card.y() + FIELD + 4.0 + shown as f32 * ROW, self.card.width() - 12.0, ROW)
	}

	fn row_at(&self, p: Vec2<f32>) -> Option<usize> {
		(0..SHOWN).find(|&i| self.row(i).contains_point(p)).map(|i| i + self.first).filter(|&i| i < self.found.len())
	}

	fn style(&self) -> LineStyle {
		LineStyle { font: None, font_size: 16.0, mask: None }
	}

	fn go(&mut self, to: usize) {
		self.current = to.min(self.found.len().saturating_sub(1));
		self.first = self.first.clamp((self.current + 1).saturating_sub(SHOWN), self.current);
	}

	fn close(ctx: &EventCtx) {
		let id = ctx.node_id();
		ctx.task_queue().push_tree(move |tree: &mut UiTree| {
			tree.remove(id);
			tree.needs_redraw = true;
		});
	}

	fn choose(&self, ctx: &EventCtx) {
		Self::close(ctx);
		let Some((kind, what)) = self.found.get(self.current).and_then(|c| c.id.split_once(':')) else { return };
		let (state, tasks, what) = (Arc::clone(&self.state), self.tasks.clone(), what.to_string());
		match kind {
			"run" => actions::run(&state, &what),
			"file" => super::files::open_file(&state, &tasks, &what),
			_ => self.tasks.push_tree(move |tree| {
				let Ok(index) = what.parse::<usize>() else { return };
				state.lock().unwrap().select_paths(vec![vec![index]]);
				super::commands::refresh_scene_ui(tree, &state, &tasks, None);
				super::viewport::focus_selected_entity(tree, &state);
			}),
		}
	}
}

impl Widget for Palette {
	fn layout(&mut self, _ctx: &mut LayoutCtx, constraints: BoxConstraints) -> Vec2<f32> {
		let size = constraints.constrain(constraints.max_size());
		let width = WIDTH.min(size.x - 40.0);
		let rows = self.found.len().clamp(1, SHOWN) as f32;
		self.card = Rect::new((size.x - width) * 0.5, size.y * 0.14, width, FIELD + 10.0 + rows * ROW);
		size
	}

	fn draw(&self, ctx: &DrawCtx, canvas: &mut Canvas2D) {
		let monet = &ctx.theme.monet;
		canvas.draw(
			RectShape::new(self.card, monet[MonetRole::SurfaceContainerHigh])
				.radius(ctx.theme.radius.large)
				.shadow(Color::new(0.0, 0.0, 0.0, 0.5), Vec2::new(0.0, 8.0), 28.0)
				.border(monet[MonetRole::Primary], ctx.theme.stroke.thin),
		);
		let write = |canvas: &mut Canvas2D, text: &str, size: f32, x: f32, middle: f32, color: Color| {
			let font = Font::of(None, size);
			canvas.draw(TextShape::new(text, font, size, Vec2::new(x, middle - font.measure_text(text).1 * 0.5), color));
		};
		let field = self.field();
		if self.editor.text().is_empty() {
			write(canvas, "Type a command, file or entity...", 16.0, field.x(), field.center().y, monet[MonetRole::OnSurfaceVariant]);
		}
		self.editor.draw_line(ctx, canvas, field, &self.style(), &self.scroll_x);
		canvas.draw(RectShape::new(
			Rect::new(self.card.x(), self.card.y() + FIELD, self.card.width(), 1.0),
			monet[MonetRole::SurfaceOutlineVariant],
		));
		if self.found.is_empty() {
			let r = self.row(0);
			write(canvas, "Nothing found", 13.0, r.x() + 10.0, r.center().y, monet[MonetRole::OnSurfaceVariant]);
		}
		for (shown, command) in self.found.iter().skip(self.first).take(SHOWN).enumerate() {
			let r = self.row(shown);
			let on = shown + self.first == self.current;
			if on {
				canvas.draw(RectShape::new(r, monet[MonetRole::Primary]).radius(ctx.theme.radius.small));
			}
			let color = monet[if on { MonetRole::OnPrimary } else { MonetRole::OnSurface }];
			let mut dim = color;
			dim.a *= 0.65;
			let kind = match command.category {
				CommandCategory::Action => "Command",
				CommandCategory::Entity => "Entity",
				CommandCategory::Scene | CommandCategory::Asset => AssetKind::from_path(&command.title).badge(),
			};
			let right = command.shortcut.as_deref().unwrap_or(kind);
			let (w, _) = Font::of(None, 11.5).measure_text(right);
			let title = Font::of(None, 13.5).fit(&command.title, r.width() - w - 40.0);
			write(canvas, &title, 13.5, r.x() + 10.0, r.center().y, color);
			write(canvas, right, 11.5, r.max.x - w - 10.0, r.center().y, dim);
		}
	}

	fn ime_state(&self) -> Option<ImeState> {
		Some(self.editor.ime_state(ImeInputType::Text))
	}

	fn handle_event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResponse {
		match event {
			InputEvent::PointerButton { state: ButtonState::Pressed, position, .. } => {
				if let Some(i) = self.row_at(*position) {
					self.current = i;
					self.choose(ctx);
				} else if !self.card.contains_point(*position) {
					Self::close(ctx);
				}
			}
			InputEvent::PointerScroll { delta } => {
				let last = self.found.len().saturating_sub(SHOWN);
				self.first = (self.first as f32 - (delta.y / 16.0).round()).clamp(0.0, last as f32) as usize;
			}
			InputEvent::Key { key_name, text, pressed: true } => match key_name.as_str() {
				"Escape" => Self::close(ctx),
				"Enter" => self.choose(ctx),
				"ArrowDown" => self.go(self.current + 1),
				"ArrowUp" => self.go(self.current.saturating_sub(1)),
				"PageDown" => self.go(self.current + SHOWN),
				"PageUp" => self.go(self.current.saturating_sub(SHOWN)),
				_ => {
					if self.editor.handle_key(ctx, key_name, text.as_deref(), |_, _| true) == TextEdit::Changed {
						self.search();
						ctx.request_layout();
					}
				}
			},
			InputEvent::ImeSetSelection { start_utf16, end_utf16 } => self.editor.set_ime_selection(*start_utf16, *end_utf16),
			InputEvent::PointerMoved { .. } | InputEvent::Click { .. } | InputEvent::FocusGained => {}
			_ => return EventResponse::Ignored,
		}
		ctx.request_redraw();
		EventResponse::Handled
	}
}
