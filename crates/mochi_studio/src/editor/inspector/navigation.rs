// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::sync::{Arc, Mutex};

use mochi_files::mnav::{NavGeometrySource, NavSettings};
use mochi_files::mscene::MSceneReader;
use nimbus::core::{Anchor, ObjectID, TaskQueue, UiTree};
use nimbus::ui::{Button, ButtonVariant, ComboBox, FloatSpinBox, Switch};

use super::super::console::push_console_log;
use super::super::state::EditorState;
use super::super::viewport::update_header_and_status;
use super::fields::{insert_label, insert_section};
use super::rebuild_inspector;


const SOURCES: [(NavGeometrySource, &str); 3] = [
	(NavGeometrySource::Both, "Mesh + Collider"),
	(NavGeometrySource::Meshes, "Yalnızca Mesh"),
	(NavGeometrySource::Colliders, "Yalnızca Collider"),
];


fn edit_nav(state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue, edit: impl FnOnce(&mut NavSettings)) {
	{
		let mut guard = state.lock().unwrap();
		if let Some(nav) = guard.scene.settings.navigation.as_mut() {
			edit(nav);
			guard.dirty = true;
		}
	}
	let state_inner = Arc::clone(state);
	tasks.push_tree(move |tree| update_header_and_status(tree, &state_inner, None));
}

/// Scene-level navigation settings (shown when no entity is selected).
pub(super) fn build_scene_navigation_section(tree: &mut UiTree, parent: ObjectID, state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue) {
	let (settings, baked) = {
		let guard = state.lock().unwrap();
		(guard.scene.settings.navigation.clone(), guard.navmesh_path().is_file())
	};
	let sec = insert_section(tree, parent, "Navigasyon (NavMesh)", false);

	{
		let state = Arc::clone(state);
		let tasks = tasks.clone();
		let id = tree.insert_child(
			sec,
			Switch::builder()
				.text("NavMesh Etkin")
				.checked(settings.is_some())
				.on_changed(move |on: bool| {
					{
						let mut guard = state.lock().unwrap();
						guard.scene.settings.navigation = on.then(NavSettings::default);
						guard.dirty = true;
					}
					let state_inner = Arc::clone(&state);
					let tasks_inner = tasks.clone();
					tasks.push_tree(move |tree| {
						update_header_and_status(tree, &state_inner, None);
						rebuild_inspector(tree, &state_inner, &tasks_inner);
					});
				})
				.build(),
		);
		tree.set_anchor(id, Some(Anchor::TopFill));
	}

	let Some(nav) = settings else {
		insert_label(tree, sec, "Etkinleştirildiğinde `mochi compile` statik geometriden navmesh pişirir.");
		return;
	};

	let float = |tree: &mut UiTree, label: &str, value: f32, range: (f64, f64, f64), suffix: &str, set: fn(&mut NavSettings, f32)| {
		let state = Arc::clone(state);
		let tasks = tasks.clone();
		let id = tree.insert_child(
			sec,
			FloatSpinBox::builder()
				.title(label)
				.value(value as f64)
				.range(range.0, range.1)
				.step(range.2)
				.decimals(2)
				.suffix(suffix)
				.on_changed(move |v: f64| edit_nav(&state, &tasks, |n| set(n, v as f32)))
				.build(),
		);
		tree.set_anchor(id, Some(Anchor::TopFill));
	};
	float(tree, "Ajan Yarıçapı", nav.agent_radius, (0.05, 5.0, 0.05), " m", |n, v| n.agent_radius = v);
	float(tree, "Ajan Yüksekliği", nav.agent_height, (0.2, 10.0, 0.1), " m", |n, v| n.agent_height = v);
	float(tree, "Maks. Basamak", nav.agent_max_climb, (0.0, 5.0, 0.05), " m", |n, v| n.agent_max_climb = v);
	float(tree, "Maks. Eğim", nav.agent_max_slope_deg, (0.0, 89.0, 1.0), "°", |n, v| n.agent_max_slope_deg = v);
	float(tree, "Hücre Boyutu", nav.cell_size, (0.05, 2.0, 0.05), " m", |n, v| n.cell_size = v);
	float(tree, "Hücre Yüksekliği", nav.cell_height, (0.05, 2.0, 0.05), " m", |n, v| n.cell_height = v);

	{
		let state = Arc::clone(state);
		let tasks = tasks.clone();
		let id = tree.insert_child(
			sec,
			ComboBox::builder()
				.title("Geometri Kaynağı")
				.items(SOURCES.iter().map(|(_, l)| *l))
				.selected(SOURCES.iter().position(|(s, _)| *s == nav.source).unwrap_or(0))
				.on_changed(move |i: usize, _: String| {
					if let Some(&(source, _)) = SOURCES.get(i) {
						edit_nav(&state, &tasks, |n| n.source = source);
					}
				})
				.build(),
		);
		tree.set_anchor(id, Some(Anchor::TopFill));
	}

	{
		let state = Arc::clone(state);
		let tasks = tasks.clone();
		let id = tree.insert_child(
			sec,
			Switch::builder()
				.text("Çalışma Zamanında Yeniden İnşa")
				.checked(nav.runtime_rebuild)
				.on_changed(move |on: bool| edit_nav(&state, &tasks, |n| n.runtime_rebuild = on))
				.build(),
		);
		tree.set_anchor(id, Some(Anchor::TopFill));
	}
	insert_label(tree, sec, "Geometriyi .mnav'da saklar (NavMesh Engeli olan sahnelerde otomatik açılır).");

	{
		let state = Arc::clone(state);
		let tasks = tasks.clone();
		let id = tree.insert_child(
			sec,
			Button::builder()
				.text("NavMesh'i Pişir")
				.variant(ButtonVariant::Filled)
				.on_click(move || bake_navmesh(&state, &tasks))
				.build(),
		);
		tree.set_anchor(id, Some(Anchor::TopFill));
	}
	insert_label(
		tree,
		sec,
		if baked { "Pişirilmiş navmesh mevcut (target/)." } else { "Henüz pişirilmedi." },
	);
}


/// Bakes the open scene's navmesh on a worker thread from its in-memory state and shows it in the viewport.
/// Uses the cooked assets in `target/` (the viewport cooks them when the scene opens).
pub fn bake_navmesh(state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue) {
	let (scene, project_dir, scene_dir, out_path) = {
		let guard = state.lock().unwrap();
		(
			guard.scene.clone(),
			guard.entry.project_dir.clone(),
			guard.entry.scene_path.parent().map(|p| p.to_path_buf()).unwrap_or_default(),
			guard.navmesh_path(),
		)
	};
	let state = Arc::clone(state);
	let tasks = tasks.clone();
	{
		let st = Arc::clone(&state);
		tasks.push_tree(move |tree| push_console_log(tree, &st, "INFO", "NavMesh pişiriliyor…"));
	}
	std::thread::spawn(move || {
		let result = (|| -> Result<(Vec<u8>, usize, usize), String> {
			let cooked = scene.compile(&project_dir, &scene_dir).map_err(|e| format!("Sahne derlenemedi: {e}"))?;
			let reader = MSceneReader::load(&cooked).map_err(|e| format!("Sahne okunamadı: {e:?}"))?;
			let mut settings = reader
				.data()
				.settings
				.navigation
				.clone()
				.ok_or_else(|| "Bu sahnede navigasyon kapalı".to_string())?;
			settings.runtime_rebuild |= mochi::nav::scene_has_obstacles(reader.data());
			let target = project_dir.join("target");
			let geometry = mochi::nav::gather_scene_geometry(reader.data(), settings.source, |p| std::fs::read(target.join(p)).ok());
			let links = mochi::nav::gather_scene_links(reader.data());
			let data = mochi::nav::bake_with_links(&geometry, &settings, &links).map_err(|e| match e {
				mochi::nav::NavError::NoGeometry => "Statik yürünebilir geometri bulunamadı (statik mesh veya collider ekleyin)".to_string(),
				e => format!("NavMesh pişirilemedi: {e}"),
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
				push_console_log(tree, &state, "INFO", &format!("NavMesh pişirildi: {tiles} tile, {tris} giriş üçgeni"));
			}
			Err(e) => push_console_log(tree, &state, "ERROR", &e),
		});
	});
}
