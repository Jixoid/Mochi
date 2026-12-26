// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


pub use mochi_nimbus as ui_kit;

#[cfg(feature = "dev_hooks")]
mod drive;
pub mod editor;
pub mod projects;
pub mod preview;
mod scene_overlays;
mod startup;
pub mod storage;
pub mod viewport_renderer;

use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

use nimbus::core::{AppContext, Application, WindowBuilder, WindowHandle};
use nimbus::theme::Theme;

use crate::projects::{LaunchOptions, SceneEntry};
use crate::viewport_renderer::StudioViewportBridge;


pub const STUDIO_APP_ID: &str = "org.qaos.mochi.studio";

pub fn studio_window_builder(title: impl Into<String>, width: u32, height: u32) -> WindowBuilder {
	ui_kit::app::window_builder(STUDIO_APP_ID, title, width, height)
}


#[derive(Clone, Debug, Default)]
pub struct StudioOptions {
	pub initial_scene: Option<PathBuf>,
	pub validation: bool,
	pub backend_rhi: Option<String>,
	pub backend_phi: Option<String>,
	pub backend_ahi: Option<String>,
	/// Accept MCP clients (through `mochi mcp`) on a localhost port.
	pub mcp: bool,
	/// Edit a project on a `mochi-server` at `host:port` instead of a local one.
	pub server: Option<String>,
	/// The server's project to open, when it has several.
	pub project: Option<String>,
}

impl StudioOptions {
	pub fn append_cli_args(&self, cmd: &mut std::process::Command) {
		if self.validation {
			cmd.arg("--validation");
		}
		if let Some(rhi) = &self.backend_rhi {
			cmd.arg("--backend-rhi").arg(rhi);
		}
		if let Some(phi) = &self.backend_phi {
			cmd.arg("--backend-phi").arg(phi);
		}
		if let Some(ahi) = &self.backend_ahi {
			cmd.arg("--backend-ahi").arg(ahi);
		}
		if self.mcp {
			cmd.arg("--mcp");
		}
	}
}

static ACTIVE_OPTIONS: OnceLock<StudioOptions> = OnceLock::new();

pub fn studio_options() -> StudioOptions {
	ACTIVE_OPTIONS.get().cloned().unwrap_or_default()
}


/// Opens the editor on `options.initial_scene` or `options.server`; with neither, starts Mochi Hub instead.
pub fn run(options: StudioOptions) -> Result<(), Box<dyn std::error::Error>> {
	#[cfg(not(target_os = "android"))]
	if options.initial_scene.is_none() && options.server.is_none() {
		projects::launch_hub();
		return Ok(());
	}
	let app = start(options)?;
	app.run().map_err(|e| format!("Application error: {e}"))?;
	Ok(())
}


/// The splash (plugins, engine shaders, the server login in remote mode), then the editor window.
fn start(options: StudioOptions) -> Result<Application, Box<dyn std::error::Error>> {
	let _ = ACTIVE_OPTIONS.set(options.clone());
	nimbus::except::start();
	ui_kit::app::register_widgets();

	let mut app = Application::new(ui_kit::theme_settings::ThemeSettings::load(&editor::settings_dir()).theme());
	let theme = app.theme;
	let app_tasks = app.task_queue();

	let splash = app.create_window(studio_window_builder("Mochi Studio", 540, 310).resizable(false).frameless().build());
	let splash_window = app.window_mut(splash).ok_or("Failed to get splash window")?;
	let splash_tasks = splash_window.task_queue();
	let ids = startup::mount_splash(splash_window.tree_mut(), &theme, &splash_tasks)?;

	let viewport: ViewportSlot = Arc::new(Mutex::new(None));
	{
		let viewport = Arc::clone(&viewport);
		let mut images = preview::Images::default();
		app.set_on_pre_render_with_resources(move |device, allocator, cmd_manager, uploader, window| {
			if let Some((handle, bridge, previews)) = viewport.lock().unwrap().as_mut()
				&& window.handle() == *handle
			{
				bridge.poll(device, cmd_manager, window);
				images.poll(previews, device, allocator, uploader, window);
			}
		});
	}

	let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
	let local_entry = options.initial_scene.map(|scene| scene_entry_from_path(scene, &cwd));
	let remote = options.server.clone().map(|addr| (addr, options.project.clone()));
	std::thread::Builder::new().name("mochi-studio-startup".to_string()).spawn(move || {
		let progress_tasks = splash_tasks.clone();
		let report = move |step: startup::Step| progress_tasks.push_tree(move |tree| startup::show_step(tree, ids, &theme, &step));
		let entry = match remote {
			Some((addr, project)) => connect_remote(&addr, project.as_deref(), &splash_tasks, ids, theme),
			None => local_entry.ok_or_else(|| "No scene to open; open a project from Mochi Hub.".to_string()),
		};
		let entry = match entry.and_then(|entry| startup::run(Some(&entry.project_dir), &report).map(|()| entry)) {
			Ok(entry) => entry,
			Err(e) => {
				splash_tasks.push_tree(move |tree| startup::show_error(tree, ids, &e));
				return;
			}
		};
		app_tasks.push_app(move |ctx| match open_editor_window(ctx, entry, theme, &viewport) {
			Ok(()) => ctx.close_window(splash),
			Err(e) => splash_tasks.push_tree(move |tree| startup::show_error(tree, ids, &e)),
		});
	})?;

	Ok(app)
}


type ViewportSlot = Arc<Mutex<Option<(WindowHandle, StudioViewportBridge, preview::Previews)>>>;


/// Logs in to a server and copies its project.
fn connect_remote(addr: &str, project: Option<&str>, splash: &nimbus::core::TaskQueue, ids: startup::SplashIds, theme: Theme) -> Result<SceneEntry, String> {
	let progress = |text: &str| {
		let step = startup::Step::Remote(text.to_string());
		splash.push_tree(move |tree| startup::show_step(tree, ids, &theme, &step));
	};
	let session = editor::session::HostSession::remote(addr, project, &progress)?;
	let project_dir = session.project_dir().to_path_buf();
	editor::session::set_remote(session);
	let mut entry = SceneEntry::project(project_dir);
	entry.title = format!("{} @ {addr}", entry.title);
	Ok(entry)
}


/// The scene to open, or its project alone for a folder.
fn scene_entry_from_path(scene_path: PathBuf, fallback_root: &std::path::Path) -> SceneEntry {
	let scene_path = std::path::absolute(&scene_path).unwrap_or(scene_path);
	let project_dir = mochi::project::ProjectConfig::find_project_root(&scene_path).unwrap_or_else(|| fallback_root.to_path_buf());

	if scene_path.is_dir() || scene_path.file_name().is_some_and(|n| n == "mochi.ron") {
		return SceneEntry::project(project_dir);
	}
	let title = scene_path.file_name().and_then(|s| s.to_str()).unwrap_or("Scene").to_string();

	let display_path = scene_path.strip_prefix(&project_dir).unwrap_or(&scene_path).to_string_lossy().replace('\\', "/");
	SceneEntry {
		title,
		project_dir,
		scene_path,
		display_path,
	}
}


/// The editor activity: the Hub starts it with a `scene`, or a `server` (and `project`), intent extra.
#[cfg(target_os = "android")]
pub fn run_android(android_app: winit::platform::android::activity::AndroidApp) -> Result<(), Box<dyn std::error::Error>> {
	use ui_kit::android::intent_extra;
	use winit::platform::android::activity::WindowManagerFlags;

	ui_kit::android::init(android_app.vm_as_ptr(), android_app.activity_as_ptr())?;
	android_app.set_window_flags(
		WindowManagerFlags::FULLSCREEN | WindowManagerFlags::LAYOUT_IN_SCREEN,
		WindowManagerFlags::empty(),
	);
	let options = StudioOptions {
		initial_scene: intent_extra("scene").map(PathBuf::from),
		server: intent_extra("server"),
		project: intent_extra("project"),
		..StudioOptions::default()
	};
	let mut app = start(options)?;
	// The viewport shows images of the engine's device, which only the same driver can read.
	if let Some(driver) = mochi::core::bundled_driver() {
		app.set_vulkan(driver);
	}
	app.run_android(android_app).map_err(|e| format!("Android application error: {e}"))?;
	Ok(())
}


/// Back to Hub: the Hub is its own program (desktop) or the activity below this one (Android).
fn back_to_hub() {
	#[cfg(not(target_os = "android"))]
	projects::launch_hub();
	#[cfg(target_os = "android")]
	ui_kit::android::finish_activity();
}


fn open_editor_window(ctx: &mut AppContext<'_>, entry: SceneEntry, theme: Theme, viewport: &ViewportSlot) -> Result<(), String> {
	let window_title = format!("Mochi Studio — {}", entry.title);
	let app_tasks = ctx.task_queue();
	let handle = ctx.create_window(studio_window_builder(window_title, 1600, 900).frameless().maximized(true).build());
	let window = ctx.window_mut(handle).ok_or("Failed to get the editor window")?;

	let tasks = window.task_queue();
	#[cfg(feature = "dev_hooks")]
	drive::start(&tasks);
	let (bridge, vp_ctrl) = StudioViewportBridge::spawn(tasks.clone());
	let previews = preview::Previews::new(tasks.clone());
	let launch_options = Arc::new(Mutex::new(LaunchOptions::default()));

	editor::open_editor(
		window.tree_mut(),
		entry,
		launch_options,
		vp_ctrl,
		previews.clone(),
		theme,
		tasks,
		app_tasks,
		Arc::new(back_to_hub),
	);
	*viewport.lock().unwrap() = Some((handle, bridge, previews));
	Ok(())
}


#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub fn android_main(app: winit::platform::android::activity::AndroidApp) {
	if let Err(err) = run_android(app) {
		eprintln!("[Mochi Studio Android] Fatal error: {err}");
	}
	// A finished activity may be started again in this process, but winit cannot create a second event loop.
	std::process::exit(0);
}
