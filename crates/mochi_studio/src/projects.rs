// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::path::{Path, PathBuf};
use std::process::Command;

use mochi::except::{mochi_error, mochi_log};
use mochi::project::{UserDirs, sibling_binary};


pub const ENGINE_VERSION: &str = env!("CARGO_PKG_VERSION");


/// Studio's per-user folders; inside `fallback_dir` on platforms without a home folder (Android).
pub fn studio_dirs(fallback_dir: &Path) -> UserDirs {
	UserDirs::for_app("Mochi").unwrap_or_else(|| UserDirs::under(fallback_dir))
}


#[derive(Clone, Debug)]
pub struct LaunchOptions {
	pub vsync: bool,
	pub validation: bool,
	pub mute: bool,
	pub frame_gen: bool,
}

impl Default for LaunchOptions {
	fn default() -> Self {
		Self {
			vsync: true,
			validation: false,
			mute: false,
			frame_gen: false,
		}
	}
}

#[derive(Clone, Debug)]
pub struct SceneEntry {
	pub title: String,
	pub project_dir: PathBuf,
	pub scene_path: PathBuf,
	pub display_path: String,
}


pub fn launch_scene(entry: &SceneEntry, options: &LaunchOptions) {
	mochi_log!("Launching: {} ({})", entry.title, entry.display_path);

	let mut cmd = Command::new(sibling_binary("mochi"));
	cmd.arg("debug").arg(&entry.project_dir).arg("--scene").arg(&entry.scene_path);
	if options.validation {
		cmd.arg("--validation");
	}
	if let Err(e) = cmd.spawn() {
		mochi_error!("Failed to launch scene: {e}");
	}
}


#[cfg(not(target_os = "android"))]
pub fn export_android_apk(project_dir: &Path, project_name: &str) -> Result<PathBuf, String> {
	let cli_bin = sibling_binary("mochi");

	let slug: String = project_name
		.chars()
		.map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '_' })
		.collect();
	let slug = slug.trim_matches('_');
	let apk_name = if slug.is_empty() { "mochi_game" } else { slug };
	let out_apk = project_dir.join("target").join(format!("{apk_name}.apk"));

	let output = Command::new(&cli_bin)
		.arg("export")
		.arg(project_dir)
		.arg("--target")
		.arg("android")
		.arg("-o")
		.arg(&out_apk)
		.output()
		.map_err(|e| format!("Failed to run Mochi CLI ({}): {e}", cli_bin.display()))?;

	if output.status.success() {
		Ok(out_apk)
	} else {
		let stderr = String::from_utf8_lossy(&output.stderr);
		let stdout = String::from_utf8_lossy(&output.stdout);
		let detail = if !stderr.trim().is_empty() {
			stderr.trim().to_string()
		} else {
			stdout.trim().to_string()
		};
		Err(format!("Android APK export failed: {detail}"))
	}
}


/// Opens `scene_path` in another editor window (its own process).
pub fn launch_editor(scene_path: &Path) {
	let exe = match std::env::current_exe() {
		Ok(path) => path,
		Err(e) => {
			mochi_error!("Executable not found: {e}");
			return;
		}
	};

	let mut cmd = Command::new(exe);
	cmd.arg("--scene").arg(scene_path);
	crate::studio_options().append_cli_args(&mut cmd);

	if let Err(e) = cmd.spawn() {
		mochi_error!("Failed to launch editor window: {e}");
	}
}


/// Starts Mochi Hub (`mochi-hub`), which picks projects and servers.
#[cfg(not(target_os = "android"))]
pub fn launch_hub() {
	let hub = sibling_binary("mochi-hub");
	if let Err(e) = Command::new(&hub).spawn() {
		mochi_error!("Failed to start Mochi Hub ({}): {e}", hub.display());
	}
}
