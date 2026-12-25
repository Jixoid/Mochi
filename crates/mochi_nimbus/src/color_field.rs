// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::cell::Cell;
use std::sync::{Arc, Mutex};

use nimbus::core::{BoxConstraints, ButtonState, Cursor, DrawCtx, EventCtx, EventResponse, InputEvent, LayoutCtx, MouseButton, TaskQueue, Widget};
use nimbus::math::{Color, Rect, Vec2};
use nimbus::render2d::{Canvas2D, RectShape};
use nimbus::theme::MonetRole;

use crate::ColorValue;


const GAP: f32 = 3.0;

fn shown(c: ColorValue) -> Color {
	Color::new(c.r.clamp(0.0, 1.0), c.g.clamp(0.0, 1.0), c.b.clamp(0.0, 1.0), c.a)
}

fn draw_color(canvas: &mut Canvas2D, rect: Rect<f32>, color: Color, border: Color, width: f32) {
	if color.a < 1.0 {
		let half = rect.size() * 0.5;
		canvas.draw(RectShape::new(rect, Color::rgb(0.55, 0.55, 0.55)));
		canvas.draw(RectShape::new(Rect::new(rect.x(), rect.y(), half.x, half.y), Color::rgb(0.8, 0.8, 0.8)));
		canvas.draw(RectShape::new(Rect::new(rect.x() + half.x, rect.y() + half.y, half.x, half.y), Color::rgb(0.8, 0.8, 0.8)));
	}
	canvas.draw(RectShape::new(rect, color).border(border, width));
}

type OnPick = Box<dyn Fn(&TaskQueue, usize) + Send>;

/// Colored squares to pick from.
pub struct Swatches {
	pub colors: Vec<ColorValue>,
	/// Shows this one color instead of `colors`.
	pub shows: Option<Arc<Mutex<ColorValue>>>,
	pub selected: Option<usize>,
	pub size: f32,
	on_pick: OnPick,
	columns: Cell<usize>,
}

impl Swatches {
	pub fn new(colors: Vec<ColorValue>, on_pick: impl Fn(&TaskQueue, usize) + Send + 'static) -> Self {
		Self { colors, shows: None, selected: None, size: 20.0, on_pick: Box::new(on_pick), columns: Cell::new(1) }
	}

	fn count(&self) -> usize {
		if self.shows.is_some() { 1 } else { self.colors.len() }
	}

	fn square(&self, bounds: Rect<f32>, i: usize) -> Rect<f32> {
		let (step, columns) = (self.size + GAP, self.columns.get().max(1));
		Rect::new(bounds.x() + (i % columns) as f32 * step, bounds.y() + (i / columns) as f32 * step, self.size, self.size)
	}
}

impl Widget for Swatches {
	fn layout(&mut self, _ctx: &mut LayoutCtx, constraints: BoxConstraints) -> Vec2<f32> {
		let step = self.size + GAP;
		let room = constraints.max_size().x;
		let count = self.count().max(1);
		let columns = if room.is_finite() { ((room + GAP) / step).floor().max(1.0) as usize } else { count }.min(count);
		self.columns.set(columns);
		constraints.constrain(Vec2::new(columns as f32 * step - GAP, count.div_ceil(columns) as f32 * step - GAP))
	}

	fn draw(&self, ctx: &DrawCtx, canvas: &mut Canvas2D) {
		let monet = &ctx.theme.monet;
		for i in 0..self.count() {
			let color = self.shows.as_ref().map_or_else(|| self.colors[i], |c| *c.lock().unwrap());
			let (border, width) = if self.selected == Some(i) { (monet[MonetRole::Primary], 3.0) } else { (monet[MonetRole::SurfaceOutline], 1.0) };
			draw_color(canvas, self.square(ctx.bounds, i), shown(color), border, width);
		}
	}

	fn cursor(&self) -> Cursor {
		Cursor::Pointer
	}

	fn takes_focus_on_press(&self) -> bool {
		false
	}

	fn handle_event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResponse {
		let InputEvent::PointerButton { button: MouseButton::Left, state: ButtonState::Pressed, position } = event else {
			return EventResponse::Ignored;
		};
		let Some(i) = (0..self.count()).find(|&i| self.square(ctx.bounds(), i).contains_point(*position)) else { return EventResponse::Ignored };
		self.selected = self.shows.is_none().then_some(i);
		(self.on_pick)(&ctx.task_queue(), i);
		ctx.request_redraw();
		EventResponse::Handled
	}
}


type OnColor = Box<dyn Fn(&TaskQueue, ColorValue) + Send>;

/// Saturation from left to right, brightness from bottom to top, and a bar of hues.
pub struct ColorField {
	color: Arc<Mutex<ColorValue>>,
	/// Kept, for a gray has none.
	hue: f32,
	pub on_changed: Option<OnColor>,
	drag: Option<bool>,
}

const FIELD: f32 = 120.0;
const BAR: f32 = 16.0;

impl ColorField {
	pub fn new(color: Arc<Mutex<ColorValue>>) -> Self {
		let hue = color.lock().unwrap().to_hsv().0;
		Self { color, hue, on_changed: None, drag: None }
	}

	fn pick(&mut self, ctx: &mut EventCtx, at: Vec2<f32>, on_bar: bool) {
		let bounds = ctx.bounds();
		let x = ((at.x - bounds.x()) / bounds.width()).clamp(0.0, 1.0);
		let y = ((at.y - bounds.y()) / FIELD).clamp(0.0, 1.0);
		let new = {
			let mut color = self.color.lock().unwrap();
			let (_, s, v) = color.to_hsv();
			let (s, v) = if on_bar {
				self.hue = x * 359.9;
				(s, v)
			} else {
				(x, 1.0 - y)
			};
			*color = ColorValue::from_hsv(self.hue, s, v, color.a, color.intensity);
			*color
		};
		if let Some(call) = &self.on_changed {
			call(&ctx.task_queue(), new);
		}
		ctx.request_redraw();
	}
}

impl Widget for ColorField {
	fn layout(&mut self, _ctx: &mut LayoutCtx, constraints: BoxConstraints) -> Vec2<f32> {
		let width = constraints.max_size().x;
		constraints.constrain(Vec2::new(if width.is_finite() { width } else { 220.0 }, FIELD + GAP * 2.0 + BAR))
	}

	fn draw(&self, ctx: &DrawCtx, canvas: &mut Canvas2D) {
		const COLUMNS: usize = 32;
		const ROWS: usize = 16;
		let b = ctx.bounds;
		let (w, h) = (b.width() / COLUMNS as f32, FIELD / ROWS as f32);
		for y in 0..ROWS {
			for x in 0..COLUMNS {
				let color = ColorValue::from_hsv(self.hue, x as f32 / (COLUMNS - 1) as f32, 1.0 - y as f32 / (ROWS - 1) as f32, 1.0, 1.0);
				canvas.draw(RectShape::new(Rect::new(b.x() + x as f32 * w, b.y() + y as f32 * h, w + 0.5, h + 0.5), shown(color)));
			}
		}
		let bar = b.y() + FIELD + GAP * 2.0;
		for x in 0..COLUMNS * 2 {
			let color = ColorValue::from_hsv(x as f32 / (COLUMNS * 2) as f32 * 360.0, 1.0, 1.0, 1.0, 1.0);
			canvas.draw(RectShape::new(Rect::new(b.x() + x as f32 * w * 0.5, bar, w * 0.5 + 0.5, BAR), shown(color)));
		}
		let current = *self.color.lock().unwrap();
		let (_, s, v) = current.to_hsv();
		let at = Vec2::new(b.x() + s * b.width(), b.y() + (1.0 - v) * FIELD);
		for (grow, color) in [(6.0, Color::BLACK), (5.0, Color::WHITE)] {
			let dot = Rect::new(at.x - grow, at.y - grow, grow * 2.0, grow * 2.0);
			canvas.draw(RectShape::new(dot, Color::TRANSPARENT).radius(grow).border(color, 1.5));
		}
		let hue = Rect::new(b.x() + self.hue / 360.0 * b.width() - 2.0, bar - 1.0, 4.0, BAR + 2.0);
		canvas.draw(RectShape::new(hue, Color::WHITE).border(Color::BLACK, 1.0));
	}

	fn cursor(&self) -> Cursor {
		Cursor::Crosshair
	}

	fn handle_event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResponse {
		match event {
			InputEvent::PointerButton { button: MouseButton::Left, state: ButtonState::Pressed, position } => {
				let on_bar = position.y > ctx.bounds().y() + FIELD + GAP;
				self.drag = Some(on_bar);
				self.pick(ctx, *position, on_bar);
			}
			InputEvent::PointerMoved { position } => {
				let Some(on_bar) = self.drag else { return EventResponse::Ignored };
				self.pick(ctx, *position, on_bar);
			}
			InputEvent::PointerButton { state: ButtonState::Released, .. } | InputEvent::PointerCancel => self.drag = None,
			_ => return EventResponse::Ignored,
		}
		EventResponse::Handled
	}
}
