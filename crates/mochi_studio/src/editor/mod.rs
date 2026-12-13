// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


pub mod asset_browser;
pub mod commands;
pub mod console;
pub mod export;
pub mod hdri_import;
pub mod hierarchy;
pub mod hot_reload;
pub mod inspector;
pub mod material_editor;
pub mod profiler;
pub mod project_settings;
pub mod shader_builder;
pub mod state;
pub mod viewport;
pub mod viewport_modes;

use std::sync::{Arc, Mutex};

use mochi_files::mscene_raw::{RawScene, RawTransform};
use nimbus::core::{MethodTable, TaskQueue, UiTree};
use nimbus::math::Color;
use nimbus::theme::{Monet, RadiusTokens, Theme};
use nimbus::ui::{Button, ButtonVariant, Toast, ToastKind, TreeView};
use nimbus::ext::gizmo::{CameraViewPreset, GizmoMode, GizmoSpace, TransformGizmo};

#[cfg(not(target_os = "android"))]
use crate::projects;
use crate::projects::{LaunchOptions, SceneEntry};
use crate::scene_overlays::ViewportOverlayOptions;
use crate::viewport_renderer::ViewportController;

use asset_browser::populate_asset_browser;
use commands::{add_entity_preset, delete_selected_entity, duplicate_selected_entity, redo, save_scene, undo};
use console::push_console_log;
use hierarchy::rebuild_hierarchy;
use inspector::rebuild_inspector;
#[cfg(target_os = "android")]
use project_settings::open_project_settings_dialog;
#[cfg(not(target_os = "android"))]
use project_settings::open_project_settings_window;
use project_settings::{load_project_config, open_about_dialog};
use state::{CameraDragMode, EditorIds, EditorState, EntityPreset, HistoryStack, OrbitCameraState, entity_display_name, pick_entity_from_scene};
use viewport::{focus_selected_entity, sync_gizmo_camera, sync_gizmo_from_selection, update_header_and_status, update_viewport_hud};


mod methods;
use methods::build_editor_methods;

#[allow(clippy::too_many_arguments)]
pub fn open_editor(
	tree: &mut UiTree,
	entry: SceneEntry,
	launch_options: Arc<Mutex<LaunchOptions>>,
	vp_ctrl: ViewportController,
	theme: Theme,
	tasks: TaskQueue,
	app_tasks: TaskQueue,
	on_back: Arc<dyn Fn() + Send + Sync>,
) {
	let (scene, initial_status) = match std::fs::read_to_string(&entry.scene_path)
		.map_err(|e| format!("{e}"))
		.and_then(|s| ron::from_str::<RawScene>(&s).map_err(|e| format!("{e}")))
	{
		Ok(asset) => {
			let msg = format!("Yüklendi: {} ({} nesne)", entry.display_path, asset.entities.len());
			(asset, msg)
		}
		Err(err) => {
			let fallback = RawScene {
				name: entry.title.clone(),
				..Default::default()
			};
			(fallback, format!("Sahne yükleme hatası: {err}"))
		}
	};

	let initial_selection = if scene.entities.is_empty() { None } else { Some(0) };
	let project_config = load_project_config(&entry.project_dir);

	let initial_tab = state::OpenSceneTab {
		entry: entry.clone(),
		scene: scene.clone(),
		selected_index: initial_selection,
		dirty: false,
		history: HistoryStack::default(),
		camera: OrbitCameraState::default(),
		dock_pane_id: None,
	};

	let state = Arc::new(Mutex::new(EditorState {
		ids: None,
		entry,
		project_config,
		scene,
		selected_index: initial_selection,
		dirty: false,
		is_playing: false,
		viewport_size: (0, 0),
		camera: OrbitCameraState::default(),
		theme,
		launch_options,
		vp_ctrl: vp_ctrl.clone(),
		history: HistoryStack::default(),
		add_component_choice: 0,
		overlays: ViewportOverlayOptions::default(),
		settings_window: None,
		open_scenes: vec![initial_tab],
		active_scene_tab: 0,
		profiler: Default::default(),
		component_clipboard: Vec::new(),
		shader_builder: Default::default(),
	}));

	let methods = build_editor_methods(Arc::clone(&state), tasks.clone(), app_tasks, on_back);

	clear_tree_roots(tree);
	let qdl_scene = match nimbus::qdl::load_into_tree(include_str!("../../design/editor.qdl"), tree, &theme, &methods) {
		Ok(scene) => scene,
		Err(e) => {
			eprintln!("[Mochi Studio] editor.qdl yüklenemedi: {e}");
			return;
		}
	};

	let ids = match extract_editor_ids(&qdl_scene) {
		Ok(ids) => ids,
		Err(e) => {
			eprintln!("[Mochi Studio] {e}");
			return;
		}
	};

	// Dock VFS into its own separate Bottom-Left split pane below Hierarchy (Godot layout)
	if let Some(dock) = tree.get_widget_mut::<nimbus::ext::dock::DockArea>(ids.dock_area) {
		dock
			.root
			.move_pane_to(ids.vfs_pane, ids.hierarchy_pane, nimbus::ext::dock::DockZone::Bottom);

		// Restore persisted dock layout if present
		let layout_file = state.lock().unwrap().entry.project_dir.join(".mochi_dock_layout.txt");
		if let Ok(txt) = std::fs::read_to_string(&layout_file)
			&& let Some(layout) = nimbus::ext::dock::DockLayout::deserialize(&txt)
		{
			dock.restore_layout(&layout, |name| match name {
				"hierarchy_pane" => Some(ids.hierarchy_pane),
				"vfs_pane" => Some(ids.vfs_pane),
				_ => None,
			});
		}
	}

	// Register global Nimbus keyboard shortcuts
	{
		let st = Arc::clone(&state);
		let tk = tasks.clone();
		tree.register_shortcut_str("Ctrl+S", move || commands::save_scene(&st, &tk));
	}
	{
		let st = Arc::clone(&state);
		let tk = tasks.clone();
		tree.register_shortcut_str("Ctrl+Z", move || commands::undo(&st, &tk));
	}
	{
		let st = Arc::clone(&state);
		let tk = tasks.clone();
		tree.register_shortcut_str("Ctrl+Y", move || commands::redo(&st, &tk));
	}
	{
		let st = Arc::clone(&state);
		let tk = tasks.clone();
		tree.register_shortcut_str("Ctrl+D", move || commands::duplicate_selected_entity(&st, &tk));
	}
	{
		let st = Arc::clone(&state);
		let tk = tasks.clone();
		tree.register_shortcut_str("Delete", move || commands::delete_selected_entity(&st, &tk));
	}

	{
		let mut guard = state.lock().unwrap();
		guard.ids = Some(ids);
		if let Some(first_tab) = guard.open_scenes.first_mut() {
			first_tab.dock_pane_id = Some(ids.initial_scene_pane);
		}
		let first_title = guard.entry.title.clone();
		if let Some(pane) = tree.get_widget_mut::<nimbus::ext::dock::DockPane>(ids.initial_scene_pane) {
			pane.title = first_title;
		}

		vp_ctrl.set_viewport_node(Some(ids.main_viewport));
		vp_ctrl.set_loading_node(Some(ids.viewport_loading));
		vp_ctrl.set_overlays(guard.overlays);
		vp_ctrl.set_selection(guard.selected_index);
		vp_ctrl.update_camera(
			guard.camera.yaw_deg,
			guard.camera.pitch_deg,
			guard.camera.distance,
			guard.camera.target,
		);
		guard.reload_viewport_scene();
	}

	{
		let state_tick = Arc::clone(&state);
		vp_ctrl.set_tick_callback(move |tree, dt| {
			{
				let mut guard = state_tick.lock().unwrap();
				if let Some(stats) = guard.vp_ctrl.take_frame_stats() {
					guard.profiler.push(stats);
				}
				if let Some(panel) = guard.ids.as_ref().map(|ids| ids.profiler_panel) {
					guard.profiler.refresh(tree, panel);
				}
			}
			let cam_update = {
				let mut guard = state_tick.lock().unwrap();
				if guard.camera.step_fly(dt) {
					let (yaw, pitch, dist, target) = (
						guard.camera.yaw_deg,
						guard.camera.pitch_deg,
						guard.camera.distance,
						guard.camera.target,
					);
					guard.vp_ctrl.update_camera(yaw, pitch, dist, target);
					true
				} else {
					false
				}
			};
			if cam_update {
				sync_gizmo_camera(tree, &state_tick, false);
				update_viewport_hud(tree, &state_tick);
				tree.needs_redraw = true;
			}
		});
	}

	update_header_and_status(tree, &state, Some(initial_status.clone()));
	push_console_log(tree, &state, "INFO", &initial_status);
	populate_asset_browser(tree, &state);
	rebuild_hierarchy(tree, &state);
	rebuild_inspector(tree, &state, &tasks);
	sync_gizmo_camera(tree, &state, false);
	sync_gizmo_from_selection(tree, &state);
	update_viewport_hud(tree, &state);
}


fn clear_tree_roots(tree: &mut UiTree) {
	let roots = tree.roots.clone();
	for root_id in roots {
		tree.remove(root_id);
	}
	tree.needs_layout = true;
	tree.needs_redraw = true;
}


fn extract_editor_ids(scene: &nimbus::qdl::QdlScene) -> Result<EditorIds, String> {
	let get = |name: &str| {
		scene
			.find(name)
			.ok_or_else(|| format!("editor.qdl içinde '{name}' düğümü bulunamadı"))
	};

	Ok(EditorIds {
		titlebar: get("editor_titlebar")?,
		dock_area: get("editor_dock")?,
		hierarchy_pane: get("hierarchy_pane")?,
		vfs_pane: get("vfs_pane")?,
		initial_scene_pane: get("initial_scene_pane")?,
		scene_title: get("editor_scene_title")?,
		btn_pie_play: get("btn_pie_play")?,
		hierarchy_tree: get("hierarchy_tree")?,
		vfs_tree: get("vfs_tree")?,
		inspector_content: get("inspector_content")?,
		profiler_panel: get("profiler_panel")?,
		console_log_list: get("console_log_list")?,
		main_viewport: get("main_viewport")?,
		transform_gizmo: get("viewport_transform_gizmo")?,
		orientation_gizmo: get("viewport_orientation_gizmo")?,
		viewport_loading: get("viewport_loading")?,
		viewport_hud: get("viewport_hud")?,
		viewport_camera_hud: get("viewport_camera_hud")?,
		status_text: get("editor_status_text")?,
		backend_info_text: get("editor_backend_info")?,
		viewport_size_text: get("editor_viewport_size")?,
	})
}


#[cfg(test)]
mod tests {
	use super::*;
	use nimbus::core::WidgetRegistry;
	use nimbus::theme::{ElevationTokens, StrokeTokens};

	#[test]
	fn test_editor_qdl_loads_all_named_ids() {
		let mut registry = WidgetRegistry::new();
		nimbus::ui::register_widgets(&mut registry);
		nimbus::ext::dock::register_widgets(&mut registry);
		nimbus::ext::gizmo::register_widgets(&mut registry);
		nimbus::ext::inspector::register_widgets(&mut registry);

		let monet = Monet::new(
			Color::from_oklch(0.675, 0.138, 65.0),
			Color::from_oklch(0.563, 0.038, 65.0),
			Color::from_oklch(0.517, 0.052, 300.0),
			true,
		);
		let theme = Theme {
			elevation: ElevationTokens::default(),
			radius: RadiusTokens::default(),
			stroke: StrokeTokens::default(),
			monet,
		};

		let mut tree = UiTree::new();
		let tasks = tree.task_queue();
		let app_tasks = TaskQueue::new();
		let state = Arc::new(Mutex::new(EditorState {
			ids: None,
			entry: SceneEntry {
				title: "Test".to_string(),
				project_dir: std::path::PathBuf::from("."),
				scene_path: std::path::PathBuf::from("test.mscene.ron"),
				display_path: "test.mscene.ron".to_string(),
			},
			project_config: mochi::core::ProjectConfig::default(),
			scene: RawScene::default(),
			selected_index: None,
			dirty: false,
			is_playing: false,
			viewport_size: (800, 600),
			camera: OrbitCameraState::default(),
			theme,
			launch_options: Arc::new(Mutex::new(LaunchOptions::default())),
			vp_ctrl: ViewportController::dummy(),
			history: HistoryStack::default(),
			add_component_choice: 0,
			overlays: ViewportOverlayOptions::default(),
			settings_window: None,
			open_scenes: Vec::new(),
			active_scene_tab: 0,
			profiler: Default::default(),
			component_clipboard: Vec::new(),
			shader_builder: Default::default(),
		}));
		let methods = build_editor_methods(state, tasks, app_tasks, Arc::new(|| {}));
		let scene = nimbus::qdl::load_into_tree_with_registry(include_str!("../../design/editor.qdl"), &mut tree, &theme, &methods, &registry)
			.expect("editor.qdl should parse and load cleanly");

		let ids = extract_editor_ids(&scene).expect("all required editor.qdl node IDs should exist");
		assert!(tree.get_widget::<nimbus::ui::TitleBar>(ids.titlebar).is_some());
		assert!(tree.get_widget::<Button>(ids.btn_pie_play).is_some());
	}
}
