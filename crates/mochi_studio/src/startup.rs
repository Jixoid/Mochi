// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın



use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::Duration;

use mochi::except::{mochi_error, mochi_log, mochi_warn};
use mochi::rhi::ShaderFormat;
use mochi_plugin::PluginSystem;
use nimbus::core::{MethodTable, ObjectID, PropertyCtx, PropertyValue, TaskQueue, UiTree, Widget};
use nimbus::theme::Theme;
use nimbus::ui::{ProgressBar, Text};

use crate::projects::ENGINE_VERSION;


/// What the splash is doing, shown as its status line and progress bar.
pub(crate) enum Step {
	/// Connecting to a server and copying its project.
	Remote(String),
	Plugins,
	Shaders { done: usize, total: usize, current: String },
	Done,
}

/// The work done behind the splash before the Hub or the editor opens: plugins, then engine shaders.
pub(crate) fn run(project_dir: Option<&Path>, report: &(dyn Fn(Step) + Sync)) -> Result<(), String> {
	report(Step::Plugins);
	load_plugins(&plugin_dirs(project_dir));
	
	let formats = shader_formats();
	mochi::core::prepare_engine_shaders(&formats, &|p| {
		report(Step::Shaders { done: p.done, total: p.total, current: p.current.to_string() });
	})?;

	report(Step::Done);
	thread::sleep(Duration::from_millis(300));
	Ok(())
}

/// One format per RHI backend in this build, so any project's backend can start without another compile.
fn shader_formats() -> Vec<ShaderFormat> {
	let mut formats = Vec::new();
	for backend in mochi::core::available_rhi_backends() {
		let format = match backend.id {
			"directx" => ShaderFormat::Dxil,
			_ => ShaderFormat::Spirv,
		};
		if !formats.contains(&format) {
			formats.push(format);
		}
	}
	formats
}

/// Studio's `plugins/` next to the executable, the user's `<data>/plugins` and the project's `plugins/`.
pub(crate) fn plugin_dirs(project_dir: Option<&Path>) -> Vec<PathBuf> {
	let mut dirs = Vec::new();
	if let Some(exe_dir) = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)) {
		dirs.push(exe_dir.join("plugins"));
	}
	if let Some(user) = mochi::project::UserDirs::for_app("Mochi") {
		dirs.push(user.data().join("plugins"));
	}
	if let Some(project) = project_dir {
		dirs.push(project.join("plugins"));
	}
	dirs
}

fn plugins() -> &'static Mutex<PluginSystem> {
	static PLUGINS: OnceLock<Mutex<PluginSystem>> = OnceLock::new();
	PLUGINS.get_or_init(|| Mutex::new(PluginSystem::new()))
}

fn load_plugins(dirs: &[PathBuf]) {
	let mut system = plugins().lock().unwrap_or_else(|e| e.into_inner());
	for dir in dirs {
		let Ok(entries) = std::fs::read_dir(dir) else { continue };
		let mut files: Vec<PathBuf> = entries
			.flatten()
			.map(|e| e.path())
			.filter(|p| p.extension().is_some_and(|e| e == std::env::consts::DLL_EXTENSION))
			.collect();
		files.sort();
		for file in files {
			match system.load_plugin(&file) {
				Ok(_) => mochi_log!("Loaded plugin '{}'", file.display()),
				Err(e) => mochi_warn!("Could not load plugin '{}': {e:?}", file.display()),
			}
		}
	}
}


/// The splash window's widgets.
#[derive(Copy, Clone)]
pub(crate) struct SplashIds {
	status: ObjectID,
	progress: ObjectID,
	details: ObjectID,
	close: ObjectID,
}

pub(crate) fn mount_splash(tree: &mut UiTree, theme: &Theme, tasks: &TaskQueue) -> Result<SplashIds, String> {
	let mut methods = MethodTable::new();
	let close_tasks = tasks.clone();
	methods.register("Close", move || close_tasks.push_window(|win| win.close()));
	let scene = nimbus::qdl::load_into_tree(include_str!("../design/splash.qdl"), tree, theme, &methods)
		.map_err(|e| format!("Failed to parse splash.qdl: {e}"))?;
	let get = |name: &str| scene.find(name).ok_or_else(|| format!("Node '{name}' not found in splash.qdl"));
	let ids = SplashIds { status: get("status")?, progress: get("progress")?, details: get("details")?, close: get("close")? };
	if let Some(version) = tree.get_widget_mut::<Text>(get("version")?) {
		version.text = format!("Version {ENGINE_VERSION}");
	}
	Ok(ids)
}

pub(crate) fn show_step(tree: &mut UiTree, ids: SplashIds, theme: &Theme, step: &Step) {
	let (status, ratio) = match step {
		Step::Remote(text) => (format!("{text}..."), 0.0),
		Step::Plugins => ("Loading plugins...".to_string(), 0.0),
		Step::Shaders { done, total, current } if current.is_empty() => {
			(format!("Checking engine shaders ({done}/{total})..."), *done as f32 / (*total).max(1) as f32)
		}
		Step::Shaders { done, total, current } => {
			(format!("Compiling engine shaders ({done}/{total}): {current}"), *done as f32 / (*total).max(1) as f32)
		}
		Step::Done => ("Opening...".to_string(), 1.0),
	};
	set_text(tree, ids.status, status);
	if let Some(bar) = tree.get_widget_mut::<ProgressBar>(ids.progress) {
		let _ = bar.set_property("value", &PropertyValue::Number(f64::from(ratio)), &PropertyCtx { theme });
	}
	tree.needs_layout = true;
	tree.needs_redraw = true;
}

/// Keeps the splash open with the error; the full text also goes to the log.
pub(crate) fn show_error(tree: &mut UiTree, ids: SplashIds, error: &str) {
	mochi_error!("Mochi Studio could not start: {error}");
	set_text(tree, ids.status, "Mochi Studio could not start".to_string());
	const MAX_LINES: usize = 12;
	let mut lines: Vec<String> = error.lines().take(MAX_LINES).map(|l| l.chars().take(110).collect()).collect();
	if error.lines().count() > MAX_LINES {
		lines.push("... (see the log for the rest)".to_string());
	}
	set_text(tree, ids.details, lines.join("\n"));
	tree.set_visible(ids.close, true);
	tree.needs_layout = true;
	tree.needs_redraw = true;
}

fn set_text(tree: &mut UiTree, id: ObjectID, text: String) {
	if let Some(widget) = tree.get_widget_mut::<Text>(id) {
		widget.text = text;
	}
}
