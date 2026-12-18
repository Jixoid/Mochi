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


pub(super) fn build_mesh_section(tree: &mut UiTree, parent: ObjectID, entity: &RawEntity, state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue) {
	let Some((asset, is_visible, cast_shadows, material_override)) = entity.components.iter().find_map(|c| match c {
		RawComponent::Mesh {
			asset,
			is_visible,
			cast_shadows,
			material_override,
		} => Some((asset.clone(), *is_visible, *cast_shadows, material_override.clone().unwrap_or_default())),
		_ => None,
	}) else {
		return;
	};
	let sec = insert_section(tree, parent, "Mesh Renderer", true);

	insert_file_drop_field(
		tree,
		sec,
		"Mesh Asset",
		mochi_nimbus::AssetKind::Material,
		asset,
		true,
		Arc::clone(state),
		tasks.clone(),
		|e, _idx, _vp, val| {
			for c in &mut e.components {
				if let RawComponent::Mesh { asset, .. } = c {
					*asset = val.clone();
				}
			}
		},
	);

	insert_file_drop_field(
		tree,
		sec,
		"Material Override (.masset.ron)",
		mochi_nimbus::AssetKind::Material,
		material_override,
		true,
		Arc::clone(state),
		tasks.clone(),
		|e, _idx, _vp, val| {
			for c in &mut e.components {
				if let RawComponent::Mesh { material_override, .. } = c {
					let trimmed = val.trim();
					*material_override = (!trimmed.is_empty()).then(|| trimmed.to_string());
				}
			}
		},
	);

	insert_switch_field(
		tree,
		sec,
		"Visible",
		is_visible,
		Arc::clone(state),
		tasks.clone(),
		|e, idx, vp, checked| {
			for c in &mut e.components {
				if let RawComponent::Mesh {
					is_visible, cast_shadows, ..
				} = c
				{
					*is_visible = checked;
					vp.update_mesh_flags(idx, *is_visible, *cast_shadows);
				}
			}
		},
	);

	insert_switch_field(
		tree,
		sec,
		"Cast Shadows",
		cast_shadows,
		Arc::clone(state),
		tasks.clone(),
		|e, idx, vp, checked| {
			for c in &mut e.components {
				if let RawComponent::Mesh {
					is_visible, cast_shadows, ..
				} = c
				{
					*cast_shadows = checked;
					vp.update_mesh_flags(idx, *is_visible, *cast_shadows);
				}
			}
		},
	);

	insert_remove_component_button(tree, sec, "Mesh Renderer", true, Arc::clone(state), tasks.clone(), |e| {
		e.components.retain(|c| !matches!(c, RawComponent::Mesh { .. }));
	});
}
