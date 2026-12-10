// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use std::sync::{Arc, Mutex};

use mochi_files::mscene::CharacterControllerDesc;
use mochi_files::mscene_raw::{RawComponent, RawEntity};
use nimbus::core::{ObjectID, TaskQueue, UiTree};

use crate::viewport_renderer::ViewportController;

use super::super::state::EditorState;
use super::fields::{insert_float_field, insert_remove_component_button, insert_section};


pub(super) fn build_character_controller_section(
	tree: &mut UiTree,
	parent: ObjectID,
	entity: &RawEntity,
	state: &Arc<Mutex<EditorState>>,
	tasks: &TaskQueue,
) {
	let Some(d) = entity.components.iter().find_map(RawComponent::to_character_controller_desc) else {
		return;
	};
	let sec = insert_section(tree, parent, "Character Controller", true);

	let float =
		|tree: &mut UiTree, label: &str, value: f32, range: (f64, f64, f64), suffix: &str, set: fn(&mut CharacterControllerDesc, f32)| {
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
				move |e, idx, vp, v| edit_desc(e, idx, vp, |d| set(d, v)),
			);
		};
	float(tree, "Yükseklik", d.height, (0.1, 10.0, 0.05), " m", |d, v| d.height = v.max(0.1));
	float(tree, "Yarıçap", d.radius, (0.05, 5.0, 0.01), " m", |d, v| d.radius = v.max(0.05));
	float(tree, "Maks. Eğim", d.max_slope_deg, (0.0, 89.0, 1.0), "°", |d, v| {
		d.max_slope_deg = v.clamp(0.0, 89.0)
	});
	float(tree, "Basamak Yüksekliği", d.step_height, (0.0, 2.0, 0.05), " m", |d, v| {
		d.step_height = v.max(0.0)
	});
	float(
		tree,
		"Deri Kalınlığı (Skin)",
		d.skin_width,
		(0.001, 0.2, 0.005),
		" m",
		|d, v| d.skin_width = v.clamp(0.001, 0.2),
	);

	insert_remove_component_button(tree, sec, "Character Controller", true, Arc::clone(state), tasks.clone(), |e| {
		e.components.retain(|c| !matches!(c, RawComponent::CharacterController { .. }));
	});
}


fn edit_desc(e: &mut RawEntity, idx: usize, vp: &ViewportController, f: impl FnOnce(&mut CharacterControllerDesc)) {
	for c in &mut e.components {
		if let Some(mut d) = c.to_character_controller_desc() {
			f(&mut d);
			vp.update_character_controller(idx, d);
			*c = RawComponent::from_character_controller_desc(&d);
			return;
		}
	}
}
