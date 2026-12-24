// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::path::Path;
use std::sync::{Arc, Mutex};

use mochi::project::ProjectConfig;
use mochi::core::{
	BackendInfo, available_ahi_backends, available_phi_backends, available_rhi_backends, resolve_ahi_info, resolve_phi_info,
	resolve_rhi_info, select_ahi_builder, select_phi_builder, select_rhi_builder,
};
use nimbus::core::{Anchor, ObjectID, TaskQueue, UiTree};
use nimbus::math::Color;
use nimbus::theme::{DColor, MonetRole};
#[cfg(not(target_os = "android"))]
use nimbus::ui::{TitleAlign, TitleBar};
use nimbus::ui::{Button, ButtonVariant, ComboBox, Dialog, Edit, HBox, Spacer, Switch, Text, Toast, ToastKind, VBox};

use super::console::push_console_log;
use super::state::EditorState;
use super::viewport::update_header_and_status;


fn backend_combo_data<T: ?Sized>(backends: &[BackendInfo<T>], current: Option<&str>) -> (Vec<String>, Vec<String>, usize) {
	let mut labels: Vec<String> = backends.iter().map(|b| b.id.to_string()).collect();
	let mut ids: Vec<String> = backends.iter().map(|b| b.id.to_string()).collect();

	if let Some(cur) = current.map(str::trim).filter(|s| !s.is_empty()) {
		if let Some(pos) = ids.iter().position(|id| id.eq_ignore_ascii_case(cur)) {
			return (labels, ids, pos);
		}
		labels.push(format!("{cur} (custom)"));
		ids.push(cur.to_string());
		let idx = ids.len() - 1;
		return (labels, ids, idx);
	}

	(labels, ids, 0)
}


pub fn load_project_config(project_dir: &Path) -> ProjectConfig {
	ProjectConfig::load(project_dir).unwrap_or_else(|_| {
		let default_rhi = resolve_rhi_info(None);
		let default_phi = resolve_phi_info(None);
		let default_ahi = resolve_ahi_info(None);
		ProjectConfig {
			root_dir: project_dir.to_path_buf(),
			rhi: default_rhi.map(|b| b.id.to_string()),
			phi: default_phi.map(|b| b.id.to_string()),
			ahi: default_ahi.map(|b| b.id.to_string()),
			..Default::default()
		}
	})
}


/// Opens Project Settings as a second native `Window` inside the same Nimbus `Application`.
#[cfg(not(target_os = "android"))]
pub fn open_project_settings_window(app_tasks: &TaskQueue, editor_tasks: &TaskQueue, state: &Arc<Mutex<EditorState>>) {
	let state_open = Arc::clone(state);
	let editor_tasks = editor_tasks.clone();

	app_tasks.push_app(move |app| {
		// Prevent opening duplicate Project Settings windows
		{
			let guard = state_open.lock().unwrap();
			if let Some(existing) = guard.settings_window
				&& app.window(existing).is_some()
			{
				return;
			}
		}

		let (initial_cfg, project_dir) = {
			let guard = state_open.lock().unwrap();
			(guard.project_config.clone(), guard.entry.project_dir.clone())
		};

		let handle = app.create_window(
			crate::studio_window_builder(format!("Project Settings — {}", initial_cfg.name), 600, 560)
				.frameless()
				.resizable(false)
				.build(),
		);
		state_open.lock().unwrap().settings_window = Some(handle);

		let Some(win) = app.window_mut(handle) else {
			return;
		};
		let settings_tasks = win.task_queue();
		let tree = win.tree_mut();
		let draft = Arc::new(Mutex::new(initial_cfg.clone()));

		let root_id = tree.insert_root(
			VBox::builder()
				.spacing(0.0)
				.paddings(0.0)
				.color(DColor::from(MonetRole::SurfaceContainerLow))
				.build(),
		);

		let tb_id = tree.insert_child(
			root_id,
			TitleBar::builder()
				.title(format!("Project Settings — {}", initial_cfg.name))
				.title_align(TitleAlign::Left)
				.background(MonetRole::SurfaceContainerHighest)
				.height(36.0)
				.show_maximize(false)
				.show_close(true)
				.build(),
		);
		tree.set_anchor(tb_id, Some(Anchor::TopFill));

		let content_id = tree.insert_child(
			root_id,
			VBox::builder()
				.spacing(12.0)
				.paddings(18.0)
				.color(Color::TRANSPARENT)
				.scrollable(true)
				.build(),
		);
		tree.set_anchor(content_id, Some(Anchor::Fill));

		build_project_settings_form(tree, content_id, &initial_cfg, Arc::clone(&draft), &settings_tasks);

		// Footer actions
		let footer = tree.insert_child(
			root_id,
			HBox::builder()
				.spacing(8.0)
				.paddings(12.0)
				.color(DColor::from(MonetRole::SurfaceContainerLow))
				.build(),
		);
		tree.set_anchor(footer, Some(Anchor::BottomFill));

		let path_label = tree.insert_child(
			footer,
			Text::builder()
				.text(project_dir.join("mochi.ron").to_string_lossy().replace('\\', "/"))
				.font_size(11.5)
				.color(DColor::from(MonetRole::OnSurfaceVariant))
				.build(),
		);
		tree.set_anchor(path_label, Some(Anchor::Fill));

		{
			let settings_tasks = settings_tasks.clone();
			let state_cancel = Arc::clone(&state_open);
			tree.insert_child(
				footer,
				Button::builder()
					.text("Cancel")
					.variant(ButtonVariant::Outlined)
					.on_click(move || {
						state_cancel.lock().unwrap().settings_window = None;
						settings_tasks.push_window(|win| win.close());
					})
					.build(),
			);
		}

		{
			let draft = Arc::clone(&draft);
			let settings_tasks = settings_tasks.clone();
			let editor_tasks = editor_tasks.clone();
			let state_save = Arc::clone(&state_open);
			tree.insert_child(
				footer,
				Button::builder()
					.text("Save")
					.variant(ButtonVariant::Filled)
					.on_click(move || {
						let cfg = normalize_config(draft.lock().unwrap().clone());
						let cfg_path = project_dir.join("mochi.ron");
						let cfg_path_str = cfg_path.to_string_lossy().to_string();
						match cfg.save_to_file(&cfg_path_str) {
							Ok(()) => {
								let summary = {
									let mut guard = state_save.lock().unwrap();
									guard.project_config = cfg;
									guard.settings_window = None;
									guard.backend_summary()
								};
								let state_ui = Arc::clone(&state_save);
								editor_tasks.push_tree(move |tree| {
									update_header_and_status(tree, &state_ui, Some(format!("Project settings saved ({summary})")));
									push_console_log(tree, &state_ui, "INFO", &format!("mochi.ron saved • {summary}"));
									Toast::builder()
										.title("Project Settings Saved")
										.message(summary)
										.kind(ToastKind::Success)
										.show(tree);
								});
								settings_tasks.push_window(|win| win.close());
							}
							Err(err) => {
								settings_tasks.push_tree(move |tree| {
									Toast::builder()
										.title("Save Error")
										.message(err)
										.kind(ToastKind::Error)
										.show(tree);
								});
							}
						}
					})
					.build(),
			);
		}

		tree.needs_layout = true;
		tree.needs_redraw = true;
	});
}


/// Android single-window fallback: opens Project Settings as a modal overlay dialog.
#[cfg(target_os = "android")]
pub fn open_project_settings_dialog(tree: &mut UiTree, state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue) {
	let Some(&root_id) = tree.roots.first() else {
		return;
	};

	let (initial_cfg, project_dir) = {
		let guard = state.lock().unwrap();
		(guard.project_config.clone(), guard.entry.project_dir.clone())
	};

	let draft = Arc::new(Mutex::new(initial_cfg.clone()));
	let dialog_id_slot: Arc<Mutex<Option<ObjectID>>> = Arc::new(Mutex::new(None));

	let close_dialog = {
		let tasks = tasks.clone();
		let slot = Arc::clone(&dialog_id_slot);
		Arc::new(move || {
			let dlg_id = slot.lock().unwrap().take();
			if let Some(id) = dlg_id {
				tasks.push_tree(move |tree| {
					tree.remove(id);
					tree.needs_layout = true;
					tree.needs_redraw = true;
				});
			}
		})
	};

	let dlg = {
		let on_close = Arc::clone(&close_dialog);
		Dialog::builder()
			.title("Project Settings (mochi.ron)")
			.open(true)
			.closable(true)
			.close_on_backdrop(true)
			.width(540.0)
			.spacing(12.0)
			.padding(18.0)
			.on_close(move || on_close())
			.build()
	};

	let dlg_id = tree.insert_overlay(root_id, dlg);
	*dialog_id_slot.lock().unwrap() = Some(dlg_id);

	let body = tree.insert_child(dlg_id, VBox::builder().spacing(12.0).color(Color::TRANSPARENT).build());
	tree.set_anchor(body, Some(Anchor::TopFill));

	build_project_settings_form(tree, body, &initial_cfg, Arc::clone(&draft), tasks);

	let actions = tree.insert_child(body, HBox::builder().spacing(8.0).color(Color::TRANSPARENT).build());
	tree.set_anchor(actions, Some(Anchor::TopFill));

	let spacer = tree.insert_child(actions, Spacer::default());
	tree.set_anchor(spacer, Some(Anchor::Fill));

	{
		let on_cancel = Arc::clone(&close_dialog);
		tree.insert_child(
			actions,
			Button::builder()
				.text("Cancel")
				.variant(ButtonVariant::Outlined)
				.on_click(move || on_cancel())
				.build(),
		);
	}

	{
		let draft = Arc::clone(&draft);
		let state = Arc::clone(state);
		let tasks = tasks.clone();
		let on_close = Arc::clone(&close_dialog);
		tree.insert_child(
			actions,
			Button::builder()
				.text("Save")
				.variant(ButtonVariant::Filled)
				.on_click(move || {
					let cfg = normalize_config(draft.lock().unwrap().clone());
					let cfg_path = project_dir.join("mochi.ron");
					let cfg_path_str = cfg_path.to_string_lossy().to_string();
					let state_inner = Arc::clone(&state);
					match cfg.save_to_file(&cfg_path_str) {
						Ok(()) => {
							state_inner.lock().unwrap().project_config = cfg;
							let summary = state_inner.lock().unwrap().backend_summary();
							on_close();
							tasks.push_tree(move |tree| {
								update_header_and_status(tree, &state_inner, Some(format!("Project settings saved ({summary})")));
								push_console_log(tree, &state_inner, "INFO", &format!("mochi.ron saved • {summary}"));
								Toast::builder()
									.title("Project Settings Saved")
									.message(summary)
									.kind(ToastKind::Success)
									.show(tree);
							});
						}
						Err(err) => {
							tasks.push_tree(move |tree| {
								push_console_log(tree, &state_inner, "ERR", &format!("Failed to write mochi.ron: {err}"));
								Toast::builder()
									.title("Save Error")
									.message(err)
									.kind(ToastKind::Error)
									.show(tree);
							});
						}
					}
				})
				.build(),
		);
	}

	tree.needs_layout = true;
	tree.needs_redraw = true;
}


/// Opens the "About Mochi Studio" modal dialog showing engine version and active backends.
pub fn open_about_dialog(tree: &mut UiTree, state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue) {
	let Some(&root_id) = tree.roots.first() else {
		return;
	};

	let (rhi, phi, ahi) = {
		let guard = state.lock().unwrap();
		(
			select_rhi_builder(guard.project_config.rhi.as_deref()),
			select_phi_builder(guard.project_config.phi.as_deref()),
			select_ahi_builder(guard.project_config.ahi.as_deref()),
		)
	};

	let dialog_id_slot: Arc<Mutex<Option<ObjectID>>> = Arc::new(Mutex::new(None));
	let close_dialog = {
		let tasks = tasks.clone();
		let slot = Arc::clone(&dialog_id_slot);
		Arc::new(move || {
			let dlg_id = slot.lock().unwrap().take();
			if let Some(id) = dlg_id {
				tasks.push_tree(move |tree| {
					tree.remove(id);
					tree.needs_layout = true;
					tree.needs_redraw = true;
				});
			}
		})
	};

	let dlg = {
		let on_close = Arc::clone(&close_dialog);
		Dialog::builder()
			.title("About Mochi Studio")
			.open(true)
			.closable(true)
			.close_on_backdrop(true)
			.width(460.0)
			.spacing(12.0)
			.padding(20.0)
			.on_close(move || on_close())
			.build()
	};

	let dlg_id = tree.insert_overlay(root_id, dlg);
	*dialog_id_slot.lock().unwrap() = Some(dlg_id);

	let body = tree.insert_child(dlg_id, VBox::builder().spacing(8.0).color(Color::TRANSPARENT).build());
	tree.set_anchor(body, Some(Anchor::TopFill));

	let heading = tree.insert_child(
		body,
		Text::builder()
			.text(format!("Mochi Studio v{}", env!("CARGO_PKG_VERSION")))
			.font_size(18.0)
			.color(DColor::from(MonetRole::Primary))
			.build(),
	);
	tree.set_anchor(heading, Some(Anchor::TopFill));

	let sub = tree.insert_child(
		body,
		Text::builder()
			.text("QAOS 3D Game Engine & Studio Environment — MPL-2.0")
			.font_size(13.0)
			.color(DColor::from(MonetRole::OnSurface))
			.build(),
	);
	tree.set_anchor(sub, Some(Anchor::TopFill));

	add_section_header(tree, body, "Active Engine Backends");

	for line in [
		format!("RHI (Graphics): {}", rhi.id),
		format!("PHI (Physics): {}", phi.id),
		format!("AHI (Audio): {}", ahi.id),
		"UI: Nimbus UI (QDL • Material 3 Monet)".to_string(),
	] {
		let id = tree.insert_child(
			body,
			Text::builder()
				.text(line)
				.font_size(12.5)
				.color(DColor::from(MonetRole::OnSurfaceVariant))
				.build(),
		);
		tree.set_anchor(id, Some(Anchor::TopFill));
	}

	let footer = tree.insert_child(body, HBox::builder().spacing(8.0).color(Color::TRANSPARENT).build());
	tree.set_anchor(footer, Some(Anchor::TopFill));

	let spacer = tree.insert_child(footer, Spacer::default());
	tree.set_anchor(spacer, Some(Anchor::Fill));

	{
		let on_close = Arc::clone(&close_dialog);
		tree.insert_child(
			footer,
			Button::builder()
				.text("Close")
				.variant(ButtonVariant::Filled)
				.on_click(move || on_close())
				.build(),
		);
	}

	tree.needs_layout = true;
	tree.needs_redraw = true;
}


fn normalize_config(mut cfg: ProjectConfig) -> ProjectConfig {
	if cfg.rhi.is_none() {
		cfg.rhi = Some(select_rhi_builder(None).id.to_string());
	}
	if cfg.phi.is_none() {
		cfg.phi = Some(select_phi_builder(None).id.to_string());
	}
	if cfg.ahi.is_none() {
		cfg.ahi = Some(select_ahi_builder(None).id.to_string());
	}
	cfg
}


fn build_project_settings_form(
	tree: &mut UiTree,
	body: ObjectID,
	initial_cfg: &ProjectConfig,
	draft: Arc<Mutex<ProjectConfig>>,
	tasks: &TaskQueue,
) {
	// --- Section 1: General ---
	add_section_header(tree, body, "General");

	{
		let draft = Arc::clone(&draft);
		let id = tree.insert_child(
			body,
			Edit::builder()
				.title("Project Name")
				.text(initial_cfg.name.clone())
				.on_changed(move |val: String| {
					draft.lock().unwrap().name = val;
				})
				.build(),
		);
		tree.set_anchor(id, Some(Anchor::TopFill));
	}

	let ver_scene_row = tree.insert_child(body, HBox::builder().spacing(10.0).color(Color::TRANSPARENT).build());
	tree.set_anchor(ver_scene_row, Some(Anchor::TopFill));

	{
		let draft = Arc::clone(&draft);
		let id = tree.insert_child(
			ver_scene_row,
			Edit::builder()
				.title("Version")
				.text(initial_cfg.version.clone())
				.on_changed(move |val: String| {
					draft.lock().unwrap().version = val;
				})
				.build(),
		);
		tree.set_anchor(id, Some(Anchor::Fill));
	}
	{
		let draft = Arc::clone(&draft);
		let id = tree.insert_child(
			ver_scene_row,
			Edit::builder()
				.title("Startup Scene")
				.text(initial_cfg.scene.start_scene.clone())
				.on_changed(move |val: String| {
					draft.lock().unwrap().scene.start_scene = val;
				})
				.build(),
		);
		tree.set_anchor(id, Some(Anchor::Fill));
	}

	// --- Section 2: Window ---
	add_section_header(tree, body, "Window");

	{
		let draft = Arc::clone(&draft);
		let id = tree.insert_child(
			body,
			Edit::builder()
				.title("Window Title")
				.text(initial_cfg.window.title.clone())
				.on_changed(move |val: String| {
					draft.lock().unwrap().window.title = val;
				})
				.build(),
		);
		tree.set_anchor(id, Some(Anchor::TopFill));
	}

	let res_row = tree.insert_child(body, HBox::builder().spacing(10.0).color(Color::TRANSPARENT).build());
	tree.set_anchor(res_row, Some(Anchor::TopFill));

	{
		let draft = Arc::clone(&draft);
		let id = tree.insert_child(
			res_row,
			Edit::builder()
				.title("Width")
				.text(initial_cfg.window.width.to_string())
				.on_changed(move |val: String| {
					if let Ok(w) = val.trim().parse::<u32>()
						&& w >= 320
					{
						draft.lock().unwrap().window.width = w;
					}
				})
				.build(),
		);
		tree.set_anchor(id, Some(Anchor::Fill));
	}
	{
		let draft = Arc::clone(&draft);
		let id = tree.insert_child(
			res_row,
			Edit::builder()
				.title("Height")
				.text(initial_cfg.window.height.to_string())
				.on_changed(move |val: String| {
					if let Ok(h) = val.trim().parse::<u32>()
						&& h >= 240
					{
						draft.lock().unwrap().window.height = h;
					}
				})
				.build(),
		);
		tree.set_anchor(id, Some(Anchor::Fill));
	}

	{
		let draft = Arc::clone(&draft);
		let id = tree.insert_child(
			body,
			Switch::builder()
				.text("VSync (Vertical Sync)")
				.checked(initial_cfg.window.vsync)
				.on_changed(move |checked: bool| {
					draft.lock().unwrap().window.vsync = checked;
				})
				.build(),
		);
		tree.set_anchor(id, Some(Anchor::TopFill));
	}

	// --- Section 3: Engine Backends (RHI / PHI / AHI) ---
	add_section_header(tree, body, "Engine Backends (RHI / PHI / AHI)");

	{
		let rhi_list = available_rhi_backends();
		let (labels, ids, selected) = backend_combo_data(&rhi_list, initial_cfg.rhi.as_deref());
		let draft = Arc::clone(&draft);
		let id = tree.insert_child(
			body,
			ComboBox::builder()
				.title("RHI (Graphics Backend)")
				.items(labels)
				.selected(selected)
				.on_changed(move |idx: usize, _label: String| {
					if let Some(id_str) = ids.get(idx) {
						draft.lock().unwrap().rhi = Some(id_str.clone());
					}
				})
				.build(),
		);
		tree.set_anchor(id, Some(Anchor::TopFill));
	}

	{
		let phi_list = available_phi_backends();
		let (labels, ids, selected) = backend_combo_data(&phi_list, initial_cfg.phi.as_deref());
		let draft = Arc::clone(&draft);
		let id = tree.insert_child(
			body,
			ComboBox::builder()
				.title("PHI (Physics Backend)")
				.items(labels)
				.selected(selected)
				.on_changed(move |idx: usize, _label: String| {
					if let Some(id_str) = ids.get(idx) {
						draft.lock().unwrap().phi = Some(id_str.clone());
					}
				})
				.build(),
		);
		tree.set_anchor(id, Some(Anchor::TopFill));
	}

	{
		let ahi_list = available_ahi_backends();
		let (labels, ids, selected) = backend_combo_data(&ahi_list, initial_cfg.ahi.as_deref());
		let draft = Arc::clone(&draft);
		let id = tree.insert_child(
			body,
			ComboBox::builder()
				.title("AHI (Audio Backend)")
				.items(labels)
				.selected(selected)
				.on_changed(move |idx: usize, _label: String| {
					if let Some(id_str) = ids.get(idx) {
						draft.lock().unwrap().ahi = Some(id_str.clone());
					}
				})
				.build(),
		);
		tree.set_anchor(id, Some(Anchor::TopFill));
	}

	// --- Section 4: Input ---
	add_section_header(tree, body, "Input Actions");
	super::input_actions::build_input_actions_section(tree, body, &draft, tasks);

	// --- Section 5: Audio Buses ---
	add_section_header(tree, body, "Audio Buses");
	super::audio_buses::build_audio_bus_section(tree, body, &draft, tasks);
}


fn add_section_header(tree: &mut UiTree, parent: ObjectID, title: &str) {
	let id = tree.insert_child(
		parent,
		Text::builder()
			.text(title)
			.font_size(13.0)
			.color(DColor::from(MonetRole::Primary))
			.build(),
	);
	tree.set_anchor(id, Some(Anchor::TopFill));
}
