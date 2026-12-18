// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::sync::{Arc, Mutex};

use mochi_files::mscene_raw::{RawComponent, RawEntity};
use nimbus::core::{ObjectID, TaskQueue, UiTree};

use super::super::state::EditorState;
use super::fields::{insert_float_field, insert_remove_component_button, insert_section, insert_switch_field, insert_vec4_field};


pub(super) fn build_camera_section(tree: &mut UiTree, parent: ObjectID, entity: &RawEntity, state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue) {
	let Some((fov_deg, near, far, is_active, clear_color)) = entity.components.iter().find_map(|c| match *c {
		RawComponent::Camera {
			fov_deg,
			near,
			far,
			is_active,
			clear_color,
		} => Some((fov_deg, near, far, is_active, clear_color)),
		_ => None,
	}) else {
		return;
	};
	let sec = insert_section(tree, parent, "Camera", true);

	insert_float_field(
		tree,
		sec,
		"FOV",
		fov_deg,
		10.0,
		160.0,
		1.0,
		"°",
		Arc::clone(state),
		tasks.clone(),
		|e, _idx, _vp, val| {
			for c in &mut e.components {
				if let RawComponent::Camera { fov_deg, .. } = c {
					*fov_deg = val.clamp(10.0, 160.0);
				}
			}
		},
	);

	insert_float_field(
		tree,
		sec,
		"Near Clip",
		near,
		0.001,
		100.0,
		0.05,
		"",
		Arc::clone(state),
		tasks.clone(),
		|e, _idx, _vp, val| {
			for c in &mut e.components {
				if let RawComponent::Camera { near, .. } = c {
					*near = val.max(0.001);
				}
			}
		},
	);

	insert_float_field(
		tree,
		sec,
		"Far Clip",
		far,
		1.0,
		100_000.0,
		10.0,
		"",
		Arc::clone(state),
		tasks.clone(),
		|e, _idx, _vp, val| {
			for c in &mut e.components {
				if let RawComponent::Camera { far, .. } = c {
					*far = val.max(1.0);
				}
			}
		},
	);

	insert_vec4_field(
		tree,
		sec,
		"Clear Color (RGBA)",
		clear_color,
		[0.1, 0.15, 0.25, 1.0],
		0.02,
		Some(0.0),
		Some(1.0),
		Arc::clone(state),
		tasks.clone(),
		|e, _idx, _vp, val| {
			for c in &mut e.components {
				if let RawComponent::Camera { clear_color, .. } = c {
					*clear_color = val;
				}
			}
		},
	);

	insert_switch_field(
		tree,
		sec,
		"Active Camera",
		is_active,
		Arc::clone(state),
		tasks.clone(),
		|e, _idx, _vp, checked| {
			for c in &mut e.components {
				if let RawComponent::Camera { is_active, .. } = c {
					*is_active = checked;
				}
			}
		},
	);

	insert_remove_component_button(tree, sec, "Camera", false, Arc::clone(state), tasks.clone(), |e| {
		e.components.retain(|c| !matches!(c, RawComponent::Camera { .. }));
	});
}
