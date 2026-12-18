// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use nimbus::core::{Anchor, ObjectID, UiTree};
use nimbus::math::Color;
use nimbus::theme::{DColor, MonetRole};
use nimbus::ui::{Collapsible, Text, VBox};


pub fn insert_section(tree: &mut UiTree, parent: ObjectID, title: &str, expanded: bool) -> ObjectID {
	let col_id = tree.insert_child(
		parent,
		Collapsible::builder()
			.title(title)
			.expanded(expanded)
			.spacing(6.0)
			.paddings(8.0)
			.corner_radius(6.0)
			.build(),
	);
	tree.set_anchor(col_id, Some(Anchor::TopFill));

	let vbox_id = tree.insert_child(col_id, VBox::builder().spacing(6.0).color(Color::TRANSPARENT).build());
	tree.set_anchor(vbox_id, Some(Anchor::TopFill));
	vbox_id
}


pub fn insert_label(tree: &mut UiTree, parent: ObjectID, label: &str) {
	tree.insert_child(
		parent,
		Text::builder()
			.text(label)
			.font_size(12.0)
			.color(DColor::from(MonetRole::OnSurfaceVariant))
			.build(),
	);
}


pub fn quat_to_euler_deg(q: [f32; 4]) -> [f32; 3] {
	let (x, y, z, w) = (q[0], q[1], q[2], q[3]);
	let sinr_cosp = 2.0 * (w * x + y * z);
	let cosr_cosp = 1.0 - 2.0 * (x * x + y * y);
	let pitch = sinr_cosp.atan2(cosr_cosp);

	let sinp = (2.0 * (w * y - z * x)).clamp(-1.0, 1.0);
	let yaw = sinp.asin();

	let siny_cosp = 2.0 * (w * z + x * y);
	let cosy_cosp = 1.0 - 2.0 * (y * y + z * z);
	let roll = siny_cosp.atan2(cosy_cosp);

	[pitch.to_degrees(), yaw.to_degrees(), roll.to_degrees()]
}


pub fn euler_deg_to_quat(euler_deg: [f32; 3]) -> [f32; 4] {
	let (hr, hp, hy) = (
		euler_deg[0].to_radians() * 0.5,
		euler_deg[1].to_radians() * 0.5,
		euler_deg[2].to_radians() * 0.5,
	);
	let (sr, cr) = hr.sin_cos();
	let (sp, cp) = hp.sin_cos();
	let (sy, cy) = hy.sin_cos();

	let w = cr * cp * cy + sr * sp * sy;
	let x = sr * cp * cy - cr * sp * sy;
	let y = cr * sp * cy + sr * cp * sy;
	let z = cr * cp * sy - sr * sp * cy;
	let len = (x * x + y * y + z * z + w * w).sqrt().max(1e-6);
	[x / len, y / len, z / len, w / len]
}
