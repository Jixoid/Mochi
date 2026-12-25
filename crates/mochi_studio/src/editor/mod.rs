// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


pub mod actions;
pub mod asset_browser;
pub mod asset_tab;
mod audio_buses;
pub mod commands;
pub mod console;
pub mod export;
pub mod files;
pub mod graph_editor;
pub mod hdri_import;
pub mod hierarchy;
pub mod hot_reload;
mod input_actions;
pub mod inspector;
pub mod material_editor;
pub mod model_viewer;
pub mod move_asset;
pub mod palette;
pub mod pixel_editor;
pub mod play;
pub mod profiler;
pub mod project_settings;
pub mod prompt;
pub mod shader_builder;
pub mod scene;
pub mod selection;
pub mod session;
pub mod posing;
pub mod sheet_editor;
pub mod state;
pub mod tile_editor;
pub mod timeline_editor;
pub mod viewport;
pub mod viewport_modes;

use std::sync::{Arc, Mutex};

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
use commands::{add_entity_preset, redo, save_scene, undo};
use console::push_console_log;
use hierarchy::rebuild_hierarchy;
use inspector::rebuild_inspector;
#[cfg(target_os = "android")]
use project_settings::open_project_settings_dialog;
#[cfg(not(target_os = "android"))]
use project_settings::open_project_settings_window;
use project_settings::{load_project_config, open_about_dialog};
use state::{CameraDragMode, EditorIds, EditorState, EntityPreset, OrbitCameraState};
use viewport::{focus_selected_entity, sync_gizmo_camera, sync_gizmo_from_selection, update_header_and_status, update_viewport_hud};


mod methods;
use methods::{build_editor_methods, show_play_state};

#[allow(clippy::too_many_arguments)]
pub fn open_editor(
	tree: &mut UiTree,
	entry: SceneEntry,
	launch_options: Arc<Mutex<LaunchOptions>>,
	vp_ctrl: ViewportController,
	previews: crate::preview::Previews,
	theme: Theme,
	tasks: TaskQueue,
	app_tasks: TaskQueue,
	on_back: Arc<dyn Fn() + Send + Sync>,
) {
	let opened = session::take_remote()
		.map_or_else(|| session::HostSession::local(&entry.project_dir), Ok)
		.and_then(|session| {
			let rel = entry
				.scene_path
				.strip_prefix(&entry.project_dir)
				.map_err(|_| format!("{} is not inside the project", entry.scene_path.display()))?
				.to_string_lossy()
				.replace('\\', "/");
			let scene = session.open_scene(&rel)?;
			Ok((session, scene))
		});
	let (session, scene) = match opened {
		Ok(opened) => opened,
		Err(e) => {
			mochi::except::mochi_error!("Cannot open {}: {e}", entry.display_path);
			Toast::builder().title("Cannot Open the Scene").message(e).kind(ToastKind::Error).show(tree);
			return;
		}
	};
	let initial_status = format!("Loaded: {} ({} entities)", entry.display_path, scene.entities.len());
	let initial_selection = if scene.entities.is_empty() { None } else { Some(0) };
	let project_config = load_project_config(&entry.project_dir);

	let initial_tab = state::OpenSceneTab {
		entry: entry.clone(),
		scene: None,
		selected_index: initial_selection,
		camera: OrbitCameraState::default(),
		dock_pane_id: None,
	};

	let state = Arc::new(Mutex::new(EditorState {
		ids: None,
		entry,
		project_config,
		session,
		scene,
		selected_index: initial_selection,
		selected_child: None,
		multi_selection: Vec::new(),
		entity_clipboard: Vec::new(),
		run_command: None,
		is_playing: false,
		is_paused: false,
		is_preparing: false,
		free_view: false,
		viewport_size: (0, 0),
		camera: OrbitCameraState::default(),
		theme,
		launch_options,
		vp_ctrl: vp_ctrl.clone(),
		add_component_choice: 0,
		overlays: ViewportOverlayOptions::default(),
		settings_window: None,
		open_scenes: vec![initial_tab],
		active_scene_tab: 0,
		asset_tabs: Vec::new(),
		active_asset: None,
		posing: None,
		profiler: Default::default(),
		previews,
		console: Default::default(),
		last_pick: None,
		component_clipboard: Vec::new(),
		shader_builder: Default::default(),
		last_saved_dock_layout: String::new(),
		vfs_selection: None,
	}));

	let methods = build_editor_methods(Arc::clone(&state), tasks.clone(), app_tasks, on_back);
	hot_reload::spawn_watcher(Arc::downgrade(&state), tasks.clone());

	clear_tree_roots(tree);
	let qdl_scene = match nimbus::qdl::load_into_tree(include_str!("../../design/editor.qdl"), tree, &theme, &methods) {
		Ok(scene) => scene,
		Err(e) => {
			eprintln!("[Mochi Studio] Failed to load editor.qdl: {e}");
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

	if let Some(dock) = tree.get_widget_mut::<nimbus::ext::dock::DockArea>(ids.dock_area) {
		dock.root = default_dock(&ids);

		// Restore persisted dock layout if present
		let layout_file = dock_layout_path();
		if let Ok(txt) = std::fs::read_to_string(&layout_file)
			&& let Some(layout) = nimbus::ext::dock::DockLayout::deserialize(&txt)
		{
			dock.restore_layout(&layout, |name| match name {
				"initial_scene_pane" => Some(ids.initial_scene_pane),
				"console_pane" => Some(ids.console_pane),
				"profiler_pane" => Some(ids.profiler_pane),
				"hierarchy_pane" => Some(ids.hierarchy_pane),
				"vfs_pane" => Some(ids.vfs_pane),
				"inspector_pane" => Some(ids.inspector_pane),
				_ => None,
			});
			state.lock().unwrap().last_saved_dock_layout = txt;
		}
	}

	actions::register_shortcuts(tree, &state);
	console::forward_engine_log(&state, &tasks);

	{
		let mut guard = state.lock().unwrap();
		guard.ids = Some(ids);
		if guard.shows_only_2d() {
			guard.camera.set_flat(true);
		}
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
		vp_ctrl.update_camera(guard.camera.view());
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
			save_dock_layout(tree, &state_tick);
			let cam_update = {
				let mut guard = state_tick.lock().unwrap();
				if guard.camera.step_fly(dt) {
					guard.vp_ctrl.update_camera(guard.camera.view());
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
	show_play_state(tree, &state);
	play::install_input(&tasks, &state);
	play::offer_rescue(tree, &state, &tasks);

	{
		let (weak, tasks_drain) = (Arc::downgrade(&state), tasks.clone());
		let inbox = Arc::clone(state.lock().unwrap().session.inbox());
		inbox.set_wake(Box::new(move || {
			let (weak, tasks_inner) = (weak.clone(), tasks_drain.clone());
			tasks_drain.push_tree(move |tree| {
				if let Some(state) = weak.upgrade() {
					scene::drain_host_events(tree, &state, &tasks_inner);
				}
			});
		}));
	}

	let remote = state.lock().unwrap().session.is_remote();
	if crate::studio_options().mcp && !remote {
		let served = state.lock().unwrap().session.serve_mcp();
		let (level, msg) = match served {
			Ok(port) => ("MCP", format!("MCP server ready on 127.0.0.1:{port}; connect clients with `mochi mcp`")),
			Err(e) => ("ERR", e),
		};
		push_console_log(tree, &state, level, &msg);
	}
}


fn clear_tree_roots(tree: &mut UiTree) {
	let roots = tree.roots.clone();
	for root_id in roots {
		tree.remove(root_id);
	}
	tree.needs_layout = true;
	tree.needs_redraw = true;
}


fn dock_layout_path() -> std::path::PathBuf {
	crate::projects::studio_dirs(&std::env::temp_dir().join("mochi")).state().join("dock_layout.txt")
}


pub fn save_dock_layout(tree: &UiTree, state: &Arc<Mutex<EditorState>>) {
	let (ids, last_saved) = {
		let guard = state.lock().unwrap();
		let Some(ids) = guard.ids else { return };
		(ids, guard.last_saved_dock_layout.clone())
	};

	let Some(dock) = tree.get_widget::<nimbus::ext::dock::DockArea>(ids.dock_area) else {
		return;
	};
	let layout = dock.save_layout(|id| {
		if id == ids.initial_scene_pane {
			Some("initial_scene_pane".to_string())
		} else if id == ids.console_pane {
			Some("console_pane".to_string())
		} else if id == ids.profiler_pane {
			Some("profiler_pane".to_string())
		} else if id == ids.hierarchy_pane {
			Some("hierarchy_pane".to_string())
		} else if id == ids.vfs_pane {
			Some("vfs_pane".to_string())
		} else if id == ids.inspector_pane {
			Some("inspector_pane".to_string())
		} else {
			None
		}
	});
	let serialized = layout.serialize();
	if serialized == last_saved {
		return;
	}

	let layout_file = dock_layout_path();
	if let Some(parent) = layout_file.parent() {
		let _ = std::fs::create_dir_all(parent);
	}
	if std::fs::write(&layout_file, &serialized).is_ok() {
		state.lock().unwrap().last_saved_dock_layout = serialized;
	}
}


/// Hierarchy over files on the left, the scene over the console in the middle, the inspector on the right.
fn default_dock(ids: &EditorIds) -> nimbus::ext::dock::DockNode {
	use nimbus::ext::dock::{DockNode, DockSplitAxis};
	let split = |axis, ratio, first, second| DockNode::Split { axis, ratio, first: Box::new(first), second: Box::new(second) };
	let left = split(DockSplitAxis::Vertical, 0.5, DockNode::tabs(vec![ids.hierarchy_pane]), DockNode::tabs(vec![ids.vfs_pane]));
	let bottom = DockNode::tabs(vec![ids.console_pane, ids.profiler_pane]);
	let middle = split(DockSplitAxis::Vertical, 0.76, DockNode::tabs(vec![ids.initial_scene_pane]), bottom);
	let rest = split(DockSplitAxis::Horizontal, 0.73, middle, DockNode::tabs(vec![ids.inspector_pane]));
	split(DockSplitAxis::Horizontal, 0.18, left, rest)
}


pub fn reset_dock_layout(tree: &mut UiTree, state: &Arc<Mutex<EditorState>>) {
	let ids = {
		let mut guard = state.lock().unwrap();
		let Some(ids) = guard.ids else { return };
		guard.last_saved_dock_layout.clear();
		ids
	};

	let layout_file = dock_layout_path();
	let _ = std::fs::remove_file(&layout_file);

	// Tabs of further scenes and of asset editors stay beside the first scene.
	let extra: Vec<_> = {
		let guard = state.lock().unwrap();
		let scenes = guard.open_scenes.iter().filter_map(|t| t.dock_pane_id).filter(|&id| id != ids.initial_scene_pane);
		scenes.chain(guard.asset_tabs.iter().map(|t| t.pane)).collect()
	};
	if let Some(dock) = tree.get_widget_mut::<nimbus::ext::dock::DockArea>(ids.dock_area) {
		dock.root = default_dock(&ids);
		for pane in extra {
			dock.root.move_pane_to(pane, ids.initial_scene_pane, nimbus::ext::dock::DockZone::Center);
		}
		dock.activate_pane(ids.initial_scene_pane);
	}

	tree.needs_layout = true;
	tree.needs_redraw = true;
}


fn extract_editor_ids(scene: &nimbus::qdl::QdlScene) -> Result<EditorIds, String> {
	let get = |name: &str| {
		scene
			.find(name)
			.ok_or_else(|| format!("Node '{name}' not found in editor.qdl"))
	};

	Ok(EditorIds {
		titlebar: get("editor_titlebar")?,
		dock_area: get("editor_dock")?,
		hierarchy_pane: get("hierarchy_pane")?,
		vfs_pane: get("vfs_pane")?,
		initial_scene_pane: get("initial_scene_pane")?,
		console_pane: get("console_pane")?,
		profiler_pane: get("profiler_pane")?,
		inspector_pane: get("inspector_pane")?,
		scene_title: get("editor_scene_title")?,
		btn_pie_play: get("btn_pie_play")?,
		btn_pause: get("btn_pause")?,
		btn_step: get("btn_step")?,
		btn_free: get("btn_free")?,
		btn_2d: get("btn_2d")?,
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


/// An editor state without a window or viewport, for tests: `scene` is written to `test.mscene.ron` in a fresh
/// folder below `project_dir` and opened on a local host.
#[cfg(test)]
pub(crate) fn test_state(project_dir: std::path::PathBuf, scene: mochi_files::document::Document) -> EditorState {
	use std::sync::atomic::{AtomicUsize, Ordering};
	use nimbus::theme::{ElevationTokens, StrokeTokens};
	static NEXT: AtomicUsize = AtomicUsize::new(0);
	let project_dir = project_dir.join(format!("mochi_studio_test_{}_{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
	std::fs::create_dir_all(&project_dir).unwrap();
	std::fs::write(project_dir.join("test.mscene.ron"), scene.to_text()).unwrap();
	let session = session::HostSession::local(&project_dir).unwrap();
	let scene = session.open_scene("test.mscene.ron").unwrap();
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
	EditorState {
		ids: None,
		entry: SceneEntry {
			title: "Test".to_string(),
			scene_path: project_dir.join("test.mscene.ron"),
			project_dir,
			display_path: "test.mscene.ron".to_string(),
		},
		project_config: mochi::project::ProjectConfig::default(),
		session,
		scene,
		selected_index: None,
		selected_child: None,
		multi_selection: Vec::new(),
		entity_clipboard: Vec::new(),
		run_command: None,
		is_playing: false,
		is_paused: false,
		is_preparing: false,
		free_view: false,
		viewport_size: (800, 600),
		camera: OrbitCameraState::default(),
		theme,
		launch_options: Arc::new(Mutex::new(LaunchOptions::default())),
		vp_ctrl: ViewportController::dummy(),
		add_component_choice: 0,
		overlays: ViewportOverlayOptions::default(),
		settings_window: None,
		open_scenes: Vec::new(),
		active_scene_tab: 0,
		asset_tabs: Vec::new(),
		active_asset: None,
		posing: None,
		profiler: Default::default(),
		previews: crate::preview::Previews::new(nimbus::core::TaskQueue::default()),
		console: Default::default(),
		last_pick: None,
		component_clipboard: Vec::new(),
		shader_builder: Default::default(),
		last_saved_dock_layout: String::new(),
		vfs_selection: None,
	}
}


#[cfg(test)]
mod tests {
	use super::*;
	use nimbus::core::WidgetRegistry;

	#[test]
	fn test_editor_qdl_loads_all_named_ids() {
		let mut registry = WidgetRegistry::new();
		nimbus::ui::register_widgets(&mut registry);
		nimbus::ext::dock::register_widgets(&mut registry);
		nimbus::ext::gizmo::register_widgets(&mut registry);
		nimbus::ext::inspector::register_widgets(&mut registry);

		let mut tree = UiTree::new();
		let tasks = tree.task_queue();
		let app_tasks = TaskQueue::new();
		let state = Arc::new(Mutex::new(test_state(std::env::temp_dir(), mochi_files::document::Document::default())));
		let theme = state.lock().unwrap().theme;
		let methods = build_editor_methods(state, tasks, app_tasks, Arc::new(|| {}));
		let scene = nimbus::qdl::load_into_tree_with_registry(include_str!("../../design/editor.qdl"), &mut tree, &theme, &methods, &registry)
			.expect("editor.qdl should parse and load cleanly");

		let ids = extract_editor_ids(&scene).expect("all required editor.qdl node IDs should exist");
		assert!(tree.get_widget::<nimbus::ui::TitleBar>(ids.titlebar).is_some());
		assert!(tree.get_widget::<Button>(ids.btn_pie_play).is_some());
	}
}
