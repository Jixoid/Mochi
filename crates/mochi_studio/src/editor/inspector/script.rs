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
use super::fields::{insert_file_drop_field, insert_remove_component_button, insert_section, insert_switch_field};


fn nth_script(e: &mut RawEntity, n: usize) -> Option<(&mut String, &mut bool)> {
	e.components
		.iter_mut()
		.filter_map(|c| match c {
			RawComponent::Script { path, is_active } => Some((path, is_active)),
			_ => None,
		})
		.nth(n)
}

pub(super) fn build_script_section(tree: &mut UiTree, parent: ObjectID, entity: &RawEntity, state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue) {
	let scripts: Vec<(String, bool)> = entity
		.components
		.iter()
		.filter_map(|c| match c {
			RawComponent::Script { path, is_active } => Some((path.clone(), *is_active)),
			_ => None,
		})
		.collect();
	let count = scripts.len();

	for (n, (path, is_active)) in scripts.into_iter().enumerate() {
		let title = if count > 1 {
			format!("Script #{}", n + 1)
		} else {
			"Script".to_string()
		};
		let sec = insert_section(tree, parent, &title, true);

		insert_file_drop_field(
			tree,
			sec,
			"Script Path",
			mochi_nimbus::AssetKind::Script,
			path,
			false,
			Arc::clone(state),
			tasks.clone(),
			move |e, _idx, _vp, val| {
				if let Some((path, _)) = nth_script(e, n) {
					*path = val.clone();
				}
			},
		);

		insert_switch_field(
			tree,
			sec,
			"Enabled",
			is_active,
			Arc::clone(state),
			tasks.clone(),
			move |e, _idx, _vp, checked| {
				if let Some((_, is_active)) = nth_script(e, n) {
					*is_active = checked;
				}
			},
		);

		insert_remove_component_button(tree, sec, "Script", false, Arc::clone(state), tasks.clone(), move |e| {
			let mut seen = 0usize;
			e.components.retain(|c| {
				if !matches!(c, RawComponent::Script { .. }) {
					return true;
				}
				let keep = seen != n;
				seen += 1;
				keep
			});
		});
	}
}
