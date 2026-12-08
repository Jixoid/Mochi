// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use std::sync::{Arc, Mutex};

use mochi_files::mscene_raw::{RawComponent, RawEntity};
use nimbus::core::{ObjectID, TaskQueue, UiTree};

use super::super::state::EditorState;
use super::fields::{insert_float_field, insert_remove_component_button, insert_section, insert_switch_field, insert_vec4_field};


pub fn build_camera_section(tree: &mut UiTree, parent: ObjectID, entity: &RawEntity, state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue) {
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
	let sec = insert_section(tree, parent, "Kamera", true);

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
		"Aktif Kamera",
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

	insert_remove_component_button(tree, sec, "Kamera", false, Arc::clone(state), tasks.clone(), |e| {
		e.components.retain(|c| !matches!(c, RawComponent::Camera { .. }));
	});
}
