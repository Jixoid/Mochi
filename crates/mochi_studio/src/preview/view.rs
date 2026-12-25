// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::time::{Duration, Instant};

use nimbus::core::{BoxConstraints, ButtonState, Cursor, DrawCtx, EventCtx, EventResponse, InputEvent, LayoutCtx, MouseButton, ObjectID, Widget};
use nimbus::math::{Color, Rect, Vec2};
use nimbus::render2d::{Canvas2D, Font, RectShape, TextShape};
use nimbus::theme::MonetRole;

use super::Previews;


/// Shows a picture of [`Previews`], as large as fits. A 3D subject turns with a drag and comes closer with the wheel.
pub struct ImageView {
	pub(super) texture: Option<(u32, [f32; 2])>,
	/// Shown until there is a picture.
	pub hint: String,
	height: f32,
	checker: bool,
	orbit: Option<Previews>,
	look: (f32, f32, f32),
	drag: Option<Vec2<f32>>,
	canvas: Option<Canvas>,
	/// Shows these parts of the picture one after another: x, y, width, height in pixels.
	pub film: Option<Film>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Film {
	pub frames: Vec<[f32; 4]>,
	pub fps: f32,
	pub looping: bool,
	pub started: Instant,
}

impl Film {
	fn frame(&self) -> [f32; 4] {
		let at = (self.started.elapsed().as_secs_f32() * self.fps) as usize;
		let last = self.frames.len().saturating_sub(1);
		let at = if self.looping { at % (last + 1) } else { at.min(last) };
		self.frames.get(at).copied().unwrap_or_default()
	}
}

/// Something drawn over the picture, in its pixels.
#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
	pub rect: [f32; 4],
	pub color: Color,
	pub filled: bool,
	pub label: String,
}

impl Mark {
	pub fn frame(rect: [f32; 4], color: Color) -> Self {
		Self { rect, color, filled: false, label: String::new() }
	}

	pub fn area(rect: [f32; 4], color: Color) -> Self {
		Self { filled: true, ..Self::frame(rect, color) }
	}

	pub fn labelled(mut self, label: impl Into<String>) -> Self {
		self.label = label.into();
		self
	}
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
	Down,
	Drag,
	Up,
	/// Over the picture without a button.
	Hover,
}

#[derive(Clone, Copy, Debug)]
pub struct Pointer {
	pub phase: Phase,
	/// The pixel; it may lie outside of the picture.
	pub at: [i32; 2],
	pub right: bool,
	pub shift: bool,
	pub ctrl: bool,
}

type OnPointer = Box<dyn FnMut(Pointer) + Send>;
type OnKey = Box<dyn FnMut(&str) -> bool + Send>;

struct Canvas {
	zoom: f32,
	/// Of the picture's middle from the middle of the view, in points.
	pan: Vec2<f32>,
	/// The button that is held.
	held: Option<MouseButton>,
	on_pointer: OnPointer,
	on_key: OnKey,
	grid: Option<[[u32; 2]; 3]>,
	marks: Vec<Mark>,
}

impl ImageView {
	/// `height` is in points; 0 takes all there is.
	pub fn new(height: f32) -> Self {
		Self { texture: None, hint: "Loading...".to_string(), height, checker: false, orbit: None, look: (30.0, 18.0, 1.0), drag: None, canvas: None, film: None }
	}

	pub fn orbiting(mut self, previews: &Previews) -> Self {
		self.orbit = Some(previews.clone());
		self
	}

	/// Squares behind the picture, where it is clear.
	pub fn checkered(mut self) -> Self {
		self.checker = true;
		self
	}

	/// Lets the picture be drawn on: the wheel zooms, the middle button moves it, other buttons go to `on_pointer`.
	/// `on_key` says whether it used a key.
	pub fn drawing(mut self, on_pointer: impl FnMut(Pointer) + Send + 'static, on_key: impl FnMut(&str) -> bool + Send + 'static) -> Self {
		let (on_pointer, on_key) = (Box::new(on_pointer), Box::new(on_key));
		self.canvas = Some(Canvas { zoom: 1.0, pan: Vec2::ZERO, held: None, on_pointer, on_key, grid: None, marks: Vec::new() });
		self
	}

	/// Lines around cells of `cell` pixels, with `margin` before the first and `spacing` between them.
	pub fn set_grid(&mut self, grid: Option<[[u32; 2]; 3]>) {
		if let Some(canvas) = &mut self.canvas {
			canvas.grid = grid.filter(|[cell, ..]| !cell.contains(&0));
		}
	}

	pub fn set_marks(&mut self, marks: Vec<Mark>) {
		if let Some(canvas) = &mut self.canvas {
			canvas.marks = marks;
		}
	}

	/// Where the picture is, and how large its pixels are.
	fn place(&self, bounds: Rect<f32>, [w, h]: [f32; 2]) -> (Rect<f32>, f32) {
		let fit = (bounds.width() / w).min(bounds.height() / h);
		let (zoom, pan) = self.canvas.as_ref().map_or((1.0, Vec2::ZERO), |c| (c.zoom, c.pan));
		let scale = fit * zoom;
		let size = Vec2::new(w, h) * scale;
		let at = bounds.center() + pan - size * 0.5;
		(Rect::new(at.x, at.y, size.x, size.y), scale)
	}

	fn pixel(&self, bounds: Rect<f32>, at: Vec2<f32>) -> Option<[i32; 2]> {
		let (area, scale) = self.place(bounds, self.texture?.1);
		Some([((at.x - area.x()) / scale).floor() as i32, ((at.y - area.y()) / scale).floor() as i32])
	}

	fn draw_over(&self, canvas: &mut Canvas2D, area: Rect<f32>, scale: f32) {
		let Some(over) = &self.canvas else { return };
		let line = Color::new(1.0, 1.0, 1.0, 0.22);
		if let Some([cell, margin, spacing]) = over.grid
			&& cell[0] as f32 * scale >= 4.0
		{
			let step = [cell[0] + spacing[0], cell[1] + spacing[1]];
			let mut x = margin[0];
			while (x as f32) * scale <= area.width() + 0.5 {
				canvas.draw(RectShape::new(Rect::new(area.x() + x as f32 * scale, area.y(), 1.0, area.height()), line));
				x += step[0];
			}
			let mut y = margin[1];
			while (y as f32) * scale <= area.height() + 0.5 {
				canvas.draw(RectShape::new(Rect::new(area.x(), area.y() + y as f32 * scale, area.width(), 1.0), line));
				y += step[1];
			}
		}
		for mark in &over.marks {
			let [x, y, w, h] = mark.rect;
			let rect = Rect::new(area.x() + x * scale, area.y() + y * scale, w * scale, h * scale);
			let shape = if mark.filled { RectShape::new(rect, mark.color) } else { RectShape::new(rect, Color::TRANSPARENT).border(mark.color, 2.0) };
			canvas.draw(shape);
			if !mark.label.is_empty() {
				let font = Font::of(None, 11.0);
				let (tw, th) = font.measure_text(&mark.label);
				canvas.draw(RectShape::new(Rect::new(rect.x(), rect.y(), tw + 6.0, th), Color::new(0.0, 0.0, 0.0, 0.65)));
				canvas.draw(TextShape::new(&mark.label, font, 11.0, rect.min + Vec2::new(3.0, 0.0), Color::WHITE));
			}
		}
	}

	fn canvas_event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResponse {
		let bounds = ctx.bounds();
		let modifiers = ctx.modifiers();
		let pointer = |view: &Self, phase, at, right| view.pixel(bounds, at).map(|at| Pointer { phase, at, right, shift: modifiers.shift, ctrl: modifiers.ctrl });
		let call = |view: &mut Self, pointer: Option<Pointer>| {
			if let (Some(canvas), Some(pointer)) = (&mut view.canvas, pointer) {
				(canvas.on_pointer)(pointer);
			}
		};
		let held = self.canvas.as_ref().and_then(|c| c.held);
		match event {
			InputEvent::PointerButton { button, state: ButtonState::Pressed, position } => {
				self.drag = Some(*position);
				if let Some(canvas) = &mut self.canvas {
					canvas.held = Some(*button);
				}
				if *button != MouseButton::Middle {
					let at = pointer(self, Phase::Down, *position, *button == MouseButton::Right);
					call(self, at);
				}
			}
			InputEvent::PointerMoved { position } => {
				let from = self.drag.replace(*position);
				match (held, from) {
					(Some(MouseButton::Middle), Some(from)) => {
						if let Some(canvas) = &mut self.canvas {
							canvas.pan += *position - from;
						}
					}
					(Some(button), _) => {
						let at = pointer(self, Phase::Drag, *position, button == MouseButton::Right);
						call(self, at);
					}
					(None, _) => {
						let at = pointer(self, Phase::Hover, *position, false);
						call(self, at);
					}
				}
			}
			InputEvent::PointerButton { state: ButtonState::Released, position, .. } => {
				if let Some(canvas) = &mut self.canvas {
					canvas.held = None;
				}
				if let Some(button) = held.filter(|b| *b != MouseButton::Middle) {
					let at = pointer(self, Phase::Up, *position, button == MouseButton::Right);
					call(self, at);
				}
			}
			InputEvent::PointerCancel => {
				if let Some(canvas) = &mut self.canvas {
					canvas.held = None;
				}
			}
			InputEvent::PointerScroll { delta } => {
				let Some(at) = self.drag else { return EventResponse::Handled };
				if let Some(canvas) = &mut self.canvas {
					let zoom = (canvas.zoom * (delta.y * 0.005).exp()).clamp(0.25, 64.0);
					// What is under the pointer stays there.
					let from = at - bounds.center();
					canvas.pan = from - (from - canvas.pan) * (zoom / canvas.zoom);
					canvas.zoom = zoom;
				}
			}
			InputEvent::Key { key_name, pressed: true, .. } => {
				if matches!(key_name.as_str(), "Home" | "0") && let Some(canvas) = &mut self.canvas {
					(canvas.zoom, canvas.pan) = (1.0, Vec2::ZERO);
				} else if !self.canvas.as_mut().is_some_and(|c| (c.on_key)(key_name)) {
					return EventResponse::Ignored;
				}
			}
			InputEvent::FocusGained => {}
			_ => return EventResponse::Ignored,
		}
		ctx.request_redraw();
		EventResponse::Handled
	}

	fn turn(&mut self, node: ObjectID, dx: f32, dy: f32, zoom: f32) {
		let Some(previews) = &self.orbit else { return };
		let (yaw, pitch, z) = self.look;
		self.look = (yaw - dx * 0.5, (pitch + dy * 0.5).clamp(-89.0, 89.0), (z * zoom).clamp(0.2, 12.0));
		previews.look(node, self.look.0, self.look.1, self.look.2);
	}
}

fn draw_checker(canvas: &mut Canvas2D, area: Rect<f32>, size: f32) {
	let size = size.max(area.width().max(area.height()) / 80.0);
	canvas.draw(RectShape::new(area, Color::rgb(0.16, 0.16, 0.17)));
	let (columns, rows) = ((area.width() / size).ceil() as i32, (area.height() / size).ceil() as i32);
	canvas.push_clip(area);
	for y in 0..rows {
		for x in (y % 2..columns).step_by(2) {
			let at = area.min + Vec2::new(x as f32, y as f32) * size;
			canvas.draw(RectShape::new(Rect::new(at.x, at.y, size, size), Color::rgb(0.22, 0.22, 0.23)));
		}
	}
	canvas.pop_clip();
}

impl Widget for ImageView {
	fn layout(&mut self, _ctx: &mut LayoutCtx, constraints: BoxConstraints) -> Vec2<f32> {
		let max = constraints.max_size();
		let height = if self.height > 0.0 { self.height } else { max.y };
		constraints.constrain(Vec2::new(if max.x.is_finite() { max.x } else { 200.0 }, if height.is_finite() { height } else { 200.0 }))
	}

	fn draw(&self, ctx: &DrawCtx, canvas: &mut Canvas2D) {
		let monet = &ctx.theme.monet;
		canvas.draw(RectShape::new(ctx.bounds, monet[MonetRole::SurfaceContainerLowest]).radius(ctx.theme.radius.small));
		let Some((id, [w, h])) = self.texture else {
			let font = Font::of(None, 12.0);
			let (tw, th) = font.measure_text(&self.hint);
			let at = ctx.bounds.center() - Vec2::new(tw, th) * 0.5;
			canvas.draw(TextShape::new(&self.hint, font, 12.0, at, monet[MonetRole::OnSurfaceVariant]));
			return;
		};
		canvas.push_clip(ctx.bounds);
		if let Some(film) = &self.film {
			let [x, y, fw, fh] = film.frame();
			let scale = (ctx.bounds.width() / fw).min(ctx.bounds.height() / fh);
			let at = ctx.bounds.center() - Vec2::new(fw, fh) * scale * 0.5;
			let shown = Rect::new(at.x, at.y, fw * scale, fh * scale);
			draw_checker(canvas, shown, 10.0);
			canvas.push_clip(shown);
			canvas.draw(RectShape::new(Rect::new(at.x - x * scale, at.y - y * scale, w * scale, h * scale), Color::WHITE).texture(id));
			canvas.pop_clip();
			if film.frames.len() > 1 {
				ctx.request_redraw_after(Duration::from_secs_f32(0.5 / film.fps.max(1.0)));
			}
		} else {
			let (area, scale) = self.place(ctx.bounds, [w, h]);
			if self.checker {
				draw_checker(canvas, area, 10.0);
			}
			canvas.draw(RectShape::new(area, Color::WHITE).texture(id));
			self.draw_over(canvas, area, scale);
		}
		canvas.pop_clip();
	}

	fn cursor(&self) -> Cursor {
		match (&self.orbit, &self.canvas) {
			(Some(_), _) => Cursor::Grab,
			(_, Some(_)) => Cursor::Crosshair,
			_ => Cursor::Default,
		}
	}

	fn handle_event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResponse {
		if self.canvas.is_some() {
			return self.canvas_event(ctx, event);
		}
		if self.orbit.is_none() {
			return EventResponse::Ignored;
		}
		match event {
			InputEvent::PointerButton { button: MouseButton::Left, state, position } => {
				self.drag = (*state == ButtonState::Pressed).then_some(*position);
			}
			InputEvent::PointerMoved { position } => {
				let Some(from) = self.drag else { return EventResponse::Ignored };
				self.drag = Some(*position);
				self.turn(ctx.node_id(), position.x - from.x, position.y - from.y, 1.0);
			}
			InputEvent::PointerScroll { delta } => self.turn(ctx.node_id(), 0.0, 0.0, (delta.y * 0.004).exp()),
			InputEvent::PointerCancel => self.drag = None,
			_ => return EventResponse::Ignored,
		}
		EventResponse::Handled
	}
}
