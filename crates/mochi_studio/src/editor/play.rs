// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın
//! Play in the editor: what the keyboard and mouse do while the game has them, and getting its scripts ready.


use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use mochi_editor::{NodeSource, Tx};
use mochi_files::document::Document;
use nimbus::core::{RawInput, TaskQueue, UiTree, Window};
use nimbus::core::winit::dpi::PhysicalPosition;
use nimbus::core::winit::event::{ElementState, MouseButton, WindowEvent};
use nimbus::core::winit::keyboard::{KeyCode, PhysicalKey};
use nimbus::ext::inspector::{Prompt, open_prompt};
use nimbus::math::Vec2;
use nimbus::ui::{Toast, ToastKind};

use crate::viewport_renderer::GameInput;
use super::console::push_console_log;
use super::state::EditorState;


/// Keys of the editor that the game never gets.
const EDITOR_KEYS: [KeyCode; 5] = [KeyCode::F5, KeyCode::F6, KeyCode::F7, KeyCode::F8, KeyCode::F9];

/// Gives the input over the viewport to the running game.
pub fn install_input(tasks: &TaskQueue, state: &Arc<Mutex<EditorState>>) {
	let state = Arc::downgrade(state);
	tasks.push_window(move |window| {
		// The game has the keyboard after a click into it, until one beside it.
		let (mut focused, mut pressed, mut was_live, mut cursor) = (true, 0usize, false, Vec2::ZERO);
		window.set_input_tap(Some(Box::new(move |window, input| {
			let Some(state) = state.upgrade() else { return false };
			let (live, vp, view) = {
				let guard = state.lock().unwrap();
				let live = guard.is_playing && !guard.is_paused && !guard.free_view;
				(live, guard.vp_ctrl.clone(), guard.ids.map(|i| i.main_viewport))
			};
			if live != was_live {
				(was_live, focused, pressed) = (live, live, 0);
				if !live {
					release(window, &vp);
				}
			}
			let Some(view) = view.filter(|_| live) else { return false };
			let captured = window.is_cursor_captured();
			let send = |event: &WindowEvent| vp.game_input(GameInput::Window(Box::new(event.clone())));
			let event = match input {
				RawInput::Device(event) => {
					if captured {
						vp.game_input(GameInput::Device(event.clone()));
					}
					return false;
				}
				RawInput::Window(event) => event,
			};
			let over = captured || window.tree.hit_test(cursor) == Some(view);
			match event {
				WindowEvent::CursorMoved { device_id, position } => {
					let scale = window.scale_factor();
					cursor = Vec2::new(position.x as f32 / scale, position.y as f32 / scale);
					let from = window.tree.bounds(view).min;
					let position = PhysicalPosition::new(position.x - f64::from(from.x * scale), position.y - f64::from(from.y * scale));
					send(&WindowEvent::CursorMoved { device_id: *device_id, position });
					captured || pressed > 0
				}
				WindowEvent::MouseInput { state: ElementState::Pressed, button, .. } => {
					focused = over;
					if over && *button == MouseButton::Left && !captured {
						window.tree.set_focus(Some(view));
					}
					if over {
						pressed += 1;
						send(event);
					}
					over
				}
				WindowEvent::MouseInput { .. } => {
					send(event);
					pressed = pressed.saturating_sub(1);
					over && focused
				}
				WindowEvent::MouseWheel { .. } if over => {
					send(event);
					true
				}
				WindowEvent::KeyboardInput { event: key, .. } => {
					if key.state == ElementState::Released {
						send(event);
						return false;
					}
					let modifiers = window.tree.modifiers;
					let editor = matches!(key.physical_key, PhysicalKey::Code(code) if EDITOR_KEYS.contains(&code));
					if !focused || editor || (!captured && modifiers.ctrl) {
						return false;
					}
					if key.physical_key == PhysicalKey::Code(KeyCode::Escape) && captured {
						window.set_cursor_captured(false);
						vp.game_input(GameInput::Captured(false));
					}
					send(event);
					true
				}
				WindowEvent::Focused(false) => {
					release(window, &vp);
					false
				}
				_ => false,
			}
		})));
	});
}

fn release(window: &mut Window, vp: &crate::viewport_renderer::ViewportController) {
	if window.is_cursor_captured() {
		window.set_cursor_captured(false);
	}
	vp.game_input(GameInput::Released);
}

/// Where the open scene is kept while its game runs: a script that crashes takes the editor with it.
pub fn rescue_path(state: &EditorState) -> PathBuf {
	let name = state.entry.scene_path.file_name().unwrap_or_default();
	state.entry.project_dir.join("target/studio/rescue").join(name)
}

/// Starts the game of the open scene in the viewport, or ends it.
pub fn toggle(state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue) {
	if !state.lock().unwrap().has_scene() {
		return super::commands::refuse(state, tasks, "Open a scene to play it");
	}
	let start = {
		let mut guard = state.lock().unwrap();
		if guard.is_preparing {
			return;
		}
		if guard.is_playing {
			(guard.is_playing, guard.is_paused, guard.free_view) = (false, false, false);
			guard.vp_ctrl.stop();
			guard.reload_viewport_scene();
			let _ = std::fs::remove_file(rescue_path(&guard));
		} else {
			guard.is_preparing = true;
		}
		guard.is_preparing
	};
	if !start {
		return show(state, tasks, "Stopped; the scene is as before");
	}
	let (st, tk) = (Arc::clone(state), tasks.clone());
	prepare(state, tasks, move |scripts| {
		{
			let mut guard = st.lock().unwrap();
			guard.is_preparing = false;
			let Some(scripts) = scripts else { return };
			(guard.is_playing, guard.is_paused, guard.free_view) = (true, false, false);
			guard.reload_viewport_scene();
			let (st, tk) = (Arc::clone(&st), tk.clone());
			guard.vp_ctrl.play(scripts, move || {
				if st.lock().unwrap().is_playing {
					toggle(&st, &tk);
				}
			});
		}
		show(&st, &tk, "Playing: F5 stops, F9 looks around, Escape frees the mouse");
	});
}

fn show(state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue, text: &'static str) {
	let state = Arc::clone(state);
	tasks.push_tree(move |tree| {
		let (ids, playing) = {
			let guard = state.lock().unwrap();
			(guard.ids, guard.is_playing)
		};
		match ids {
			Some(ids) if playing => tree.set_visible(ids.transform_gizmo, false),
			_ => super::sync_gizmo_from_selection(tree, &state),
		}
		super::methods::show_play_state(tree, &state);
		super::viewport::update_viewport_hud(tree, &state);
		super::viewport::update_header_and_status(tree, &state, Some(text.to_string()));
		push_console_log(tree, &state, "PLAY", text);
	});
}

/// Compiles what changed in the project, then calls `then` with whether there are scripts to run; with `None` when
/// they do not compile.
fn prepare(state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue, then: impl FnOnce(Option<bool>) + Send + 'static) {
	let (project, scripts, unsaved, rescue) = {
		let guard = state.lock().unwrap();
		let document = guard.scene.document();
		let mut open: Vec<_> = document.entities.iter().collect();
		let mut scripts = false;
		while let Some(entity) = open.pop() {
			scripts |= entity.has("Scripts") || entity.prefab.is_some();
			open.extend(&entity.children);
		}
		let text = document.to_text();
		let saved = std::fs::read_to_string(&guard.entry.scene_path).ok().and_then(|t| Document::from_text(&t).ok());
		let unsaved = saved.is_none_or(|d| d.to_text() != text).then_some(text);
		(guard.entry.project_dir.clone(), scripts, unsaved, rescue_path(&guard))
	};
	if !scripts || cfg!(target_os = "android") {
		return then(Some(false));
	}
	if let Some(text) = unsaved {
		let _ = rescue.parent().map(std::fs::create_dir_all);
		let _ = std::fs::write(&rescue, text);
	}
	let (state, tasks) = (Arc::clone(state), tasks.clone());
	std::thread::spawn(move || {
		let result = crate::projects::compile(&project);
		then(result.is_ok().then_some(true));
		if let Err(e) = result {
			tasks.push_tree(move |tree| {
				for line in e.lines().filter(|l| !l.trim().is_empty()) {
					push_console_log(tree, &state, "ERR", line);
				}
				Toast::builder()
					.title("The Project Does Not Compile")
					.message("The errors are in the console.")
					.kind(ToastKind::Error)
					.show(tree);
			});
		}
	});
}

/// Offers the unsaved scene of a run that ended with the editor.
pub fn offer_rescue(tree: &mut UiTree, state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue) {
	let path = rescue_path(&state.lock().unwrap());
	let Some(old) = std::fs::read_to_string(&path).ok().and_then(|t| Document::from_text(&t).ok()) else { return };
	let prompt = Prompt {
		title: "Restore Unsaved Changes?".to_string(),
		message: "Studio ended while this scene was playing. Its unsaved changes were kept.".to_string(),
		input: None,
		ok: "Restore".into(),
	};
	let (state, tasks_done) = (Arc::clone(state), tasks.clone());
	open_prompt(tree, prompt, move |_| {
		let result = state.lock().unwrap().edit("Restore the scene", None, |tx| restore(tx, &old));
		match result {
			Ok(()) => {
				let _ = std::fs::remove_file(&path);
				super::commands::push_refresh(&state, &tasks_done, "OK", "The unsaved changes are back".to_string());
			}
			Err(e) => super::commands::refuse(&state, &tasks_done, e),
		}
	});
}

fn restore(tx: &mut Tx, old: &Document) -> Result<(), String> {
	let now: Vec<Option<u64>> = tx.doc().document().entities.iter().map(|e| e.id).collect();
	for (i, id) in now.iter().enumerate().rev() {
		if !old.entities.iter().any(|e| e.id == *id) {
			tx.remove_node(&NodeSource::Own(vec![i]))?;
		}
	}
	for entity in &old.entities {
		if now.contains(&entity.id) {
			tx.replace_entity(entity.clone())?;
		} else {
			tx.insert_entity(None, entity.clone())?;
		}
	}
	Ok(())
}
