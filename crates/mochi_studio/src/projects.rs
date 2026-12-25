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

impl SceneEntry {
	/// A project without an open scene: `scene_path` is its folder.
	pub fn project(project_dir: PathBuf) -> Self {
		let name = mochi::project::ProjectConfig::load(&project_dir).ok().map(|c| c.name).filter(|n| !n.is_empty());
		let folder = || project_dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
		Self { title: name.unwrap_or_else(folder), scene_path: project_dir.clone(), project_dir, display_path: String::new() }
	}
}


pub fn launch_scene(entry: &SceneEntry, options: &LaunchOptions) {
	mochi_log!("Launching: {} ({})", entry.title, entry.display_path);

	let mut cmd = Command::new(sibling_binary("mochi"));
	cmd.arg("debug").arg(&entry.project_dir);
	if entry.scene_path != entry.project_dir {
		cmd.arg("--scene").arg(&entry.scene_path);
	}
	if options.validation {
		cmd.arg("--validation");
	}
	if let Err(e) = cmd.spawn() {
		mochi_error!("Failed to launch scene: {e}");
	}
}


/// Runs the `mochi` tool. The error is what it wrote.
#[cfg(not(target_os = "android"))]
fn mochi(args: &[&std::ffi::OsStr]) -> Result<(), String> {
	let output = Command::new(sibling_binary("mochi")).args(args).env("NO_COLOR", "1").output();
	let output = output.map_err(|e| format!("Cannot run the `mochi` tool: {e}"))?;
	if output.status.success() {
		return Ok(());
	}
	Err(String::from_utf8_lossy(&output.stdout).into_owned() + &String::from_utf8_lossy(&output.stderr))
}

#[cfg(target_os = "android")]
fn mochi(_args: &[&std::ffi::OsStr]) -> Result<(), String> {
	Err("Not available on Android".into())
}

pub fn compile(project_dir: &Path) -> Result<(), String> {
	mochi(&["compile".as_ref(), project_dir.as_ref()])
}

pub fn export_command(project_dir: &Path, target: &str) -> Command {
	let mut command = Command::new(sibling_binary("mochi"));
	command.arg("export").arg(project_dir).args(["--target", target]).env("NO_COLOR", "1");
	command
}

/// The process gets a group of its own, which [`stop_group`] ends with all that it starts.
pub fn start_group(command: &mut Command) {
	#[cfg(unix)]
	std::os::unix::process::CommandExt::process_group(command, 0);
	#[cfg(not(unix))]
	let _ = command;
}

pub fn stop_group(pid: u32) {
	let result = if cfg!(windows) {
		Command::new("taskkill").args(["/T", "/F", "/PID", &pid.to_string()]).status()
	} else {
		Command::new("kill").args(["-TERM", "--", &format!("-{pid}")]).status()
	};
	if let Err(e) = result {
		mochi_error!("Failed to stop process {pid}: {e}");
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
