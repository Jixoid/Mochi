// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use mochi::core::{
	BackendInfo, available_ahi_backends, available_phi_backends, available_rhi_backends, resolve_ahi_info, resolve_phi_info,
	resolve_rhi_info, select_ahi_builder, select_phi_builder, select_rhi_builder,
};
use mochi::project::ProjectConfig;
use mochi::rendering::AntiAliasingMode;
use mochi_nimbus::theme_settings::{Accent, ThemeMode, ThemeSettings};
use mochi_nimbus::{AssetKind, ColorValue, insert_color_picker};
use nimbus::core::{Anchor, ObjectID, TaskQueue, UiTree};
use nimbus::ext::inspector::{PageEntry, PageList};
use nimbus::math::Color;
use nimbus::theme::{DColor, MonetRole};
use nimbus::ui::{Button, ButtonVariant, ComboBox, Dialog, Edit, HBox, Spacer, SpinBox, Switch, Text, Toast, ToastKind, VBox};

use super::asset_browser::scan_project_assets;
use super::commands::refuse;
use super::console::push_console_log;
use super::inspector::fields::insert_label;
use super::sheet::{insert_page, open_sheet};
use super::state::EditorState;
use super::viewport::update_header_and_status;
use super::welcome::Recent;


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


/// The folder of the user's settings.
pub fn settings_dir() -> PathBuf {
	crate::projects::studio_dirs(&std::env::temp_dir().join("mochi")).config().to_path_buf()
}

pub fn apply_theme(state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue, app_tasks: &TaskQueue, settings: &ThemeSettings) {
	let theme = settings.theme();
	state.lock().unwrap().theme = theme;
	app_tasks.push_theme(move |shown| *shown = theme);
	let state = Arc::clone(state);
	tasks.push_tree(move |tree| super::code_tab::recolour(tree, &state));
}


#[derive(Clone, Copy, Debug, PartialEq)]
enum Page {
	General,
	Window,
	Rendering,
	Backends,
	Input,
	Audio,
	Theme,
	Start,
}

/// The pages: their group, title and what else a search finds them by.
const PAGES: [(Page, &str, &str, &str); 8] = [
	(Page::General, "Project", "General", "name version startup start scene"),
	(Page::Window, "Project", "Window", "title width height size resolution vsync vertical sync"),
	(Page::Rendering, "Project", "Rendering", "anti-aliasing antialiasing msaa fxaa smaa taa fsr surface shader pbr validation vulkan"),
	(Page::Backends, "Project", "Backends", "rhi phi ahi graphics physics audio vulkan directx baryon jolt physx cpal"),
	(Page::Input, "Project", "Input Actions", "keys bindings keyboard mouse gamepad buttons sticks"),
	(Page::Audio, "Project", "Audio Buses", "sound volume effects mixer reverb filter"),
	(Page::Theme, "Studio", "Theme", "dark light mode accent color corners rounded compact"),
	(Page::Start, "Studio", "Start", "open last scene welcome startup"),
];

/// The index with the pages that fit the search text.
fn index_entries(search: &str) -> Vec<PageEntry> {
	let search = search.to_lowercase();
	let mut entries = Vec::new();
	let mut group = "";
	for (i, (_, of, title, words)) in PAGES.iter().enumerate() {
		let all = format!("{of} {title} {words}").to_lowercase();
		if !search.split_whitespace().all(|word| all.contains(word)) {
			continue;
		}
		if *of != group {
			entries.push(PageEntry::Heading(of.to_string()));
			group = of;
		}
		entries.push(PageEntry::Page(i, title.to_string()));
	}
	entries
}

/// The dialog and what it changes.
struct Settings {
	state: Arc<Mutex<EditorState>>,
	tasks: TaskQueue,
	app_tasks: TaskQueue,
	project: PathBuf,
	draft: Arc<Mutex<ProjectConfig>>,
	theme_before: ThemeSettings,
	theme: Mutex<ThemeSettings>,
	open_last_scene: Mutex<bool>,
	/// The pages opened so far; the others are hidden, so what was typed stays.
	pages: Mutex<[Option<ObjectID>; PAGES.len()]>,
	parent: ObjectID,
}

pub fn open_project_settings(tree: &mut UiTree, state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue, app_tasks: &TaskQueue) {
	let (config, project) = {
		let guard = state.lock().unwrap();
		(guard.project_config.clone(), guard.entry.project_dir.clone())
	};
	let theme = ThemeSettings::load(&settings_dir());
	let undo_theme = {
		let (state, tasks, app_tasks) = (Arc::clone(state), tasks.clone(), app_tasks.clone());
		move || apply_theme(&state, &tasks, &app_tasks, &theme)
	};
	let Some(sheet) = open_sheet(tree, tasks, "Project Settings", undo_theme.clone()) else { return };
	let settings = Arc::new(Settings {
		state: Arc::clone(state),
		tasks: tasks.clone(),
		app_tasks: app_tasks.clone(),
		project,
		draft: Arc::new(Mutex::new(config)),
		theme_before: theme,
		theme: Mutex::new(theme),
		open_last_scene: Mutex::new(Recent::load().open_last_scene),
		pages: Mutex::default(),
		parent: sheet.page,
	});

	let show = {
		let (settings, tasks) = (Arc::clone(&settings), tasks.clone());
		move |page: usize| {
			let settings = Arc::clone(&settings);
			tasks.push_tree(move |tree| settings.show(tree, page));
		}
	};
	let index = tree.insert_child(sheet.side, PageList::new(index_entries(""), 0, show));
	tree.set_anchor(index, Some(Anchor::TopFill));
	settings.show(tree, 0);

	let search = {
		let (settings, tasks) = (Arc::clone(&settings), tasks.clone());
		Edit::builder().placeholder("Search settings...").on_changed(move |text: String| {
			let settings = Arc::clone(&settings);
			tasks.push_tree(move |tree| {
				let entries = index_entries(&text);
				let Some(index) = tree.get_widget_mut::<PageList>(index) else { return };
				let first = entries.iter().find_map(|e| if let PageEntry::Page(page, _) = e { Some(*page) } else { None });
				let is_listed = entries.iter().any(|e| matches!(e, PageEntry::Page(page, _) if *page == index.selected));
				index.set_entries(entries);
				if let Some(page) = first.filter(|_| !is_listed) {
					index.selected = page;
					settings.show(tree, page);
				}
				tree.needs_layout = true;
				tree.needs_redraw = true;
			});
		})
	};
	let search = tree.insert_child(sheet.top, search.build());
	tree.set_anchor(search, Some(Anchor::Fill));
	tree.set_focus(Some(search));

	insert_footer_note(tree, sheet.footer, &settings.project.join("mochi.ron").to_string_lossy().replace('\\', "/"));
	let close = Arc::clone(&sheet.close);
	let cancel = Button::builder().text("Cancel").variant(ButtonVariant::Outlined).on_click(move || {
		if close() {
			undo_theme();
		}
	});
	tree.insert_child(sheet.footer, cancel.build());
	let close = Arc::clone(&sheet.close);
	let save = Button::builder().text("Save").variant(ButtonVariant::Filled).on_click(move || match settings.save() {
		Ok(()) => {
			close();
		}
		Err(e) => refuse(&settings.state, &settings.tasks, e),
	});
	tree.insert_child(sheet.footer, save.build());
}

/// Text that fills the row, before its buttons.
pub fn insert_footer_note(tree: &mut UiTree, footer: ObjectID, text: &str) -> ObjectID {
	let note = Text::builder().text(text).font_size(11.5).color(DColor::from(MonetRole::OnSurfaceVariant)).build();
	let note = tree.insert_child(footer, note);
	tree.set_anchor(note, Some(Anchor::Fill));
	note
}

impl Settings {
	fn show(self: &Arc<Self>, tree: &mut UiTree, page: usize) {
		let mut pages = self.pages.lock().unwrap();
		for id in pages.iter().flatten() {
			tree.set_visible(*id, false);
		}
		let id = *pages[page].get_or_insert_with(|| {
			let body = insert_page(tree, self.parent);
			self.build(tree, body, PAGES[page].0);
			body
		});
		tree.set_visible(id, true);
		tree.needs_layout = true;
		tree.needs_redraw = true;
	}

	fn save(&self) -> Result<(), String> {
		let new = normalize_config(self.draft.lock().unwrap().clone());
		let old = normalize_config(self.state.lock().unwrap().project_config.clone());
		let written = |config: &ProjectConfig| ron::to_string(config).map_err(|e| e.to_string());
		if written(&new)? != written(&old)? {
			self.state.lock().unwrap().session.local_files()?;
			new.save_to_file(&self.project.join("mochi.ron").to_string_lossy())?;
			self.state.lock().unwrap().project_config = new;
		}
		let theme = *self.theme.lock().unwrap();
		if theme != self.theme_before {
			theme.save(&settings_dir())?;
		}
		let open_last_scene = *self.open_last_scene.lock().unwrap();
		if Recent::load().open_last_scene != open_last_scene {
			Recent::change(|recent| recent.open_last_scene = open_last_scene);
		}

		let summary = self.state.lock().unwrap().backend_summary();
		let (state, tasks) = (Arc::clone(&self.state), self.tasks.clone());
		self.tasks.push_tree(move |tree| {
			super::welcome::refresh(tree, &state, &tasks);
			update_header_and_status(tree, &state, Some(format!("Settings saved ({summary})")));
			push_console_log(tree, &state, "INFO", &format!("Settings saved • {summary}"));
			Toast::builder().title("Settings Saved").message(summary).kind(ToastKind::Success).show(tree);
		});
		Ok(())
	}

	/// Changes the theme and shows it at once; Cancel takes it back.
	fn set_theme(&self, change: impl FnOnce(&mut ThemeSettings)) {
		let mut theme = self.theme.lock().unwrap();
		change(&mut theme);
		apply_theme(&self.state, &self.tasks, &self.app_tasks, &theme);
	}

	fn text(&self, tree: &mut UiTree, body: ObjectID, title: &str, value: &str, set: impl Fn(&mut ProjectConfig, String) + Send + Sync + 'static) {
		let draft = Arc::clone(&self.draft);
		let edit = Edit::builder().title(title).text(value).on_changed(move |text: String| set(&mut draft.lock().unwrap(), text));
		insert_row(tree, body, edit.build());
	}

	fn switch(&self, tree: &mut UiTree, body: ObjectID, title: &str, on: bool, set: impl Fn(&mut ProjectConfig, bool) + Send + Sync + 'static) {
		let draft = Arc::clone(&self.draft);
		let switch = Switch::builder().text(title).checked(on).on_changed(move |on: bool| set(&mut draft.lock().unwrap(), on));
		insert_row(tree, body, switch.build());
	}

	fn choice<T: Clone + Send + Sync + 'static>(
		&self,
		tree: &mut UiTree,
		body: ObjectID,
		title: &str,
		(options, selected): (Vec<(String, T)>, usize),
		set: impl Fn(&mut ProjectConfig, T) + Send + Sync + 'static,
	) {
		let draft = Arc::clone(&self.draft);
		insert_choice(tree, body, title, options, selected, move |value| set(&mut draft.lock().unwrap(), value));
	}

	/// The files of a kind in the project, and the one that is set even if it does not exist.
	fn files(&self, kind: AssetKind, set: Option<&str>) -> (Vec<(String, String)>, usize) {
		let files = scan_project_assets(&self.project, Some(kind), "").into_iter();
		let mut files: Vec<_> = files.map(|file| file.vfs_uri.trim_start_matches("res://").to_string()).map(|path| (path.clone(), path)).collect();
		let Some(set) = set.map(|path| path.trim().trim_start_matches("./").trim_start_matches("res://")).filter(|path| !path.is_empty()) else {
			return (files, 0);
		};
		let place = files.iter().position(|(path, _)| path == set || path.strip_suffix(".ron") == Some(set));
		let place = place.unwrap_or_else(|| {
			files.push((format!("{set} (missing)"), set.to_string()));
			files.len() - 1
		});
		(files, place)
	}

	fn build(self: &Arc<Self>, tree: &mut UiTree, body: ObjectID, page: Page) {
		let config = self.draft.lock().unwrap().clone();
		match page {
			Page::General => {
				self.text(tree, body, "Project Name", &config.name, |c, text| c.name = text);
				self.text(tree, body, "Version", &config.version, |c, text| c.version = text);
				let scenes = self.files(AssetKind::Scene, Some(&config.scene.start_scene));
				self.choice(tree, body, "Start Scene", scenes, |c, path| c.scene.start_scene = path);
			}
			Page::Window => {
				self.text(tree, body, "Title", &config.window.title, |c, text| c.window.title = text);
				let row = tree.insert_child(body, HBox::builder().spacing(10.0).color(Color::TRANSPARENT).build());
				tree.set_anchor(row, Some(Anchor::TopFill));
				type Set = fn(&mut ProjectConfig, u32);
				let sizes: [(&str, u32, i64, Set); 2] = [
					("Width", config.window.width, 320, |c, v| c.window.width = v),
					("Height", config.window.height, 240, |c, v| c.window.height = v),
				];
				for (title, value, least, set) in sizes {
					let draft = Arc::clone(&self.draft);
					let spin = SpinBox::builder().title(title).value(i64::from(value)).range(least, 16384).step(10);
					let spin = tree.insert_child(row, spin.on_changed(move |v: i64| set(&mut draft.lock().unwrap(), v as u32)).build());
					tree.set_anchor(spin, Some(Anchor::Fill));
				}
				self.switch(tree, body, "VSync (Vertical Sync)", config.window.vsync, |c, on| c.window.vsync = on);
			}
			Page::Rendering => {
				let modes: Vec<_> = (0..=AntiAliasingMode::FsrUltraPerformance.to_i32()).map(AntiAliasingMode::from_i32).collect();
				let selected = modes.iter().position(|mode| *mode == config.rendering.anti_aliasing).unwrap_or(0);
				let modes = modes.into_iter().map(|mode| (anti_aliasing_name(mode).to_string(), mode)).collect();
				self.choice(tree, body, "Anti-Aliasing", (modes, selected), |c, mode| c.rendering.anti_aliasing = mode);
				insert_label(tree, body, "What a game starts with; scripts can change it.");

				let shader = config.rendering.default_surface_shader.as_deref();
				let (files, place) = self.files(AssetKind::Shader, shader);
				let mut shaders = vec![("Mochi's PBR shader".to_string(), None)];
				shaders.extend(files.into_iter().map(|(label, path)| (label, Some(path))));
				let selected = if shader.is_some_and(|s| !s.trim().is_empty()) { place + 1 } else { 0 };
				self.choice(tree, body, "Default Surface Shader", (shaders, selected), |c, path| c.rendering.default_surface_shader = path);
				insert_label(tree, body, "Draws every material without its own shader.");
				self.switch(tree, body, "Graphics API Validation (slow)", config.rendering.validation, |c, on| c.rendering.validation = on);
			}
			Page::Backends => {
				let rhi = backend_options(&available_rhi_backends(), config.rhi.as_deref());
				self.choice(tree, body, "Graphics (RHI)", rhi, |c, id| c.rhi = Some(id));
				let phi = backend_options(&available_phi_backends(), config.phi.as_deref());
				self.choice(tree, body, "Physics (PHI)", phi, |c, id| c.phi = Some(id));
				let ahi = backend_options(&available_ahi_backends(), config.ahi.as_deref());
				self.choice(tree, body, "Audio (AHI)", ahi, |c, id| c.ahi = Some(id));
			}
			Page::Input => super::input_actions::build_input_actions_section(tree, body, &self.draft, &self.tasks),
			Page::Audio => super::audio_buses::build_audio_bus_section(tree, body, &self.draft, &self.tasks),
			Page::Theme => self.build_theme(tree, body),
			Page::Start => {
				let this = Arc::clone(self);
				let on = *self.open_last_scene.lock().unwrap();
				let switch = Switch::builder().text("Open the last scene instead of the Welcome page").checked(on);
				insert_row(tree, body, switch.on_changed(move |on: bool| *this.open_last_scene.lock().unwrap() = on).build());
				insert_label(tree, body, "For all projects of this computer.");
			}
		}
	}

	fn build_theme(self: &Arc<Self>, tree: &mut UiTree, body: ObjectID) {
		let theme = *self.theme.lock().unwrap();
		let modes = [("Like the System", ThemeMode::System), ("Dark", ThemeMode::Dark), ("Light", ThemeMode::Light)];
		let selected = modes.iter().position(|(_, mode)| *mode == theme.mode).unwrap_or(0);
		let modes = modes.map(|(name, mode)| (name.to_string(), mode)).to_vec();
		let this = Arc::clone(self);
		insert_choice(tree, body, "Mode", modes, selected, move |mode| this.set_theme(|t| t.mode = mode));

		let color = Arc::new(Mutex::new(if let Accent::Color(color) = theme.accent { color } else { [0.24, 0.51, 0.96] }));
		let accents = ["Like the System", "Mochi", "Custom"].map(|name| (name.to_string(), name)).to_vec();
		let selected = match theme.accent {
			Accent::System => 0,
			Accent::Mochi => 1,
			Accent::Color(_) => 2,
		};
		let picker = Arc::new(Mutex::new(None));
		let (this, shown, custom) = (Arc::clone(self), Arc::clone(&picker), Arc::clone(&color));
		insert_choice(tree, body, "Accent Color", accents, selected, move |name| {
			let accent = match name {
				"Mochi" => Accent::Mochi,
				"Custom" => Accent::Color(*custom.lock().unwrap()),
				_ => Accent::System,
			};
			this.set_theme(|t| t.accent = accent);
			let id: Option<ObjectID> = *shown.lock().unwrap();
			if let Some(id) = id {
				this.tasks.push_tree(move |tree| {
					tree.set_visible(id, name == "Custom");
					tree.needs_layout = true;
				});
			}
		});
		let (this, start) = (Arc::clone(self), *color.lock().unwrap());
		let id = insert_color_picker(tree, body, "Custom Accent", ColorValue::from_rgb(start), false, false, move |c| {
			let new = [c.r, c.g, c.b];
			*color.lock().unwrap() = new;
			this.set_theme(|t| t.accent = Accent::Color(new));
		});
		tree.set_visible(id, selected == 2);
		*picker.lock().unwrap() = Some(id);

		let corners = vec![("Compact".to_string(), false), ("Rounded".to_string(), true)];
		let this = Arc::clone(self);
		insert_choice(tree, body, "Corners", corners, usize::from(theme.rounded), move |rounded| this.set_theme(|t| t.rounded = rounded));
		insert_label(tree, body, "For Studio on this computer, not for the project. The Hub uses it from its next start.");
	}
}

pub fn insert_row(tree: &mut UiTree, body: ObjectID, widget: impl nimbus::core::Widget) -> ObjectID {
	let id = tree.insert_child(body, widget);
	tree.set_anchor(id, Some(Anchor::TopFill));
	id
}

/// A list to choose one of `options` from.
pub fn insert_choice<T: Clone + Send + Sync + 'static>(
	tree: &mut UiTree,
	body: ObjectID,
	title: &str,
	options: Vec<(String, T)>,
	selected: usize,
	set: impl Fn(T) + Send + Sync + 'static,
) -> ObjectID {
	let (labels, values): (Vec<String>, Vec<T>) = options.into_iter().unzip();
	let combo = ComboBox::builder().title(title).items(labels).selected(selected).on_changed(move |i: usize, _label: String| {
		if let Some(value) = values.get(i) {
			set(value.clone());
		}
	});
	insert_row(tree, body, combo.build())
}

fn anti_aliasing_name(mode: AntiAliasingMode) -> &'static str {
	match mode {
		AntiAliasingMode::Off => "Off",
		AntiAliasingMode::Msaa2x => "MSAA 2x",
		AntiAliasingMode::Msaa4x => "MSAA 4x",
		AntiAliasingMode::Msaa8x => "MSAA 8x",
		AntiAliasingMode::Fxaa => "FXAA",
		AntiAliasingMode::Smaa1x => "SMAA 1x",
		AntiAliasingMode::SmaaT2x => "SMAA T2x",
		AntiAliasingMode::SmaaS2x => "SMAA S2x",
		AntiAliasingMode::Smaa4x => "SMAA 4x",
		AntiAliasingMode::Taa => "TAA",
		AntiAliasingMode::FsrNativeAa => "FSR, Native Resolution",
		AntiAliasingMode::FsrQuality => "FSR, Quality",
		AntiAliasingMode::FsrBalanced => "FSR, Balanced",
		AntiAliasingMode::FsrPerformance => "FSR, Performance",
		AntiAliasingMode::FsrUltraPerformance => "FSR, Ultra Performance",
	}
}

/// The backends of this build, and the one that is set even if it is not among them.
fn backend_options<T: ?Sized>(backends: &[BackendInfo<T>], set: Option<&str>) -> (Vec<(String, String)>, usize) {
	let mut options: Vec<_> = backends.iter().map(|b| (b.id.to_string(), b.id.to_string())).collect();
	let Some(set) = set.map(str::trim).filter(|s| !s.is_empty()) else { return (options, 0) };
	let place = options.iter().position(|(_, id)| id.eq_ignore_ascii_case(set)).unwrap_or_else(|| {
		options.push((format!("{set} (not in this build)"), set.to_string()));
		options.len() - 1
	});
	(options, place)
}

/// With the defaults that the pages show written out.
fn normalize_config(mut cfg: ProjectConfig) -> ProjectConfig {
	cfg.audio.buses = cfg.audio.resolve().buses;
	cfg.rhi.get_or_insert_with(|| select_rhi_builder(None).id.to_string());
	cfg.phi.get_or_insert_with(|| select_phi_builder(None).id.to_string());
	cfg.ahi.get_or_insert_with(|| select_ahi_builder(None).id.to_string());
	cfg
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


#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn a_search_finds_pages_by_what_is_on_them() {
		assert_eq!(index_entries("").len(), PAGES.len() + 2);
		assert_eq!(index_entries("vsync"), [PageEntry::Heading("Project".into()), PageEntry::Page(1, "Window".into())]);
		assert_eq!(index_entries("Accent"), [PageEntry::Heading("Studio".into()), PageEntry::Page(6, "Theme".into())]);
		assert!(index_entries("nothing").is_empty());
	}
}
