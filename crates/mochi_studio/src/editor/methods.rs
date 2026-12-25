// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın

use super::*;

pub(super) fn build_editor_methods(
	state: Arc<Mutex<EditorState>>,
	tasks: TaskQueue,
	app_tasks: TaskQueue,
	on_back: Arc<dyn Fn() + Send + Sync>,
) -> MethodTable {
	let mut methods = MethodTable::new();

	let do_back = {
		let state = Arc::clone(&state);
		let tasks = tasks.clone();
		let on_back = Arc::clone(&on_back);
		Arc::new(move || {
			state.lock().unwrap().vp_ctrl.deactivate();
			on_back();
			#[cfg(not(target_os = "android"))]
			tasks.push_window(|win| {
				win.close();
			});
			#[cfg(target_os = "android")]
			let _ = &tasks;
		})
	};

	let do_play = {
		let state = Arc::clone(&state);
		let tasks = tasks.clone();
		Arc::new(move || {
			#[cfg(not(target_os = "android"))]
			{
				let _ = &tasks;
				let (entry, opts) = {
					let guard = state.lock().unwrap();
					let opts = guard.launch_options.lock().unwrap().clone();
					(guard.entry.clone(), opts)
				};
				projects::launch_scene(&entry, &opts);
			}
			#[cfg(target_os = "android")]
			{
				let _ = &state;
				tasks.push_tree(|tree| {
					Toast::builder()
						.title("Android Mode")
						.message("Running in a separate process is only supported on desktop.")
						.kind(ToastKind::Info)
						.show(tree);
				});
			}
		})
	};

	let do_toggle_pie = {
		let state = Arc::clone(&state);
		let tasks = tasks.clone();
		Arc::new(move || super::play::toggle(&state, &tasks))
	};

	// Titlebar & toolbar callbacks
	{
		let cb = Arc::clone(&do_back);
		methods.register("EditorBackToHub", move || cb());
	}
	{
		let state = Arc::clone(&state);
		let tasks = tasks.clone();
		methods.register("EditorSaveScene", move || save_scene(&state, &tasks));
	}
	{
		let cb = Arc::clone(&do_toggle_pie);
		methods.register("EditorTogglePie", move || cb());
	}
	{
		let cb = Arc::clone(&do_play);
		methods.register("EditorPlayExternal", move || cb());
	}
	{
		let state = Arc::clone(&state);
		let tasks = tasks.clone();
		methods.register("EditorAddEntity", move || {
			add_entity_preset(&state, &tasks, EntityPreset::Empty);
		});
	}
	for (method, command) in [
		("EditorDeleteEntity", "EditDeleteEntity"),
		("EditorAddComponent", "EditAddComponent"),
		("EditorPause", "ScenePause"),
		("EditorStep", "SceneStep"),
		("EditorFreeView", "SceneFreeView"),
		("EditorToggle2d", "ViewToggle2d"),
		("OnConsoleClear", "ConsoleClear"),
	] {
		let state = Arc::clone(&state);
		methods.register(method, move || super::actions::run(&state, command));
	}
	{
		let (state, tasks) = (Arc::clone(&state), tasks.clone());
		methods.register("OnConsoleSearch", move |query: String| {
			state.lock().unwrap().console.search_query = query;
			let state = Arc::clone(&state);
			tasks.push_tree(move |tree| super::console::refresh_console(tree, &state));
		});
	}
	{
		let (state, tasks) = (Arc::clone(&state), tasks.clone());
		methods.register("OnConsoleLevel", move |index: i32, _label: String| {
			state.lock().unwrap().console.level_filter = [None, Some("WARN"), Some("ERR")][index.clamp(0, 2) as usize].map(String::from);
			let state = Arc::clone(&state);
			tasks.push_tree(move |tree| super::console::refresh_console(tree, &state));
		});
	}

	// MenuBar actions
	{
		let state_for_menu = Arc::clone(&state);
		let state = Arc::clone(&state);
		let tasks = tasks.clone();
		let app_tasks = app_tasks.clone();
		let assets = Arc::clone(&state);
		let run_scene_command = move |action: &str| match action {
			"FileSave" => save_scene(&state, &tasks),
			"FileBackToHub" => {
				let st = Arc::clone(&state);
				tasks.push_tree(move |tree| {
					super::save_dock_layout(tree, &st);
				});
				do_back();
			}
			"EditUndo" => undo(&state, &tasks),
			"EditRedo" => redo(&state, &tasks),
			"EditAddEntity" | "CreateEmpty" => {
				add_entity_preset(&state, &tasks, EntityPreset::Empty);
			}
			"CreateDirLight" => {
				add_entity_preset(&state, &tasks, EntityPreset::DirectionalLight);
			}
			"CreatePointLight" => {
				add_entity_preset(&state, &tasks, EntityPreset::PointLight);
			}
			"CreateSpotLight" => {
				add_entity_preset(&state, &tasks, EntityPreset::SpotLight);
			}
			"CreateCamera" => {
				add_entity_preset(&state, &tasks, EntityPreset::Camera);
			}
			"CreatePhysicsCube" => {
				add_entity_preset(&state, &tasks, EntityPreset::PhysicsCube);
			}
			"CreateParticleEmitter" => {
				add_entity_preset(&state, &tasks, EntityPreset::ParticleEmitter);
			}
			"CreateFogVolume" => add_entity_preset(&state, &tasks, EntityPreset::FogVolume),
			"CreateSubViewport" => add_entity_preset(&state, &tasks, EntityPreset::SubViewport),
			"CreateVoxelGiVolume" => add_entity_preset(&state, &tasks, EntityPreset::VoxelGiVolume),
			"EditCut" | "EditCopy" | "EditPaste" | "EditPasteChild" | "EditDuplicateEntity" | "EditDeleteEntity" | "EditGroup" | "EditUnparent"
			| "EditSelectAll" | "EditSavePrefab" | "CreateChild" => super::selection::run(&state, &tasks, action),
			"EditAddComponent" => super::inspector::open_add_component(&state, &tasks),
			"EditRenameEntity" => {
				let (st, tk) = (Arc::clone(&state), tasks.clone());
				tasks.push_tree(move |tree| super::selection::open_rename(tree, &st, &tk));
			}
			"CreateCube" => add_entity_preset(&state, &tasks, EntityPreset::Cube),
			"CreateSphere" => add_entity_preset(&state, &tasks, EntityPreset::Sphere),
			"CreatePlane" => add_entity_preset(&state, &tasks, EntityPreset::Plane),
			"CreateSprite" => add_entity_preset(&state, &tasks, EntityPreset::Sprite),
			"CreateAnimatedSprite" => add_entity_preset(&state, &tasks, EntityPreset::AnimatedSprite),
			"CreateTilemap" => add_entity_preset(&state, &tasks, EntityPreset::Tilemap),
			"CreateCamera2d" => add_entity_preset(&state, &tasks, EntityPreset::Camera2d),
			"CreateCharacter" => add_entity_preset(&state, &tasks, EntityPreset::Character),
			"CommandPalette" => {
				let (st, tk) = (Arc::clone(&state), tasks.clone());
				tasks.push_tree(move |tree| super::palette::open_palette(tree, &st, &tk));
			}
			"HelpShortcuts" => {
				let tk = tasks.clone();
				tasks.push_tree(move |tree| super::prompt::open_shortcuts(tree, &tk));
			}
			"ConsoleClear" => {
				state.lock().unwrap().console.entries.clear();
				let st = Arc::clone(&state);
				tasks.push_tree(move |tree| super::console::refresh_console(tree, &st));
			}
			"ScenePause" | "SceneStep" => {
				{
					let mut guard = state.lock().unwrap();
					if !guard.is_playing {
						return;
					}
					guard.is_paused = action == "SceneStep" || !guard.is_paused;
					guard.vp_ctrl.set_play_paused(guard.is_paused);
					if action == "SceneStep" {
						guard.vp_ctrl.step_play_frame();
					}
				}
				let st = Arc::clone(&state);
				tasks.push_tree(move |tree| show_play_state(tree, &st));
			}
			"SceneFreeView" => {
				{
					let mut guard = state.lock().unwrap();
					if !guard.is_playing {
						return;
					}
					guard.free_view = !guard.free_view;
					guard.vp_ctrl.set_free_view(guard.free_view);
				}
				let st = Arc::clone(&state);
				tasks.push_tree(move |tree| show_play_state(tree, &st));
			}
			"ViewToggle2d" | "ViewFront" | "ViewRight" | "ViewTop" => {
				{
					let mut guard = state.lock().unwrap();
					let camera = &mut guard.camera;
					match action {
						"ViewToggle2d" => camera.set_flat(!camera.flat),
						_ => {
							camera.flat = false;
							(camera.yaw_deg, camera.pitch_deg) = match action {
								"ViewRight" => (90.0, 0.0),
								"ViewTop" => (0.0, 89.0),
								_ => (0.0, 0.0),
							};
						}
					}
					guard.vp_ctrl.update_camera(guard.camera.view());
				}
				let st = Arc::clone(&state);
				tasks.push_tree(move |tree| {
					sync_gizmo_camera(tree, &st, false);
					update_viewport_hud(tree, &st);
					show_play_state(tree, &st);
				});
			}
			"ViewFocusSelected" => {
				let state_inner = Arc::clone(&state);
				tasks.push_tree(move |tree| {
					focus_selected_entity(tree, &state_inner);
				});
			}
			"ViewToggleGrid" => {
				let enabled = {
					let mut guard = state.lock().unwrap();
					guard.overlays.show_grid = !guard.overlays.show_grid;
					let opts = guard.overlays;
					guard.vp_ctrl.set_overlays(opts);
					opts.show_grid
				};
				let state_log = Arc::clone(&state);
				tasks.push_tree(move |tree| {
					let msg = if enabled { "Grid shown" } else { "Grid hidden" };
					push_console_log(tree, &state_log, "UI", msg);
				});
			}
			"ViewToggleGizmos" => {
				let enabled = {
					let mut guard = state.lock().unwrap();
					guard.overlays.show_gizmos = !guard.overlays.show_gizmos;
					let opts = guard.overlays;
					guard.vp_ctrl.set_overlays(opts);
					opts.show_gizmos
				};
				let state_log = Arc::clone(&state);
				tasks.push_tree(move |tree| {
					let msg = if enabled {
						"Light & camera gizmos shown"
					} else {
						"Light & camera gizmos hidden"
					};
					push_console_log(tree, &state_log, "UI", msg);
				});
			}
			"ViewToggleNavMesh" => {
				let enabled = {
					let mut guard = state.lock().unwrap();
					guard.overlays.show_navmesh = !guard.overlays.show_navmesh;
					let opts = guard.overlays;
					guard.vp_ctrl.set_overlays(opts);
					opts.show_navmesh
				};
				let state_log = Arc::clone(&state);
				tasks.push_tree(move |tree| {
					let msg = if enabled { "NavMesh overlay shown" } else { "NavMesh overlay hidden" };
					push_console_log(tree, &state_log, "UI", msg);
				});
			}
			"BakeNavMesh" => super::inspector::navigation::bake_navmesh(&state, &tasks),
			"ViewToggleColliders" => {
				let enabled = {
					let mut guard = state.lock().unwrap();
					guard.overlays.show_colliders = !guard.overlays.show_colliders;
					let opts = guard.overlays;
					guard.vp_ctrl.set_overlays(opts);
					opts.show_colliders
				};
				let state_log = Arc::clone(&state);
				tasks.push_tree(move |tree| {
					let msg = if enabled {
						"All collider gizmos shown"
					} else {
						"Showing selected collider only"
					};
					push_console_log(tree, &state_log, "UI", msg);
				});
			}
			"OpenShaderBuilder" => {
				let st = Arc::clone(&state);
				let tk = tasks.clone();
				tasks.push_tree(move |tree| {
					super::shader_builder::open_shader_builder(tree, &st, &tk);
				});
			}
			"ViewResetDockLayout" => {
				let st = Arc::clone(&state);
				tasks.push_tree(move |tree| {
					super::reset_dock_layout(tree, &st);
				});
			}
			"ScenePlayPie" => do_toggle_pie(),
			"ScenePlayExternal" | "ScenePlay" => do_play(),
			"ProjectSettings" => {
				#[cfg(not(target_os = "android"))]
				{
					open_project_settings_window(&app_tasks, &tasks, &state);
				}
				#[cfg(target_os = "android")]
				{
					let state_inner = Arc::clone(&state);
					let tasks_inner = tasks.clone();
					tasks.push_tree(move |tree| {
						open_project_settings_dialog(tree, &state_inner, &tasks_inner);
					});
				}
			}
			"ExportDesktop" => super::export::open_export(&state, &tasks, super::export::Target::Desktop),
			"ExportAndroid" => super::export::open_export(&state, &tasks, super::export::Target::Android),
			"HelpAbout" => {
				let state_inner = Arc::clone(&state);
				let tasks_inner = tasks.clone();
				tasks.push_tree(move |tree| {
					open_about_dialog(tree, &state_inner, &tasks_inner);
				});
			}
			"ViewThemeDark" | "ViewThemeLight" => {
				let dark = action == "ViewThemeDark";
				let monet = Monet::new(
					Color::from_oklch(0.675, 0.138, 65.0),
					Color::from_oklch(0.563, 0.038, 65.0),
					Color::from_oklch(0.517, 0.052, 300.0),
					dark,
				);
				state.lock().unwrap().theme.monet = monet;
				app_tasks.push_theme(move |theme| {
					theme.monet = monet;
				});
				let state_log = Arc::clone(&state);
				tasks.push_tree(move |tree| {
					let label = if dark { "Dark" } else { "Light" };
					push_console_log(tree, &state_log, "UI", &format!("Theme changed: {label}"));
					super::code_tab::recolour(tree, &state_log);
				});
			}
			"ViewRadiusCompact" | "ViewRadiusRounded" => {
				let radius = if action == "ViewRadiusCompact" {
					RadiusTokens {
						none: 0.0,
						xsmall: 2.0,
						small: 4.0,
						medium: 6.0,
						large: 8.0,
						xlarge: 12.0,
						full: f32::MAX,
					}
				} else {
					RadiusTokens::default()
				};
				state.lock().unwrap().theme.radius = radius;
				app_tasks.push_theme(move |theme| {
					theme.radius = radius;
				});
			}
			_ => {}
		};
		let run: Arc<dyn Fn(&str) + Send + Sync> = Arc::new(move |action: &str| {
			let asset = assets.lock().unwrap().asset_command();
			if !asset.is_some_and(|run| run(action)) {
				run_scene_command(action);
			}
		});
		state_for_menu.lock().unwrap().run_command = Some(Arc::clone(&run));
		methods.register("OnMenuAction", move |action: String, _menu: String| run(&action));
	}

	// Dock pane activated (switches active scene & reparents 3D viewport into the clicked scene DockPane)
	{
		let state = Arc::clone(&state);
		let tasks = tasks.clone();
		methods.register("OnDockPaneActivated", move |title: String| {
			let st = Arc::clone(&state);
			let tk = tasks.clone();
			tasks.push_tree(move |tree| {
				st.lock().unwrap().asset_tab_activated(&title);
				super::commands::activate_scene_pane_by_title(tree, &st, &tk, &title);
				super::save_dock_layout(tree, &st);
			});
		});
	}

	// Dock pane closed feedback (also closes scene tab if a scene DockPane was closed)
	{
		let state = Arc::clone(&state);
		let tasks = tasks.clone();
		methods.register("OnDockPaneClosed", move |title: String| {
			let st = Arc::clone(&state);
			let tk = tasks.clone();
			tasks.push_tree(move |tree| {
				if !super::shader_builder::handle_pane_closed(&st, &title)
					&& !super::asset_tab::tab_closed(tree, &st, &tk, &title)
					&& !super::commands::close_scene_pane_by_title(tree, &st, &tk, &title)
				{
					Toast::builder()
						.title("Panel Closed")
						.message(format!("'{title}' panel closed."))
						.kind(ToastKind::Info)
						.show(tree);
				}
				super::save_dock_layout(tree, &st);
			});
		});
	}

	// Hierarchy TreeView selection & search
	{
		let state = Arc::clone(&state);
		let tasks = tasks.clone();
		methods.register("OnHierarchySelected", move |id: String, _label: String| {
			let Some(path) = super::hierarchy::parse_item_id(&id) else {
				return;
			};
			{
				let mut guard = state.lock().unwrap();
				if path.first().is_none_or(|&root| root >= guard.scene.entities.len()) {
					return;
				}
				guard.active_asset = None;
				guard.select_paths(vec![path]);
			}
			let state_inner = Arc::clone(&state);
			let tasks_inner = tasks.clone();
			tasks.push_tree(move |tree| {
				rebuild_inspector(tree, &state_inner, &tasks_inner);
				sync_gizmo_from_selection(tree, &state_inner);
			});
		});
	}
	{
		let (state, tasks) = (Arc::clone(&state), tasks.clone());
		methods.register("OnHierarchyMulti", move |args: &[nimbus::core::PropertyValue]| {
			let ids = args.first().and_then(|v| v.as_array()).unwrap_or_default();
			let paths = ids.iter().filter_map(|v| super::hierarchy::parse_item_id(v.as_str()?)).collect();
			state.lock().unwrap().select_paths(paths);
			let (st, tk) = (Arc::clone(&state), tasks.clone());
			tasks.push_tree(move |tree| {
				rebuild_inspector(tree, &st, &tk);
				sync_gizmo_from_selection(tree, &st);
			});
		});
	}
	{
		let (state, tasks) = (Arc::clone(&state), tasks.clone());
		methods.register("OnHierarchyMoved", move |moved: String, parent: String| {
			super::selection::drop_in_hierarchy(&state, &tasks, &moved, &parent);
		});
	}
	{
		let (state, tasks) = (Arc::clone(&state), tasks.clone());
		methods.register("OnHierarchyOpened", move |_id: String, _label: String| {
			let st = Arc::clone(&state);
			tasks.push_tree(move |tree| focus_selected_entity(tree, &st));
		});
	}
	{
		let (state, tasks) = (Arc::clone(&state), tasks.clone());
		methods.register("OnHierarchyMenu", move |args: &[nimbus::core::PropertyValue]| {
			let at = |i: usize| args.get(i).and_then(|v| v.as_f32()).unwrap_or(0.0);
			let (st, at) = (Arc::clone(&state), nimbus::math::Vec2::new(at(2), at(3)));
			tasks.push_tree(move |tree| super::selection::open_entity_menu(tree, &st, at));
		});
	}
	{
		let (state, tasks) = (Arc::clone(&state), tasks.clone());
		methods.register("OnVfsMenu", move |args: &[nimbus::core::PropertyValue]| {
			let at = |i: usize| args.get(i).and_then(|v| v.as_f32()).unwrap_or(0.0);
			let item = args.first().and_then(|v| v.as_str()).unwrap_or_default().to_string();
			let (st, tk, at) = (Arc::clone(&state), tasks.clone(), nimbus::math::Vec2::new(at(2), at(3)));
			tasks.push_tree(move |tree| super::files::open_file_menu(tree, &st, &tk, &item, at));
		});
	}
	{
		let (state, tasks) = (Arc::clone(&state), tasks.clone());
		methods.register("OnVfsOpened", move |id: String, _label: String| {
			if let Some((rel, false)) = super::files::parse_item(&id) {
				super::files::open_file(&state, &tasks, &rel);
			}
		});
	}
	{
		let (state, tasks) = (Arc::clone(&state), tasks.clone());
		methods.register("ViewportDrop", move |args: &[nimbus::core::PropertyValue]| {
			let ids = args.first().and_then(|v| v.as_array()).unwrap_or_default();
			let ids = ids.iter().filter_map(|v| v.as_str().map(String::from)).collect();
			let at = |i: usize| args.get(i).and_then(|v| v.as_f32()).unwrap_or(0.0);
			super::files::drop_on_viewport(&state, &tasks, ids, at(1), at(2));
		});
	}
	{
		let state = Arc::clone(&state);
		let tasks = tasks.clone();
		methods.register("OnHierarchySearch", move |query: String| {
			let tv_id = state.lock().unwrap().ids.map(|i| i.hierarchy_tree);
			tasks.push_tree(move |tree| {
				if let Some(id) = tv_id
					&& let Some(tv) = tree.get_widget_mut::<TreeView>(id)
				{
					tv.filter = query;
					tree.needs_layout = true;
					tree.needs_redraw = true;
				}
			});
		});
	}

	// Bottom-left Godot-style VFS TreeView handlers
	{
		let state = Arc::clone(&state);
		let tasks = tasks.clone();
		methods.register("OnVfsSearch", move |query: String| {
			let tv_id = state.lock().unwrap().ids.map(|i| i.vfs_tree);
			tasks.push_tree(move |tree| {
				if let Some(id) = tv_id
					&& let Some(tv) = tree.get_widget_mut::<TreeView>(id)
				{
					tv.filter = query;
					tree.needs_layout = true;
					tree.needs_redraw = true;
				}
			});
		});
	}
	{
		let state = Arc::clone(&state);
		let tasks = tasks.clone();
		methods.register("OnVfsReload", move || {
			let st = Arc::clone(&state);
			tasks.push_tree(move |tree| {
				asset_browser::populate_asset_browser(tree, &st);
			});
		});
	}
	{
		let (state, tasks) = (Arc::clone(&state), tasks.clone());
		methods.register("OnVfsSelected", move |id: String, _label: String| {
			let file = super::files::parse_item(&id);
			state.lock().unwrap().vfs_selection = file.clone().map(|(rel, _)| rel);
			if let Some((rel, false)) = file {
				let (st, tk) = (Arc::clone(&state), tasks.clone());
				tasks.push_tree(move |tree| super::files::show_file(tree, &st, &tk, &rel));
			}
		});
	}

	// Viewport resize & orbit camera
	{
		let state = Arc::clone(&state);
		let tasks = tasks.clone();
		methods.register("ViewportResized", move |w: f32, h: f32| {
			let new_size = (w.round().max(0.0) as u32, h.round().max(0.0) as u32);
			{
				let mut guard = state.lock().unwrap();
				guard.viewport_size = new_size;
				guard.vp_ctrl.resize(new_size.0, new_size.1);
			}
			let state = Arc::clone(&state);
			tasks.push_tree(move |tree| {
				sync_gizmo_camera(tree, &state, false);
				update_viewport_hud(tree, &state);
			});
		});
	}
	{
		let state = Arc::clone(&state);
		let tasks = tasks.clone();
		methods.register("ViewportMouseDown", move |args: &[nimbus::core::PropertyValue]| {
			let x = args.first().and_then(|v| v.as_f32()).unwrap_or(0.0);
			let y = args.get(1).and_then(|v| v.as_f32()).unwrap_or(0.0);
			let button = args.get(2).and_then(|v| v.as_f64()).map(|n| n as i64).unwrap_or(-1);
			{
				let mut guard = state.lock().unwrap();
				guard.camera.drag_mode = match button {
					1 | 2 if guard.camera.flat => CameraDragMode::Pan,
					2 => {
						if guard.camera.key_shift {
							CameraDragMode::Pan
						} else {
							CameraDragMode::Orbit
						}
					}
					1 => CameraDragMode::Freelook,
					0 => {
						#[cfg(target_os = "android")]
						{
							CameraDragMode::Orbit
						}
						#[cfg(not(target_os = "android"))]
						{
							if guard.camera.key_alt {
								CameraDragMode::Orbit
							} else {
								CameraDragMode::None
							}
						}
					}
					_ => CameraDragMode::None,
				};
				guard.camera.last_x = x;
				guard.camera.last_y = y;
				guard.camera.press_x = x;
				guard.camera.press_y = y;
				guard.camera.press_button = button;
			}
			let state = Arc::clone(&state);
			tasks.push_tree(move |tree| {
				update_viewport_hud(tree, &state);
			});
		});
	}
	{
		let state = Arc::clone(&state);
		let tasks = tasks.clone();
		methods.register("ViewportMouseUp", move |args: &[nimbus::core::PropertyValue]| {
			{
				let mut guard = state.lock().unwrap();
				let x = args.first().and_then(|v| v.as_f32()).unwrap_or(guard.camera.last_x);
				let y = args.get(1).and_then(|v| v.as_f32()).unwrap_or(guard.camera.last_y);
				let still = (x - guard.camera.press_x).hypot(y - guard.camera.press_y) < 4.0;
				let menu = guard.camera.press_button == 1;
				let left = guard.camera.press_button == 0 && !guard.camera.key_alt;
				let clicked = (left || menu) && !guard.is_playing && still;
				let add = guard.camera.key_shift || guard.camera.key_ctrl;
				guard.camera.drag_mode = CameraDragMode::None;
				guard.camera.press_button = -1;
				let (w, h) = guard.viewport_size;
				if clicked && let Some((origin, dir)) = guard.camera.screen_ray(x, y, w as f32, h as f32) {
					let (st, tk) = (Arc::clone(&state), tasks.clone());
					guard.vp_ctrl.pick(origin, dir, move |hits| {
						let text = {
							let mut guard = st.lock().unwrap();
							let kept = menu && guard.selected_paths().iter().any(|p| p.first().is_some_and(|i| hits.contains(i)));
							if kept { "Menu".to_string() } else { guard.select_picked([x, y], hits, add) }
						};
						let (st, tk_inner) = (Arc::clone(&st), tk.clone());
						tk.push_tree(move |tree| {
							rebuild_hierarchy(tree, &st);
							rebuild_inspector(tree, &st, &tk_inner);
							sync_gizmo_from_selection(tree, &st);
							update_header_and_status(tree, &st, Some(text));
							let node = st.lock().unwrap().ids.map(|i| i.main_viewport);
							if menu && let Some(b) = node.map(|id| tree.bounds(id)) {
								super::selection::open_entity_menu(tree, &st, b.min + nimbus::math::Vec2::new(x, y));
							}
						});
					});
				}
			}
			let state = Arc::clone(&state);
			tasks.push_tree(move |tree| update_viewport_hud(tree, &state));
		});
	}
	{
		let state = Arc::clone(&state);
		let tasks = tasks.clone();
		methods.register("ViewportMouseMove", move |x: f32, y: f32| {
			let updated = {
				let mut guard = state.lock().unwrap();
				guard.camera.pointer = [x, y];
				let mode = guard.camera.drag_mode;
				if mode != CameraDragMode::None {
					let dx = x - guard.camera.last_x;
					let dy = y - guard.camera.last_y;
					guard.camera.last_x = x;
					guard.camera.last_y = y;
					match mode {
						CameraDragMode::Orbit => guard.camera.orbit(dx, dy),
						CameraDragMode::Pan => guard.camera.pan(dx, dy),
						CameraDragMode::Freelook => guard.camera.freelook(dx, dy),
						CameraDragMode::None => {}
					}
					guard.vp_ctrl.update_camera(guard.camera.view());
					true
				} else {
					false
				}
			};
			if updated {
				let state = Arc::clone(&state);
				tasks.push_tree(move |tree| {
					sync_gizmo_camera(tree, &state, false);
					update_viewport_hud(tree, &state);
				});
			}
		});
	}
	{
		let state = Arc::clone(&state);
		let tasks = tasks.clone();
		methods.register("ViewportScroll", move |_dx: f32, dy: f32| {
			let update_cam = {
				let mut guard = state.lock().unwrap();
				let (w, h) = guard.viewport_size;
				let (x, y) = (guard.camera.pointer[0], guard.camera.pointer[1]);
				guard.camera.zoom_at(dy, x, y, w as f32, h as f32);
				if guard.camera.drag_mode != CameraDragMode::Freelook {
					guard.vp_ctrl.update_camera(guard.camera.view());
					true
				} else {
					false
				}
			};
			let state = Arc::clone(&state);
			tasks.push_tree(move |tree| {
				if update_cam {
					sync_gizmo_camera(tree, &state, false);
				}
				update_viewport_hud(tree, &state);
			});
		});
	}
	{
		let state = Arc::clone(&state);
		let tasks = tasks.clone();
		methods.register("ViewportKey", move |key: String, pressed: bool| {
			enum KeyAction {
				None,
				Focus,
				GizmoMode(GizmoMode),
				RedrawFly,
			}

			let action = {
				let mut guard = state.lock().unwrap();
				let cam = &mut guard.camera;
				match key.as_str() {
					"Shift" | "ShiftLeft" | "ShiftRight" => cam.key_shift = pressed,
					"Alt" | "AltLeft" | "AltRight" => cam.key_alt = pressed,
					"Control" | "ControlLeft" | "ControlRight" => cam.key_ctrl = pressed,
					"w" | "W" => cam.key_w = pressed,
					"a" | "A" => cam.key_a = pressed,
					"s" | "S" => cam.key_s = pressed,
					"d" | "D" => cam.key_d = pressed,
					"q" | "Q" => cam.key_q = pressed,
					"e" | "E" => cam.key_e = pressed,
					_ => {}
				}

				if cam.drag_mode == CameraDragMode::Freelook {
					if pressed && matches!(key.as_str(), "w" | "W" | "a" | "A" | "s" | "S" | "d" | "D" | "q" | "Q" | "e" | "E") {
						KeyAction::RedrawFly
					} else {
						KeyAction::None
					}
				} else if pressed {
					match key.as_str() {
						"f" | "F" => KeyAction::Focus,
						"w" | "W" => KeyAction::GizmoMode(GizmoMode::Translate),
						"e" | "E" => KeyAction::GizmoMode(GizmoMode::Rotate),
						"r" | "R" => KeyAction::GizmoMode(GizmoMode::Scale),
						_ => KeyAction::None,
					}
				} else {
					KeyAction::None
				}
			};

			match action {
				KeyAction::Focus => {
					let state_inner = Arc::clone(&state);
					tasks.push_tree(move |tree| {
						focus_selected_entity(tree, &state_inner);
					});
				}
				KeyAction::GizmoMode(mode) => {
					let tg_id = state.lock().unwrap().ids.map(|i| i.transform_gizmo);
					tasks.push_tree(move |tree| {
						if let Some(id) = tg_id
							&& let Some(gizmo) = tree.get_widget_mut::<TransformGizmo>(id)
						{
							gizmo.mode = mode;
							tree.needs_redraw = true;
						}
					});
				}
				KeyAction::RedrawFly => {
					tasks.push_tree(move |tree| {
						tree.needs_redraw = true;
					});
				}
				KeyAction::None => {}
			}
		});
	}
	{
		let state = Arc::clone(&state);
		let tasks = tasks.clone();
		methods.register("ViewportFocusLost", move || {
			state.lock().unwrap().camera.clear_inputs();
			let state = Arc::clone(&state);
			tasks.push_tree(move |tree| {
				update_viewport_hud(tree, &state);
			});
		});
	}

	// Gizmo toolbar controls
	{
		let state = Arc::clone(&state);
		let tasks = tasks.clone();
		methods.register("GizmoModeChanged", move |idx: i32, _label: String| {
			let mode = match idx {
				1 => GizmoMode::Rotate,
				2 => GizmoMode::Scale,
				_ => GizmoMode::Translate,
			};
			let tg_id = state.lock().unwrap().ids.map(|i| i.transform_gizmo);
			tasks.push_tree(move |tree| {
				if let Some(id) = tg_id
					&& let Some(gizmo) = tree.get_widget_mut::<TransformGizmo>(id)
				{
					gizmo.mode = mode;
				}
			});
		});
	}
	{
		let state = Arc::clone(&state);
		let tasks = tasks.clone();
		methods.register("GizmoSpaceChanged", move |idx: i32, _label: String| {
			let space = match idx {
				1 => GizmoSpace::Local,
				_ => GizmoSpace::World,
			};
			let tg_id = state.lock().unwrap().ids.map(|i| i.transform_gizmo);
			tasks.push_tree(move |tree| {
				if let Some(id) = tg_id
					&& let Some(gizmo) = tree.get_widget_mut::<TransformGizmo>(id)
				{
					gizmo.space = space;
				}
			});
		});
	}
	{
		let state = Arc::clone(&state);
		let tasks = tasks.clone();
		methods.register("GizmoSnapChanged", move |enabled: bool| {
			let tg_id = state.lock().unwrap().ids.map(|i| i.transform_gizmo);
			tasks.push_tree(move |tree| {
				if let Some(id) = tg_id
					&& let Some(gizmo) = tree.get_widget_mut::<TransformGizmo>(id)
				{
					gizmo.snap.enabled = enabled;
				}
			});
		});
	}

	{
		let (state, tasks) = (Arc::clone(&state), tasks.clone());
		methods.register("GizmoTransformDone", move || {
			let (st, tk) = (Arc::clone(&state), tasks.clone());
			tasks.push_tree(move |tree| rebuild_inspector(tree, &st, &tk));
		});
	}

	// Gizmo 3D manipulation -> live in-memory ECS delta update
	{
		let state = Arc::clone(&state);
		let tasks = tasks.clone();
		methods.register("GizmoTransformChanged", move || {
			let state_inner = Arc::clone(&state);
			tasks.push_tree(move |tree| {
				let tg_id = state_inner.lock().unwrap().ids.map(|i| i.transform_gizmo);
				let Some(new_gtf) = tg_id.and_then(|id| tree.get_widget::<TransformGizmo>(id)).map(|g| g.transform) else {
					return;
				};

				let placed = mochi::math::Transform {
					translation: mochi::math::Vec3::new(new_gtf.translation.x, new_gtf.translation.y, new_gtf.translation.z),
					rotation: mochi::math::Quat::new(new_gtf.rotation.x, new_gtf.rotation.y, new_gtf.rotation.z, new_gtf.rotation.w),
					scale: mochi::math::Vec3::new(new_gtf.scale.x, new_gtf.scale.y, new_gtf.scale.z),
				};
				let refused = state_inner.lock().unwrap().place_selection(placed).err();
				if refused.is_some() {
					sync_gizmo_from_selection(tree, &state_inner);
				}
				update_header_and_status(tree, &state_inner, refused);
			});
		});
	}

	// OrientationGizmo snap presets & direct drag orbit
	{
		let state = Arc::clone(&state);
		let tasks = tasks.clone();
		methods.register("GizmoCameraSnap", move |preset: String| {
			let (yaw_rad, pitch_rad) = match preset.as_str() {
				"Right" => CameraViewPreset::Right.orbit_angles(),
				"Left" => CameraViewPreset::Left.orbit_angles(),
				"Top" => CameraViewPreset::Top.orbit_angles(),
				"Bottom" => CameraViewPreset::Bottom.orbit_angles(),
				"Back" => CameraViewPreset::Back.orbit_angles(),
				_ => CameraViewPreset::Front.orbit_angles(),
			};
			{
				let mut guard = state.lock().unwrap();
				guard.camera.yaw_deg = yaw_rad.to_degrees();
				guard.camera.pitch_deg = pitch_rad.to_degrees().clamp(-89.0, 89.0);
				guard.vp_ctrl.update_camera(guard.camera.view());
			}
			let state = Arc::clone(&state);
			tasks.push_tree(move |tree| {
				sync_gizmo_camera(tree, &state, true);
				update_viewport_hud(tree, &state);
			});
		});
	}
	{
		let state = Arc::clone(&state);
		let tasks = tasks.clone();
		methods.register("GizmoCameraOrbit", move |dyaw: f32, dpitch: f32| {
			{
				let mut guard = state.lock().unwrap();
				guard.camera.yaw_deg = (guard.camera.yaw_deg + dyaw.to_degrees()) % 360.0;
				guard.camera.pitch_deg = (guard.camera.pitch_deg + dpitch.to_degrees()).clamp(-89.0, 89.0);
				guard.vp_ctrl.update_camera(guard.camera.view());
			}
			let state = Arc::clone(&state);
			tasks.push_tree(move |tree| {
				sync_gizmo_camera(tree, &state, false);
				update_viewport_hud(tree, &state);
			});
		});
	}

	methods
}

/// The play buttons and the 2D button, as the state is now.
pub(super) fn show_play_state(tree: &mut UiTree, state: &Arc<Mutex<EditorState>>) {
	let (ids, playing, paused, free, flat) = {
		let guard = state.lock().unwrap();
		let Some(ids) = guard.ids else { return };
		(ids, guard.is_playing, guard.is_paused, guard.free_view, guard.camera.flat)
	};
	let on = |on: bool| if on { ButtonVariant::Filled } else { ButtonVariant::Outlined };
	let mut set = |id, label: &str, variant| {
		if let Some(button) = tree.get_widget_mut::<Button>(id) {
			button.label = label.to_string();
			button.variant = variant;
		}
	};
	set(ids.btn_pie_play, if playing { "■ Stop" } else { "▶ Play" }, if playing { ButtonVariant::Tonal } else { ButtonVariant::Filled });
	set(ids.btn_pause, if paused { "Resume" } else { "Pause" }, on(paused));
	set(ids.btn_2d, "2D", on(flat));
	set(ids.btn_free, "Look Around", on(free));
	tree.set_visible(ids.btn_pause, playing);
	tree.set_visible(ids.btn_step, playing);
	tree.set_visible(ids.btn_free, playing);
	tree.needs_layout = true;
	tree.needs_redraw = true;
}
