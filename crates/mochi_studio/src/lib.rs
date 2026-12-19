// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


pub use mochi_nimbus as ui_kit;

pub mod editor;
pub mod hub;
pub mod projects;
pub mod scene_overlays;
mod startup;
pub mod storage;
pub mod viewport_renderer;

use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

use nimbus::core::{AppContext, Application, WidgetRegistry, Window, WindowBuilder, WindowHandle, WindowIcon};
use nimbus::math::Color;
use nimbus::theme::{ElevationTokens, Monet, RadiusTokens, StrokeTokens, Theme};

use crate::projects::{LaunchOptions, SceneEntry};
use crate::viewport_renderer::StudioViewportBridge;


pub const STUDIO_APP_ID: &str = "org.qaos.mochi.studio";

const STUDIO_ICON_PNG: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/mochi_icon_256.png"));

pub fn studio_window_icon() -> Option<WindowIcon> {
	static ICON: OnceLock<Option<WindowIcon>> = OnceLock::new();
	ICON
		.get_or_init(|| {
			let img = image::load_from_memory_with_format(STUDIO_ICON_PNG, image::ImageFormat::Png).ok()?;
			let rgba = img.to_rgba8();
			let (w, h) = rgba.dimensions();
			WindowIcon::from_rgba(rgba.into_raw(), w, h).ok()
		})
		.clone()
}

pub fn studio_window_builder(title: impl Into<String>, width: u32, height: u32) -> WindowBuilder {
	let mut builder = Window::builder(title, width, height).app_id(STUDIO_APP_ID);
	if let Some(icon) = studio_window_icon() {
		builder = builder.icon(icon);
	}
	builder
}


fn register_studio_widgets() {
	let mut reg = WidgetRegistry::global().write().unwrap();
	nimbus::ui::register_widgets(&mut reg);
	nimbus::ext::dock::register_widgets(&mut reg);
	nimbus::ext::gizmo::register_widgets(&mut reg);
	nimbus::ext::inspector::register_widgets(&mut reg);
}


fn default_studio_theme() -> Theme {
	let monet = Monet::from_system().unwrap_or_else(|| {
		Monet::new(
			Color::from_oklch(0.675, 0.138, 65.0),
			Color::from_oklch(0.563, 0.038, 65.0),
			Color::from_oklch(0.517, 0.052, 300.0),
			true,
		)
	});

	Theme {
		elevation: ElevationTokens::default(),
		radius: RadiusTokens {
			none: 0.0,
			xsmall: 2.0,
			small: 4.0,
			medium: 6.0,
			large: 8.0,
			xlarge: 12.0,
			full: f32::MAX,
		},
		stroke: StrokeTokens::default(),
		monet,
	}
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


pub fn run(options: StudioOptions) -> Result<(), Box<dyn std::error::Error>> {
	let _ = ACTIVE_OPTIONS.set(options.clone());
	nimbus::except::start();
	register_studio_widgets();

	let mut app = Application::new(default_studio_theme());
	let theme = app.theme;
	let app_tasks = app.task_queue();

	let splash = app.create_window(studio_window_builder("Mochi Studio", 540, 310).resizable(false).frameless().build());
	let splash_window = app.window_mut(splash).ok_or("Failed to get splash window")?;
	let splash_tasks = splash_window.task_queue();
	let ids = startup::mount_splash(splash_window.tree_mut(), &theme, &splash_tasks)?;

	let viewport: ViewportSlot = Arc::new(Mutex::new(None));
	{
		let viewport = Arc::clone(&viewport);
		app.set_on_pre_render(move |device, cmd_manager, window| {
			if let Some((handle, bridge)) = viewport.lock().unwrap().as_mut()
				&& window.handle() == *handle
			{
				bridge.poll(device, cmd_manager, window);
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
			Some((addr, project)) => match connect_remote(&addr, project.as_deref(), &splash_tasks, ids, theme) {
				Ok(entry) => Some(entry),
				Err(e) => {
					splash_tasks.push_tree(move |tree| startup::show_error(tree, ids, &e));
					return;
				}
			},
			None => local_entry,
		};
		if let Err(e) = startup::run(entry.as_ref().map(|e| e.project_dir.as_path()), &report) {
			splash_tasks.push_tree(move |tree| startup::show_error(tree, ids, &e));
			return;
		}
		app_tasks.push_app(move |ctx| {
			let opened = match entry {
				Some(entry) => open_editor_window(ctx, entry, theme, &viewport),
				None => open_hub_window(ctx, theme, cwd),
			};
			match opened {
				Ok(()) => ctx.close_window(splash),
				Err(e) => splash_tasks.push_tree(move |tree| startup::show_error(tree, ids, &e)),
			}
		});
	})?;

	app.run().map_err(|e| format!("Application error: {e}"))?;
	Ok(())
}

type ViewportSlot = Arc<Mutex<Option<(WindowHandle, StudioViewportBridge)>>>;


/// Logs in to a server and copies its project; the editor then opens the project's start scene.
fn connect_remote(addr: &str, project: Option<&str>, splash: &nimbus::core::TaskQueue, ids: startup::SplashIds, theme: Theme) -> Result<SceneEntry, String> {
	let progress = |text: &str| {
		let step = startup::Step::Remote(text.to_string());
		splash.push_tree(move |tree| startup::show_step(tree, ids, &theme, &step));
	};
	let session = editor::session::HostSession::remote(addr, project, &progress)?;
	let project_dir = session.project_dir().to_path_buf();
	let config = mochi::project::ProjectConfig::load(project_dir.join("mochi.ron"))?;
	let scene_path = project_dir.join(config.scene.start_scene.trim_start_matches("./"));
	editor::session::set_remote(session);
	let mut entry = scene_entry_from_path(scene_path, &project_dir);
	entry.project_dir = project_dir;
	entry.title = format!("{} @ {addr}", entry.title);
	Ok(entry)
}


fn scene_entry_from_path(scene_path: PathBuf, fallback_root: &std::path::Path) -> SceneEntry {
	let project_dir = scene_path
		.parent()
		.and_then(|p| {
			if p.file_name().and_then(|n| n.to_str()) == Some("scenes") {
				p.parent()
			} else {
				Some(p)
			}
		})
		.unwrap_or(fallback_root)
		.to_path_buf();

	let title = scene_path.file_name().and_then(|s| s.to_str()).unwrap_or("Scene").to_string();

	let display_path = scene_path.to_string_lossy().replace('\\', "/");
	SceneEntry {
		title,
		project_dir,
		scene_path,
		display_path,
	}
}


#[cfg(target_os = "android")]
pub fn run_android(android_app: winit::platform::android::activity::AndroidApp) -> Result<(), Box<dyn std::error::Error>> {
	nimbus::except::start();
	{
		use winit::platform::android::activity::WindowManagerFlags;
		android_app.set_window_flags(
			WindowManagerFlags::FULLSCREEN | WindowManagerFlags::LAYOUT_IN_SCREEN,
			WindowManagerFlags::empty(),
		);
	}
	register_studio_widgets();
	let theme = default_studio_theme();

	let data_dir = android_app
		.internal_data_path()
		.unwrap_or_else(|| PathBuf::from("/data/local/tmp/mochi_studio"));
	let _ = std::fs::create_dir_all(&data_dir);

	let mut app = Application::new(theme);
	let theme = app.theme;
	let app_tasks = app.task_queue();

	let window_handle = app.create_window(studio_window_builder("Mochi Studio", 960, 620).build());
	let main_window = app.window_mut(window_handle).ok_or("Failed to get Android Studio window")?;

	let tasks = main_window.task_queue();
	let (mut vp_bridge, vp_ctrl) = StudioViewportBridge::spawn(tasks.clone());
	let launch_options = Arc::new(Mutex::new(LaunchOptions::default()));

	mount_android_hub(main_window.tree_mut(), data_dir, theme, tasks, app_tasks, vp_ctrl, launch_options)?;

	app.set_on_pre_render(move |device, cmd_manager, window| {
		vp_bridge.poll(device, cmd_manager, window);
	});

	app
		.run_android(android_app)
		.map_err(|e| format!("Android application error: {e}"))?;
	Ok(())
}


#[cfg(target_os = "android")]
fn mount_android_hub(
	tree: &mut nimbus::core::UiTree,
	data_dir: PathBuf,
	theme: Theme,
	tasks: nimbus::core::TaskQueue,
	app_tasks: nimbus::core::TaskQueue,
	vp_ctrl: crate::viewport_renderer::ViewportController,
	launch_options: Arc<Mutex<LaunchOptions>>,
) -> Result<(), String> {
	let data_dir_open = data_dir.clone();
	let tasks_open = tasks.clone();
	let app_tasks_open = app_tasks.clone();
	let vp_ctrl_open = vp_ctrl.clone();
	let opts_open = Arc::clone(&launch_options);

	let on_open_scene: Arc<dyn Fn(PathBuf) + Send + Sync> = Arc::new(move |scene_path| {
		let entry = scene_entry_from_path(scene_path, &data_dir_open);
		let tasks_ed = tasks_open.clone();
		let app_tasks_ed = app_tasks_open.clone();
		let vp_ed = vp_ctrl_open.clone();
		let opts_ed = Arc::clone(&opts_open);
		let data_back = data_dir_open.clone();
		let tasks_back = tasks_open.clone();
		let app_tasks_back = app_tasks_open.clone();
		let vp_back = vp_ctrl_open.clone();
		let opts_back = Arc::clone(&opts_open);

		tasks_open.push_tree(move |tree| {
			let on_back: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
				let data_b = data_back.clone();
				let tasks_b = tasks_back.clone();
				let app_b = app_tasks_back.clone();
				let vp_b = vp_back.clone();
				let opts_b = Arc::clone(&opts_back);
				tasks_back.push_tree(move |tree| {
					let _ = mount_android_hub(tree, data_b, theme, tasks_b, app_b, vp_b, opts_b);
				});
			});

			editor::open_editor(tree, entry, opts_ed, vp_ed, theme, tasks_ed, app_tasks_ed, on_back);
		});
	});

	hub::mount_welcome(tree, data_dir, theme, &tasks, on_open_scene)
}


fn open_hub_window(ctx: &mut AppContext<'_>, theme: Theme, cwd: PathBuf) -> Result<(), String> {
	let handle = ctx.create_window(studio_window_builder("Mochi Studio — Hub", 960, 620).build());
	let window = ctx.window_mut(handle).ok_or("Failed to get the Hub window")?;
	let tasks = window.task_queue();
	let open_tasks = tasks.clone();
	let on_open_scene: Arc<dyn Fn(PathBuf) + Send + Sync> = Arc::new(move |scene_path| {
		projects::launch_editor(&scene_path);
		open_tasks.push_window(|win| {
			win.close();
		});
	});
	hub::mount_welcome(window.tree_mut(), cwd, theme, &tasks, on_open_scene)
}


fn open_editor_window(ctx: &mut AppContext<'_>, entry: SceneEntry, theme: Theme, viewport: &ViewportSlot) -> Result<(), String> {
	let window_title = format!("Mochi Studio — {}", entry.title);
	let app_tasks = ctx.task_queue();
	let handle = ctx.create_window(studio_window_builder(window_title, 1360, 820).frameless().build());
	let window = ctx.window_mut(handle).ok_or("Failed to get the editor window")?;

	let tasks = window.task_queue();
	let (bridge, vp_ctrl) = StudioViewportBridge::spawn(tasks.clone());
	let launch_options = Arc::new(Mutex::new(LaunchOptions::default()));

	editor::open_editor(
		window.tree_mut(),
		entry,
		launch_options,
		vp_ctrl,
		theme,
		tasks,
		app_tasks,
		Arc::new(projects::launch_hub),
	);
	*viewport.lock().unwrap() = Some((handle, bridge));
	Ok(())
}


#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub fn android_main(app: winit::platform::android::activity::AndroidApp) {
	if let Err(err) = run_android(app) {
		eprintln!("[Mochi Studio Android] Fatal error: {err}");
	}
}
