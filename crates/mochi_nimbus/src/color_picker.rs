// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::sync::{Arc, Mutex};

use nimbus::core::{Anchor, MethodCallback, ObjectID, TaskQueue, UiTree};
use nimbus::ext::inspector::ColorEdit;
use nimbus::math::Color;
use nimbus::ui::{Edit, FloatSpinBox, HBox, Text, VBox};
use serde::{Deserialize, Serialize};


#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ColorValue {
	pub r: f32,
	pub g: f32,
	pub b: f32,
	pub a: f32,
	pub intensity: f32,
}

impl Default for ColorValue {
	fn default() -> Self {
		Self {
			r: 1.0,
			g: 1.0,
			b: 1.0,
			a: 1.0,
			intensity: 1.0,
		}
	}
}

impl ColorValue {
	pub fn from_rgb(rgb: [f32; 3]) -> Self {
		Self {
			r: rgb[0],
			g: rgb[1],
			b: rgb[2],
			a: 1.0,
			intensity: 1.0,
		}
	}

	pub fn from_rgba(rgba: [f32; 4]) -> Self {
		Self {
			r: rgba[0],
			g: rgba[1],
			b: rgba[2],
			a: rgba[3],
			intensity: 1.0,
		}
	}

	pub fn to_rgb_hdr(self) -> [f32; 3] {
		[self.r * self.intensity, self.g * self.intensity, self.b * self.intensity]
	}

	pub fn to_rgba(self) -> [f32; 4] {
		[self.r, self.g, self.b, self.a]
	}

	fn shown(self) -> Color {
		Color::new(self.r, self.g, self.b, self.a)
	}

	fn set_shown(&mut self, color: Color) {
		(self.r, self.g, self.b, self.a) = color.to_tuple();
	}
}


/// A label, a hex field and a slider for each channel. The colored square opens a color picker.
pub fn insert_color_picker<F>(
	tree: &mut UiTree,
	parent: ObjectID,
	label: &str,
	initial: ColorValue,
	show_alpha: bool,
	show_hdr_intensity: bool,
	on_changed: F,
) -> ObjectID
where
	F: Fn(ColorValue) + Send + Sync + 'static,
{
	let tasks = tree.task_queue.clone();
	let current = Arc::new(Mutex::new(initial));
	let cb: Arc<dyn Fn(ColorValue) + Send + Sync> = Arc::new(on_changed);

	let container = tree.insert_child(parent, VBox::builder().spacing(4.0).build());
	tree.set_anchor(container, Some(Anchor::TopFill));

	let header = tree.insert_child(container, HBox::builder().spacing(6.0).build());
	tree.set_anchor(header, Some(Anchor::TopFill));
	let title = tree.insert_child(header, Text::builder().text(label).font_size(12.0).build());
	tree.set_anchor(title, Some(Anchor::Fill));

	let fields: Arc<Mutex<Vec<ObjectID>>> = Arc::default();
	let square = tree.insert_child(header, ColorEdit { color: initial.shown(), alpha: show_alpha, ..Default::default() });

	let cur_hex = Arc::clone(&current);
	let cb_hex = Arc::clone(&cb);
	let own = tasks.clone();
	let hex_edit = Edit::builder()
		.text(initial.shown().to_hex(show_alpha))
		.on_changed(move |s: &str| {
			let mut guard = cur_hex.lock().unwrap();
			if let Some(mut color) = Color::parse(&format!("#{}", s.trim().trim_start_matches('#'))) {
				if !show_alpha {
					color.a = guard.a;
				}
				guard.set_shown(color);
				cb_hex(*guard);
				show_in(&own, square, color);
			}
		})
		.build();
	let hex = tree.insert_child(header, hex_edit);

	let mut row = container;
	let channels = [("R", initial.r), ("G", initial.g), ("B", initial.b), ("A", initial.a)];
	for (i, (label, value)) in channels.into_iter().enumerate().take(if show_alpha { 4 } else { 3 }) {
		// Four in a row are too narrow for the inspector.
		if i % (if show_alpha { 2 } else { 3 }) == 0 {
			row = tree.insert_child(container, HBox::builder().spacing(4.0).build());
			tree.set_anchor(row, Some(Anchor::TopFill));
		}
		let (cur, cb, own) = (Arc::clone(&current), Arc::clone(&cb), tasks.clone());
		let spin = FloatSpinBox::builder().title(label).value(f64::from(value)).range(0.0, 1.0).step(0.02).decimals(2).on_changed(move |v: f64| {
			let mut guard = cur.lock().unwrap();
			let mut parts = [guard.r, guard.g, guard.b, guard.a];
			parts[i] = (v as f32).clamp(0.0, 1.0);
			[guard.r, guard.g, guard.b, guard.a] = parts;
			cb(*guard);
			show_in(&own, square, guard.shown());
		});
		let id = tree.insert_child(row, spin.build());
		tree.set_anchor(id, Some(Anchor::Fill));
		fields.lock().unwrap().push(id);
	}
	if let Some(square) = tree.get_widget_mut::<ColorEdit>(square) {
		let (cur, cb) = (Arc::clone(&current), Arc::clone(&cb));
		square.on_changed = Some(MethodCallback::new(move |color: Color| {
			let mut guard = cur.lock().unwrap();
			guard.set_shown(color);
			cb(*guard);
			let fields = fields.lock().unwrap().clone();
			tasks.push_tree(move |tree| {
				if let Some(edit) = tree.get_widget_mut::<Edit>(hex) {
					edit.set_text(color.to_hex(show_alpha));
				}
				for (id, value) in fields.into_iter().zip(color.to_array()) {
					if let Some(spin) = tree.get_widget_mut::<FloatSpinBox>(id) {
						spin.set_value(f64::from(value));
					}
				}
				tree.needs_redraw = true;
			});
		}));
	}

	if show_hdr_intensity {
		let cur = Arc::clone(&current);
		let cb_i = Arc::clone(&cb);
		let spin = FloatSpinBox::builder()
			.title("HDR")
			.value(initial.intensity as f64)
			.range(0.0, 100.0)
			.step(0.1)
			.decimals(2)
			.on_changed(move |v: f64| {
				let mut guard = cur.lock().unwrap();
				guard.intensity = (v as f32).max(0.0);
				cb_i(*guard);
			})
			.build();
		let spin_id = tree.insert_child(container, spin);
		tree.set_anchor(spin_id, Some(Anchor::TopFill));
	}

	container
}

fn show_in(tasks: &TaskQueue, square: ObjectID, color: Color) {
	tasks.push_tree(move |tree| {
		if let Some(edit) = tree.get_widget_mut::<ColorEdit>(square) {
			edit.color = color;
		}
		tree.needs_redraw = true;
	});
}
