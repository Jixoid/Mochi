// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::sync::{Arc, Mutex};

use nimbus::core::{Anchor, ObjectID, TaskQueue, UiTree};
use nimbus::ui::{Button, ButtonVariant};

use super::super::console::push_console_log;
use super::super::state::EditorState;
use super::fields::insert_label;


/// The bake button and state under the `Navigation` component.
pub(super) fn build_bake_row(tree: &mut UiTree, parent: ObjectID, state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue) {
	let baked = state.lock().unwrap().navmesh_path().is_file();
	let state = Arc::clone(state);
	let tasks = tasks.clone();
	let id = tree.insert_child(
		parent,
		Button::builder()
			.text("Bake NavMesh")
			.variant(ButtonVariant::Filled)
			.on_click(move || bake_navmesh(&state, &tasks))
			.build(),
	);
	tree.set_anchor(id, Some(Anchor::TopFill));
	insert_label(tree, parent, if baked { "Baked navmesh available (target/)." } else { "Not baked yet." });
}


/// Bakes the open scene's navmesh on a worker thread from its in-memory state and shows it in the viewport.
/// Uses the cooked assets in `target/` (the viewport cooks them when the scene opens).
pub fn bake_navmesh(state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue) {
	let (scene, project_dir, out_path) = {
		let guard = state.lock().unwrap();
		(guard.scene.clone(), guard.entry.project_dir.clone(), guard.navmesh_path())
	};
	let state = Arc::clone(state);
	let tasks = tasks.clone();
	{
		let st = Arc::clone(&state);
		tasks.push_tree(move |tree| push_console_log(tree, &st, "INFO", "Baking NavMesh…"));
	}
	std::thread::spawn(move || {
		let result = (|| -> Result<(Vec<u8>, usize, usize), String> {
			let mut settings = mochi::nav::scene_nav_settings(&scene)
				.ok_or_else(|| "Add a Navigation component to the Environment entity to bake a navmesh".to_string())?;
			settings.runtime_rebuild |= mochi::nav::scene_has_obstacles(&scene);
			let target = project_dir.join("target");
			let geometry = mochi::nav::gather_scene_geometry(&scene, settings.source, |p| std::fs::read(target.join(p)).ok());
			let links = mochi::nav::gather_scene_links(&scene);
			let data = mochi::nav::bake_with_links(&geometry, &settings, &links).map_err(|e| match e {
				mochi::nav::NavError::NoGeometry => "No static walkable geometry found (add a static mesh or collider)".to_string(),
				e => format!("Failed to bake NavMesh: {e}"),
			})?;
			let bytes = data.to_bytes();
			if let Some(dir) = out_path.parent() {
				std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
			}
			std::fs::write(&out_path, &bytes).map_err(|e| format!("{}: {e}", out_path.display()))?;
			Ok((bytes, data.tiles.len(), geometry.triangles.len()))
		})();

		tasks.push_tree(move |tree| match result {
			Ok((bytes, tiles, tris)) => {
				{
					let mut guard = state.lock().unwrap();
					guard.overlays.show_navmesh = true;
					let opts = guard.overlays;
					guard.vp_ctrl.set_overlays(opts);
					guard.vp_ctrl.set_navmesh(Some(bytes));
				}
				push_console_log(tree, &state, "INFO", &format!("NavMesh baked: {tiles} tiles, {tris} input triangles"));
			}
			Err(e) => push_console_log(tree, &state, "ERROR", &e),
		});
	});
}
