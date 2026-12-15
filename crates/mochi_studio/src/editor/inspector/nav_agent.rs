// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::sync::{Arc, Mutex};

use mochi_files::mscene::NavAgentDesc;
use mochi_files::mscene_raw::{RawComponent, RawEntity};
use nimbus::core::{ObjectID, TaskQueue, UiTree};

use super::super::state::EditorState;
use super::fields::{insert_float_field, insert_label, insert_remove_component_button, insert_section, insert_switch_field};


pub(super) fn build_nav_agent_section(
	tree: &mut UiTree,
	parent: ObjectID,
	entity: &RawEntity,
	state: &Arc<Mutex<EditorState>>,
	tasks: &TaskQueue,
) {
	let Some(d) = entity.components.iter().find_map(RawComponent::to_nav_agent_desc) else {
		return;
	};
	let sec = insert_section(tree, parent, "NavMesh Agent", true);

	let float = |tree: &mut UiTree, label: &str, value: f32, range: (f64, f64, f64), suffix: &str, set: fn(&mut NavAgentDesc, f32)| {
		insert_float_field(
			tree,
			sec,
			label,
			value,
			range.0,
			range.1,
			range.2,
			suffix,
			Arc::clone(state),
			tasks.clone(),
			move |e, _, _, v| edit_desc(e, |d| set(d, v)),
		);
	};
	float(tree, "Radius", d.radius, (0.05, 5.0, 0.05), " m", |d, v| d.radius = v.max(0.05));
	float(tree, "Height", d.height, (0.1, 10.0, 0.1), " m", |d, v| d.height = v.max(0.1));
	float(tree, "Max Speed", d.max_speed, (0.0, 50.0, 0.1), " m/s", |d, v| d.max_speed = v.max(0.0));
	float(tree, "Max Acceleration", d.max_acceleration, (0.0, 100.0, 0.5), " m/s²", |d, v| {
		d.max_acceleration = v.max(0.0)
	});
	float(tree, "Separation Weight", d.separation_weight, (0.0, 10.0, 0.1), "", |d, v| {
		d.separation_weight = v.max(0.0)
	});
	float(tree, "Avoidance Quality (0-3)", d.avoidance_quality as f32, (0.0, 3.0, 1.0), "", |d, v| {
		d.avoidance_quality = v.round().clamp(0.0, 3.0) as u8
	});
	float(tree, "Stopping Distance", d.stopping_distance, (0.0, 10.0, 0.05), " m", |d, v| {
		d.stopping_distance = v.max(0.0)
	});
	insert_switch_field(tree, sec, "Face Movement Direction", d.face_movement, Arc::clone(state), tasks.clone(), |e, _, _, v| {
		edit_desc(e, |d| d.face_movement = v)
	});
	insert_label(
		tree,
		sec,
		"Navigation must be enabled in the scene. If a Character Controller is present, movement is driven through it.",
	);

	insert_remove_component_button(tree, sec, "NavMesh Agent", false, Arc::clone(state), tasks.clone(), |e| {
		e.components.retain(|c| !matches!(c, RawComponent::NavAgent { .. }));
	});
}


fn edit_desc(e: &mut RawEntity, f: impl FnOnce(&mut NavAgentDesc)) {
	for c in &mut e.components {
		if let Some(mut d) = c.to_nav_agent_desc() {
			f(&mut d);
			*c = RawComponent::from_nav_agent_desc(&d);
			return;
		}
	}
}
