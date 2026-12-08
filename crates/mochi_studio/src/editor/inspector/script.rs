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
use super::fields::{insert_file_drop_field, insert_remove_component_button, insert_section, insert_switch_field};


pub fn build_script_section(tree: &mut UiTree, parent: ObjectID, entity: &RawEntity, state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue) {
	let Some((path, is_active)) = entity.components.iter().find_map(|c| match c {
		RawComponent::Script { path, is_active } => Some((path.clone(), *is_active)),
		_ => None,
	}) else {
		return;
	};
	let sec = insert_section(tree, parent, "Script", true);

	insert_file_drop_field(
		tree,
		sec,
		"Script Yolu",
		mochi_nimbus::AssetKind::Script,
		path,
		false,
		Arc::clone(state),
		tasks.clone(),
		|e, _idx, _vp, val| {
			for c in &mut e.components {
				if let RawComponent::Script { path, .. } = c {
					*path = val.clone();
				}
			}
		},
	);

	insert_switch_field(
		tree,
		sec,
		"Aktif",
		is_active,
		Arc::clone(state),
		tasks.clone(),
		|e, _idx, _vp, checked| {
			for c in &mut e.components {
				if let RawComponent::Script { is_active, .. } = c {
					*is_active = checked;
				}
			}
		},
	);

	insert_remove_component_button(tree, sec, "Script", false, Arc::clone(state), tasks.clone(), |e| {
		e.components.retain(|c| !matches!(c, RawComponent::Script { .. }));
	});
}
