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
		Arc::new(move || {
			let (now_playing, ids) = {
				let mut guard = state.lock().unwrap();
				guard.is_playing = !guard.is_playing;
				let playing = guard.is_playing;
				if playing {
					guard.reload_viewport_scene();
				}
				guard.vp_ctrl.set_playing(playing);
				(playing, guard.ids)
			};

			let state_inner = Arc::clone(&state);
			tasks.push_tree(move |tree| {
				if let Some(ids) = ids {
					if let Some(btn) = tree.get_widget_mut::<Button>(ids.btn_pie_play) {
						if now_playing {
							btn.label = "■ Stop".to_string();
							btn.variant = ButtonVariant::Tonal;
						} else {
							btn.label = "▶ Play".to_string();
							btn.variant = ButtonVariant::Filled;
						}
					}
					if now_playing {
						tree.set_visible(ids.transform_gizmo, false);
					} else {
						sync_gizmo_from_selection(tree, &state_inner);
					}
				}
				let msg = if now_playing {
					"Play-in-Editor (PIE) simulation started"
				} else {
					"Play-in-Editor stopped, scene restored"
				};
				update_viewport_hud(tree, &state_inner);
				update_header_and_status(tree, &state_inner, Some(msg.to_string()));
				push_console_log(tree, &state_inner, "PIE", msg);
			});
		})
	};

	let do_export_android = {
		let state = Arc::clone(&state);
		let tasks = tasks.clone();
		Arc::new(move || {
			#[cfg(not(target_os = "android"))]
			{
				let (project_dir, project_name) = {
					let guard = state.lock().unwrap();
					(guard.entry.project_dir.clone(), guard.project_config.name.clone())
				};

				let state_start = Arc::clone(&state);
				tasks.push_tree(move |tree| {
					push_console_log(tree, &state_start, "EXPORT", "Exporting Android APK...");
					Toast::builder()
						.title("Exporting Android APK")
						.message("Packaging and signing in background...")
						.kind(ToastKind::Info)
						.show(tree);
				});

				let state_done = Arc::clone(&state);
				let tasks_done = tasks.clone();
				std::thread::spawn(move || {
					let res = projects::export_android_apk(&project_dir, &project_name);
					tasks_done.push_tree(move |tree| match res {
						Ok(apk_path) => {
							let msg = format!("APK ready: {}", apk_path.display());
							push_console_log(tree, &state_done, "EXPORT", &msg);
							update_header_and_status(tree, &state_done, Some(msg.clone()));
							Toast::builder()
								.title("Android APK Built")
								.message(msg)
								.kind(ToastKind::Success)
								.show(tree);
						}
						Err(err) => {
							push_console_log(tree, &state_done, "ERR", &err);
							Toast::builder()
								.title("Android Export Error")
								.message(err)
								.kind(ToastKind::Error)
								.show(tree);
						}
					});
				});
			}
			#[cfg(target_os = "android")]
			{
				let _ = &state;
				tasks.push_tree(|tree| {
					Toast::builder()
						.title("Android Mode")
						.message("Android APK export is supported on desktop Mochi Studio.")
						.kind(ToastKind::Info)
						.show(tree);
				});
			}
		})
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
	{
		let state = Arc::clone(&state);
		let tasks = tasks.clone();
		methods.register("EditorDeleteEntity", move || {
			delete_selected_entity(&state, &tasks);
		});
	}

	// MenuBar actions
	{
		let state = Arc::clone(&state);
		let tasks = tasks.clone();
		let app_tasks = app_tasks.clone();
		methods.register("OnMenuAction", move |action: String, _menu: String| match action.as_str() {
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
			"EditDuplicateEntity" => duplicate_selected_entity(&state, &tasks),
			"EditDeleteEntity" => delete_selected_entity(&state, &tasks),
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
			"OpenExportCenter" => {
				let (project_dir, project_name) = {
					let g = state.lock().unwrap();
					(g.entry.project_dir.clone(), g.project_config.name.clone())
				};
				let presets = super::export::ExportPresetsFile::load_or_default(&project_dir, &project_name);
				let _ = presets.save(&project_dir);
				let report = super::export::validate_project_for_export(&project_dir);
				let state_inner = Arc::clone(&state);
				tasks.push_tree(move |tree| {
					if report.is_ok() {
						let msg = format!(
							"Export Center ready ({} profiles, export_presets.ron verified).",
							presets.presets.len()
						);
						Toast::builder()
							.title("Export Center")
							.message(msg.clone())
							.kind(ToastKind::Success)
							.show(tree);
						push_console_log(tree, &state_inner, "EXPORT", &msg);
					} else {
						let msg = format!("Export validation error: {}", report.errors.join(" | "));
						Toast::builder()
							.title("Export Validation Error")
							.message(msg.clone())
							.kind(ToastKind::Error)
							.show(tree);
						push_console_log(tree, &state_inner, "ERR", &msg);
					}
				});
			}
			"ExportAndroid" => do_export_android(),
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
		});
	}

	// Dock pane activated (switches active scene & reparents 3D viewport into the clicked scene DockPane)
	{
		let state = Arc::clone(&state);
		let tasks = tasks.clone();
		methods.register("OnDockPaneActivated", move |title: String| {
			let st = Arc::clone(&state);
			let tk = tasks.clone();
			tasks.push_tree(move |tree| {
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
					&& !super::material_editor::handle_pane_closed(&st, &title)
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
			let Ok(idx) = id.parse::<usize>() else {
				return;
			};
			{
				let mut guard = state.lock().unwrap();
				if idx < guard.scene.entities.len() {
					guard.selected_index = Some(idx);
					guard.vp_ctrl.set_selection(Some(idx));
				} else {
					return;
				}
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
		methods.register("OnVfsReveal", move || {
			let dir = state.lock().unwrap().entry.project_dir.clone();
			asset_browser::reveal_in_file_manager(&dir);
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
		let state = Arc::clone(&state);
		let tasks = tasks.clone();
		methods.register("OnVfsSelected", move |id: String, _label: String| {
			let dir = state.lock().unwrap().entry.project_dir.clone();
			if let Some(vfs_uri) = id.strip_prefix("file:")
				&& let Ok(parsed) = mochi::asset::VfsPath::parse(vfs_uri)
			{
				let os_path = dir.join(&parsed.rel);
				let kind = mochi_nimbus::AssetKind::from_path(&os_path);
				if kind == mochi_nimbus::AssetKind::Scene {
					super::commands::open_scene_in_viewport_tab(&state, &tasks, os_path);
					return;
				}
				if parsed.rel.to_ascii_lowercase().ends_with(".hdr") {
					let st = Arc::clone(&state);
					let tk = tasks.clone();
					let rel = parsed.rel.clone();
					tasks.push_tree(move |tree| super::hdri_import::open_hdri_import_dialog(tree, &st, &tk, rel));
					return;
				}
				if parsed.rel.ends_with(".mshader.ron") {
					let st = Arc::clone(&state);
					let tk = tasks.clone();
					tasks.push_tree(move |tree| {
						super::shader_builder::open_shader_builder_file(tree, &st, &tk, os_path);
					});
					return;
				}
				if parsed.rel.ends_with(".masset.ron") {
					let asset_res = std::fs::read_to_string(&os_path)
						.map_err(|e| format!("Failed to read asset: {e}"))
						.and_then(|src| {
							ron::from_str::<mochi_files::masset_raw::RawAsset>(&src)
								.map_err(|e| format!("Invalid .masset.ron: {e}"))
						});
					match asset_res {
						Ok(raw) => match raw.source {
							mochi_files::masset_raw::AssetSource::ShaderGraph(rel) => {
								let candidate = dir.join(&rel);
								let graph_path = if candidate.exists() {
									candidate
								} else {
									os_path.parent().unwrap_or(&dir).join(&rel)
								};
								let st = Arc::clone(&state);
								let tk = tasks.clone();
								tasks.push_tree(move |tree| {
									super::shader_builder::open_shader_builder_file(tree, &st, &tk, graph_path);
								});
							}
							mochi_files::masset_raw::AssetSource::File(_)
							| mochi_files::masset_raw::AssetSource::Primitive(_)
							| mochi_files::masset_raw::AssetSource::Material => {
								let st = Arc::clone(&state);
								let tk = tasks.clone();
								tasks.push_tree(move |tree| {
									super::material_editor::open_material_editor_tab(tree, &st, &tk, os_path);
								});
							}
							mochi_files::masset_raw::AssetSource::Hdri(_) => {
								let msg = format!("HDRI asset: {vfs_uri} (can be assigned from Sky & IBL section)");
								let st = Arc::clone(&state);
								tasks.push_tree(move |tree| {
									push_console_log(tree, &st, "VFS", &msg);
									update_header_and_status(tree, &st, Some(msg));
								});
							}
							mochi_files::masset_raw::AssetSource::Shader { .. } => {
								let msg = format!("QW shader asset: {vfs_uri}");
								let st = Arc::clone(&state);
								tasks.push_tree(move |tree| {
									push_console_log(tree, &st, "VFS", &msg);
									update_header_and_status(tree, &st, Some(msg));
								});
							}
						},
						Err(err) => {
							let st = Arc::clone(&state);
							tasks.push_tree(move |tree| {
								push_console_log(tree, &st, "ERROR", &err);
							});
						}
					}
					return;
				}
				if parsed.rel.ends_with(".mprefab.ron") {
					let spawn_res: Result<String, String> = std::fs::read_to_string(&os_path)
						.map_err(|e| format!("Failed to read prefab: {e}"))
						.and_then(|src| mochi_files::document::Document::from_text(&src).map_err(|e| format!("Invalid .mprefab.ron: {e}")))
						.map(|_| {
							let label = super::state::scene_title(std::path::Path::new(&parsed.rel));
							let mut guard = state.lock().unwrap();
							guard.record_undo(format!("Add Prefab: {label}"));
							let new_idx = guard.scene.entities.len();
							let mut instance = super::scene_doc::new_entity(label.clone(), mochi::math::Vec3::ZERO, Vec::new());
							instance.prefab = Some(parsed.rel.clone());
							guard.scene.entities.push(instance.clone());
							guard.selected_index = Some(new_idx);
							guard.dirty = true;
							guard.vp_ctrl.add_entity(instance);
							guard.vp_ctrl.set_selection(guard.selected_index);
							label
						});
					let st = Arc::clone(&state);
					let tk = tasks.clone();
					tasks.push_tree(move |tree| match spawn_res {
						Ok(label) => {
							super::hierarchy::rebuild_hierarchy(tree, &st);
							super::inspector::rebuild_inspector(tree, &st, &tk);
							super::viewport::sync_gizmo_from_selection(tree, &st);
							super::viewport::update_header_and_status(tree, &st, Some(format!("Added prefab to scene: {label}")));
							super::console::push_console_log(tree, &st, "INFO", &format!("Added prefab to scene: {label}"));
						}
						Err(err) => {
							super::console::push_console_log(tree, &st, "ERROR", &err);
						}
					});
					return;
				}
				let msg = format!("Selected VFS asset: {vfs_uri} [{}]", kind.badge());
				let st = Arc::clone(&state);
				tasks.push_tree(move |tree| {
					push_console_log(tree, &st, "VFS", &msg);
					update_header_and_status(tree, &st, Some(msg));
				});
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
			let (picked_changed, picked_name) = {
				let mut guard = state.lock().unwrap();
				let x = args.first().and_then(|v| v.as_f32()).unwrap_or(guard.camera.last_x);
				let y = args.get(1).and_then(|v| v.as_f32()).unwrap_or(guard.camera.last_y);
				let was_left_click = guard.camera.press_button == 0
					&& !guard.camera.key_alt
					&& !guard.is_playing
					&& (x - guard.camera.press_x).hypot(y - guard.camera.press_y) < 4.0;

				guard.camera.drag_mode = CameraDragMode::None;
				guard.camera.press_button = -1;

				if was_left_click {
					let (vp_w, vp_h) = guard.viewport_size;
					if let Some((origin, dir)) = guard.camera.screen_ray(x, y, vp_w as f32, vp_h as f32) {
						let hit = pick_entity_from_scene(&guard.scene, origin, dir);
						if hit != guard.selected_index {
							guard.selected_index = hit;
							guard.vp_ctrl.set_selection(hit);
							let label = hit.and_then(|i| guard.scene.entities.get(i).map(|e| entity_display_name(e, i)));
							(true, label)
						} else {
							(false, None)
						}
					} else {
						(false, None)
					}
				} else {
					(false, None)
				}
			};
			let state = Arc::clone(&state);
			let tasks_inner = tasks.clone();
			tasks.push_tree(move |tree| {
				if picked_changed {
					rebuild_hierarchy(tree, &state);
					rebuild_inspector(tree, &state, &tasks_inner);
					sync_gizmo_from_selection(tree, &state);
					let msg = match picked_name {
						Some(name) => format!("Selected: {name}"),
						None => "Selection cleared".to_string(),
					};
					update_header_and_status(tree, &state, Some(msg));
				}
				update_viewport_hud(tree, &state);
			});
		});
	}
	{
		let state = Arc::clone(&state);
		let tasks = tasks.clone();
		methods.register("ViewportMouseMove", move |x: f32, y: f32| {
			let updated = {
				let mut guard = state.lock().unwrap();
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
				guard.camera.zoom(dy);
				if guard.camera.drag_mode != CameraDragMode::Freelook {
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

				let new_tf = mochi::ecs::LocalTransform(mochi::math::Transform {
					translation: mochi::math::Vec3::new(new_gtf.translation.x, new_gtf.translation.y, new_gtf.translation.z),
					rotation: mochi::math::Quat::new(new_gtf.rotation.x, new_gtf.rotation.y, new_gtf.rotation.z, new_gtf.rotation.w),
					scale: mochi::math::Vec3::new(new_gtf.scale.x, new_gtf.scale.y, new_gtf.scale.z),
				});

				{
					let mut guard = state_inner.lock().unwrap();
					if let Some(idx) = guard.selected_index {
						if let Some(entity) = guard.scene.entities.get_mut(idx) {
							super::scene_doc::set_transform(entity, &new_tf);
							guard.dirty = true;
						}
						guard.vp_ctrl.set_transform(idx, &new_tf);
					}
				}
				update_header_and_status(tree, &state_inner, None);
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
				let (yaw, pitch, dist, target) = (
					guard.camera.yaw_deg,
					guard.camera.pitch_deg,
					guard.camera.distance,
					guard.camera.target,
				);
				guard.vp_ctrl.update_camera(yaw, pitch, dist, target);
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
				let (yaw, pitch, dist, target) = (
					guard.camera.yaw_deg,
					guard.camera.pitch_deg,
					guard.camera.distance,
					guard.camera.target,
				);
				guard.vp_ctrl.update_camera(yaw, pitch, dist, target);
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
