// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın

//! Mochi Hub: recent projects, new projects and saved servers. It starts the editor (`mochi-studio`, or the
//! editor activity on Android) and knows nothing else about it.


mod hub;
pub mod projects;

use std::path::PathBuf;
use std::sync::Arc;

use mochi_nimbus::app::{register_widgets, window_builder};
use mochi_nimbus::theme_settings::ThemeSettings;
use nimbus::core::Application;

pub use hub::mount_welcome;


pub const HUB_APP_ID: &str = "org.qaos.mochi.hub";


/// Opens the Hub window; `cwd` is where new projects go and scenes are discovered.
pub fn run(cwd: PathBuf) -> Result<(), String> {
	nimbus::except::start();
	register_widgets();

	let mut app = Application::new(ThemeSettings::load(projects::user_dirs(&cwd).config()).theme());
	let theme = app.theme;
	let handle = app.create_window(window_builder(HUB_APP_ID, "Mochi Hub", 960, 620).build());
	let window = app.window_mut(handle).ok_or("Failed to get the Hub window")?;
	let tasks = window.task_queue();
	let close = tasks.clone();
	let on_opened: Arc<dyn Fn() + Send + Sync> = Arc::new(move || close.push_window(|win| win.close()));
	mount_welcome(window.tree_mut(), cwd, theme, &tasks, on_opened)?;

	app.run().map_err(|e| format!("Application error: {e}"))
}


#[cfg(target_os = "android")]
fn run_android(android_app: winit::platform::android::activity::AndroidApp) -> Result<(), String> {
	use winit::platform::android::activity::WindowManagerFlags;

	nimbus::except::start();
	mochi_nimbus::android::init(android_app.vm_as_ptr(), android_app.activity_as_ptr())?;
	android_app.set_window_flags(
		WindowManagerFlags::FULLSCREEN | WindowManagerFlags::LAYOUT_IN_SCREEN,
		WindowManagerFlags::empty(),
	);
	register_widgets();

	let data_dir = android_app
		.internal_data_path()
		.unwrap_or_else(|| PathBuf::from("/data/local/tmp/mochi_studio"));
	let _ = std::fs::create_dir_all(&data_dir);

	let mut app = Application::new(ThemeSettings::load(projects::user_dirs(&data_dir).config()).theme());
	let theme = app.theme;
	let handle = app.create_window(window_builder(HUB_APP_ID, "Mochi Hub", 960, 620).build());
	let window = app.window_mut(handle).ok_or("Failed to get the Hub window")?;
	let tasks = window.task_queue();
	// The Hub stays below the editor activity, so Back returns to it.
	mount_welcome(window.tree_mut(), data_dir, theme, &tasks, Arc::new(|| {}))?;

	app.run_android(android_app).map_err(|e| format!("Android application error: {e}"))
}


#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub fn android_main(app: winit::platform::android::activity::AndroidApp) {
	if let Err(err) = run_android(app) {
		eprintln!("[Mochi Hub Android] Fatal error: {err}");
	}
	// A finished activity may be started again in this process, but winit cannot create a second event loop.
	std::process::exit(0);
}
