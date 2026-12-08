// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use std::sync::{Arc, Mutex};

use nimbus::core::{Anchor, ObjectID, UiTree};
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

	pub fn to_hsv(self) -> (f32, f32, f32) {
		let r = self.r.clamp(0.0, 1.0);
		let g = self.g.clamp(0.0, 1.0);
		let b = self.b.clamp(0.0, 1.0);
		let max = r.max(g).max(b);
		let min = r.min(g).min(b);
		let delta = max - min;

		let h = if delta <= 1e-6 {
			0.0
		} else if (max - r).abs() <= 1e-6 {
			60.0 * (((g - b) / delta).rem_euclid(6.0))
		} else if (max - g).abs() <= 1e-6 {
			60.0 * (((b - r) / delta) + 2.0)
		} else {
			60.0 * (((r - g) / delta) + 4.0)
		};
		let s = if max <= 1e-6 { 0.0 } else { delta / max };
		(h, s, max)
	}

	pub fn from_hsv(h_deg: f32, s: f32, v: f32, a: f32, intensity: f32) -> Self {
		let h = h_deg.rem_euclid(360.0);
		let s = s.clamp(0.0, 1.0);
		let v = v.clamp(0.0, 1.0);
		let c = v * s;
		let x = c * (1.0 - (((h / 60.0) % 2.0) - 1.0).abs());
		let m = v - c;
		let (r1, g1, b1) = match h {
			h if h < 60.0 => (c, x, 0.0),
			h if h < 120.0 => (x, c, 0.0),
			h if h < 180.0 => (0.0, c, x),
			h if h < 240.0 => (0.0, x, c),
			h if h < 300.0 => (x, 0.0, c),
			_ => (c, 0.0, x),
		};
		Self {
			r: r1 + m,
			g: g1 + m,
			b: b1 + m,
			a: a.clamp(0.0, 1.0),
			intensity: intensity.max(0.0),
		}
	}

	pub fn to_hex(self, include_alpha: bool) -> String {
		let r = (self.r.clamp(0.0, 1.0) * 255.0).round() as u8;
		let g = (self.g.clamp(0.0, 1.0) * 255.0).round() as u8;
		let b = (self.b.clamp(0.0, 1.0) * 255.0).round() as u8;
		if include_alpha {
			let a = (self.a.clamp(0.0, 1.0) * 255.0).round() as u8;
			format!("#{r:02X}{g:02X}{b:02X}{a:02X}")
		} else {
			format!("#{r:02X}{g:02X}{b:02X}")
		}
	}

	pub fn from_hex(hex: &str, intensity: f32) -> Option<Self> {
		let s = hex.trim().trim_start_matches('#');
		if s.len() != 6 && s.len() != 8 {
			return None;
		}
		let r = u8::from_str_radix(&s[0..2], 16).ok()? as f32 / 255.0;
		let g = u8::from_str_radix(&s[2..4], 16).ok()? as f32 / 255.0;
		let b = u8::from_str_radix(&s[4..6], 16).ok()? as f32 / 255.0;
		let a = if s.len() == 8 {
			u8::from_str_radix(&s[6..8], 16).ok()? as f32 / 255.0
		} else {
			1.0
		};
		Some(Self {
			r,
			g,
			b,
			a,
			intensity: intensity.max(0.0),
		})
	}
}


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
	let current = Arc::new(Mutex::new(initial));
	let cb: Arc<dyn Fn(ColorValue) + Send + Sync> = Arc::new(on_changed);

	let container = tree.insert_child(parent, VBox::builder().spacing(4.0).build());
	tree.set_anchor(container, Some(Anchor::TopFill));

	let header = tree.insert_child(container, HBox::builder().spacing(6.0).build());
	tree.set_anchor(header, Some(Anchor::TopFill));
	tree.insert_child(header, Text::builder().text(label).font_size(12.0).build());

	let cur_hex = Arc::clone(&current);
	let cb_hex = Arc::clone(&cb);
	let hex_edit = Edit::builder()
		.text(initial.to_hex(show_alpha))
		.on_changed(move |s: &str| {
			let mut guard = cur_hex.lock().unwrap();
			if let Some(parsed) = ColorValue::from_hex(s, guard.intensity) {
				*guard = parsed;
				cb_hex(parsed);
			}
		})
		.build();
	tree.insert_child(header, hex_edit);

	let rgb_row = tree.insert_child(container, HBox::builder().spacing(4.0).build());
	tree.set_anchor(rgb_row, Some(Anchor::TopFill));

	let channels: [(&str, f32, usize); 3] = [("R", initial.r, 0), ("G", initial.g, 1), ("B", initial.b, 2)];
	for (ch_label, ch_val, idx) in channels {
		let cur = Arc::clone(&current);
		let cb_c = Arc::clone(&cb);
		let spin = FloatSpinBox::builder()
			.title(ch_label)
			.value(ch_val as f64)
			.range(0.0, 1.0)
			.step(0.02)
			.decimals(2)
			.on_changed(move |v: f64| {
				let mut guard = cur.lock().unwrap();
				let f = (v as f32).clamp(0.0, 1.0);
				match idx {
					0 => guard.r = f,
					1 => guard.g = f,
					_ => guard.b = f,
				}
				cb_c(*guard);
			})
			.build();
		tree.insert_child(rgb_row, spin);
	}

	if show_alpha {
		let cur = Arc::clone(&current);
		let cb_a = Arc::clone(&cb);
		let spin = FloatSpinBox::builder()
			.title("A")
			.value(initial.a as f64)
			.range(0.0, 1.0)
			.step(0.02)
			.decimals(2)
			.on_changed(move |v: f64| {
				let mut guard = cur.lock().unwrap();
				guard.a = (v as f32).clamp(0.0, 1.0);
				cb_a(*guard);
			})
			.build();
		tree.insert_child(rgb_row, spin);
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


#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn color_hsv_and_hex_roundtrip() {
		let c = ColorValue {
			r: 0.25,
			g: 0.75,
			b: 0.5,
			a: 0.8,
			intensity: 2.5,
		};
		let (h, s, v) = c.to_hsv();
		let back = ColorValue::from_hsv(h, s, v, c.a, c.intensity);
		assert!((back.r - c.r).abs() < 1e-5);
		assert!((back.g - c.g).abs() < 1e-5);
		assert!((back.b - c.b).abs() < 1e-5);
		assert!((back.intensity - 2.5).abs() < 1e-6);

		let hex = c.to_hex(true);
		let parsed = ColorValue::from_hex(&hex, 2.5).expect("valid hex");
		assert!((parsed.r - c.r).abs() < 0.01);
		assert!((parsed.g - c.g).abs() < 0.01);
		assert!((parsed.b - c.b).abs() < 0.01);
		assert!((parsed.a - c.a).abs() < 0.01);
		assert!(ColorValue::from_hex("not-hex", 1.0).is_none());
	}
}
