// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın
//! Exporting the game with the `mochi` tool, in the background.


use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use mochi::project::ProjectConfig;
use nimbus::core::TaskQueue;
use nimbus::ui::{Toast, ToastKind};

use super::commands::refuse;
use super::console::push_console_log;
use super::prompt::{Prompt, open_prompt};
use super::state::EditorState;
use super::viewport::update_header_and_status;


#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
	Desktop,
	Android,
}

/// What stops the project from being exported.
fn check(project_dir: &Path) -> Result<(), String> {
	let config = ProjectConfig::load(project_dir).map_err(|e| format!("mochi.ron: {e}"))?;
	let start = config.scene.start_scene.trim();
	if start.is_empty() {
		return Err("The project has no start scene; set one in Project Settings".into());
	}
	if ![start.to_string(), format!("{start}.ron")].iter().any(|s| project_dir.join(s).is_file()) {
		return Err(format!("The start scene {start} does not exist"));
	}
	Ok(())
}

fn default_output(name: &str, target: Target) -> String {
	let slug: String = name.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '_' }).collect();
	let slug = if slug.trim_matches('_').is_empty() { "game" } else { slug.trim_matches('_') };
	match target {
		Target::Desktop => format!("dist/{slug}-{}", std::env::consts::OS),
		Target::Android => format!("dist/{slug}.apk"),
	}
}

/// Asks where to, then exports what is saved.
pub fn open_export(state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue, target: Target) {
	if cfg!(target_os = "android") {
		return refuse(state, tasks, "Games are exported from Studio on a desktop".to_string());
	}
	let (project, name) = {
		let guard = state.lock().unwrap();
		(guard.entry.project_dir.clone(), guard.project_config.name.clone())
	};
	if let Err(e) = check(&project) {
		return refuse(state, tasks, e);
	}
	let (state, tasks_run) = (Arc::clone(state), tasks.clone());
	let tasks_prompt = tasks.clone();
	tasks.push_tree(move |tree| {
		let prompt = Prompt {
			title: match target {
				Target::Desktop => "Export for This Computer",
				Target::Android => "Export an Android APK",
			}
			.to_string(),
			message: match target {
				Target::Desktop => "A folder with the game and all it needs. Only saved files are exported.",
				Target::Android => "Needs the Android SDK and NDK. Only saved files are exported.",
			}
			.to_string(),
			input: Some(default_output(&name, target)),
			ok: "Export",
		};
		open_prompt(tree, &tasks_prompt, prompt, move |output| {
			let output = project.join(output.trim());
			start(&state, &tasks_run, target, project.clone(), output);
		});
	});
}

fn start(state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue, target: Target, project: PathBuf, output: PathBuf) {
	let started = Arc::clone(state);
	tasks.push_tree(move |tree| {
		push_console_log(tree, &started, "EXPORT", "Exporting...");
		update_header_and_status(tree, &started, Some("Exporting...".to_string()));
	});
	let (state, tasks) = (Arc::clone(state), tasks.clone());
	std::thread::spawn(move || {
		let target = if target == Target::Desktop { "desktop" } else { "android" };
		let result = crate::projects::export(&project, target, &output);
		tasks.push_tree(move |tree| {
			let (kind, title, message) = match &result {
				Ok(()) => (ToastKind::Success, "Exported", output.display().to_string()),
				Err(e) => {
					for line in e.lines().filter(|l| !l.trim().is_empty()) {
						push_console_log(tree, &state, "ERR", line);
					}
					(ToastKind::Error, "Export Failed", "The errors are in the console.".to_string())
				}
			};
			if result.is_ok() {
				push_console_log(tree, &state, "EXPORT", &format!("Exported to {message}"));
			}
			update_header_and_status(tree, &state, Some(format!("{title}: {message}")));
			Toast::builder().title(title).message(message).kind(kind).show(tree);
		});
	});
}


#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn projects_are_checked_before_an_export() {
		let dir = std::env::temp_dir().join(format!("mochi_export_test_{}", std::process::id()));
		std::fs::create_dir_all(dir.join("scenes")).unwrap();
		assert!(check(&dir).is_err());
		let config = ProjectConfig::from_ron_str(
			"(name: \"A Game\", version: \"1\", window: (title: \"\", width: 1, height: 1, vsync: true), scene: (start_scene: \"scenes/main.mscene\"))",
		);
		std::fs::write(dir.join("mochi.ron"), ron::to_string(&config.unwrap()).unwrap()).unwrap();
		assert!(check(&dir).unwrap_err().contains("does not exist"));
		std::fs::write(dir.join("scenes/main.mscene.ron"), "").unwrap();
		assert_eq!(check(&dir), Ok(()));
		let _ = std::fs::remove_dir_all(&dir);
		assert_eq!(default_output("A Game", Target::Android), "dist/a_game.apk");
	}
}
