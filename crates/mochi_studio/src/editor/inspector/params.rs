// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use mochi_files::params::{ParamValue, ShaderParam};
use mochi_nimbus::ColorValue;
use nimbus::core::{Anchor, ObjectID, PropertyValue, UiTree};
use nimbus::ext::inspector::{Vec2Edit, Vec3Edit, Vec4Edit};
use nimbus::ui::Switch;

use super::fields::insert_label;
use super::reflect_ui::{floats, spin, title_case};


/// The widget of a shader parameter. `set` gets the new value, and whether it was picked at once (`false` while it is
/// dragged or typed).
pub fn param_field(
	tree: &mut UiTree,
	parent: ObjectID,
	param: &ShaderParam,
	current: [f32; 4],
	set: impl Fn([f32; 4], bool) + Send + Sync + 'static,
) {
	let label = title_case(&param.name);
	let (lo, hi) = param.range.unwrap_or((-1.0e6, 1.0e6));
	let (min, max) = param.range.map_or((None, None), |(lo, hi)| (Some(lo), Some(hi)));
	match param.value {
		ParamValue::Float(_) => {
			let step = param.range.map_or(0.05, |(lo, hi)| ((hi - lo) / 100.0) as f64);
			spin(tree, parent, &label, current[0] as f64, (lo as f64, hi as f64), step, 3, move |v| set([v as f32, 0.0, 0.0, 0.0], false));
		}
		ParamValue::Int(_) => {
			spin(tree, parent, &label, current[0].round() as f64, (lo as f64, hi as f64), 1.0, 0, move |v| {
				set([v.round() as f32, 0.0, 0.0, 0.0], false)
			});
		}
		ParamValue::Bool(_) => {
			tree.insert_child(
				parent,
				Switch::builder()
					.text(label)
					.checked(current[0] != 0.0)
					.on_changed(move |on: bool| set([if on { 1.0 } else { 0.0 }, 0.0, 0.0, 0.0], true))
					.build(),
			);
		}
		ParamValue::Color(_) => {
			let [r, g, b, a] = current;
			let initial = ColorValue { r, g, b, a, intensity: 1.0 };
			mochi_nimbus::insert_color_picker(tree, parent, &label, initial, true, false, move |c: ColorValue| {
				set([c.r, c.g, c.b, c.a], false)
			});
		}
		ParamValue::Vec2(_) => {
			insert_label(tree, parent, &label);
			let mut edit = Vec2Edit::new([current[0], current[1]]).with_step(0.05).with_on_changed(move |args: &[PropertyValue]| {
				if let Some([x, y]) = floats::<2>(args) {
					set([x, y, 0.0, 0.0], false);
				}
			});
			(edit.min, edit.max) = (min, max);
			let id = tree.insert_child(parent, edit);
			tree.set_anchor(id, Some(Anchor::TopFill));
		}
		ParamValue::Vec3(_) => {
			insert_label(tree, parent, &label);
			let mut edit = Vec3Edit::new([current[0], current[1], current[2]]).with_step(0.05).with_on_changed(move |args: &[PropertyValue]| {
				if let Some([x, y, z]) = floats::<3>(args) {
					set([x, y, z, 0.0], false);
				}
			});
			(edit.min, edit.max) = (min, max);
			let id = tree.insert_child(parent, edit);
			tree.set_anchor(id, Some(Anchor::TopFill));
		}
		ParamValue::Vec4(_) => {
			insert_label(tree, parent, &label);
			let mut edit = Vec4Edit::new(current).with_step(0.05).with_on_changed(move |args: &[PropertyValue]| {
				if let Some(v) = floats::<4>(args) {
					set(v, false);
				}
			});
			(edit.min, edit.max) = (min, max);
			let id = tree.insert_child(parent, edit);
			tree.set_anchor(id, Some(Anchor::TopFill));
		}
	}
}
