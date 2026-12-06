/*
	This file is part of QAOS

	This file is licensed under the GNU General Public License version 3 (GPL3).

	You should have received a copy of the GNU General Public License
	along with QAOS. If not, see <https://www.gnu.org/licenses/>.

	Copyright (c) 2025-2026 by Kadir Aydın.
*/


pub mod asset_browser;
pub mod commands;
pub mod console;
pub mod hierarchy;
pub mod inspector;
pub mod project_settings;
pub mod state;
pub mod viewport;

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
use state::{
	CameraDragMode, EditorIds, EditorState, EntityPreset, HistoryStack, OrbitCameraState, entity_display_name, pick_entity_from_scene,
};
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

	{
		let mut guard = state.lock().unwrap();
		guard.ids = Some(ids);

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
		scene_title: get("editor_scene_title")?,
		btn_pie_play: get("btn_pie_play")?,
		hierarchy_tree: get("hierarchy_tree")?,
		inspector_content: get("inspector_content")?,
		asset_browser_list: get("asset_browser_list")?,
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
		}));
		let methods = build_editor_methods(state, tasks, app_tasks, Arc::new(|| {}));
		let scene = nimbus::qdl::load_into_tree_with_registry(include_str!("../../design/editor.qdl"), &mut tree, &theme, &methods, &registry)
			.expect("editor.qdl should parse and load cleanly");

		let ids = extract_editor_ids(&scene).expect("all required editor.qdl node IDs should exist");
		assert!(tree.get_widget::<nimbus::ui::TitleBar>(ids.titlebar).is_some());
		assert!(tree.get_widget::<Button>(ids.btn_pie_play).is_some());
	}
}
