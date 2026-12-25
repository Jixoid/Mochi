// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::path::PathBuf;
use owo_colors::OwoColorize;

use mochi::core::{Engine, EngineOptions, RecordOptions};
use mochi::project::ProjectConfig;

use crate::compile::CompileInfo;
use crate::{exit_panic, exit_start_failed};


pub struct DebugInfo {
	pub path: PathBuf,
	pub scene: Option<String>,
	pub validation: bool,
	pub no_compile: bool,
	pub force_recompile: bool,

	pub backend_rhi: Option<String>,
	pub backend_ahi: Option<String>,
	pub backend_phi: Option<String>,

	/// Writes the game to a file instead of showing it, in images of this size.
	pub record: Option<(RecordOptions, Option<(u32, u32)>)>,
}

impl DebugInfo {
	pub fn doit(self) {
		let path = self
			.path
			.canonicalize()
			.unwrap_or_else(|e| exit_panic!("path could not resolved (\"{}\"): {e}", self.path.display()));

		let project_dir =
			ProjectConfig::find_project_root(path.clone()).unwrap_or_else(|| exit_panic!("cannot find `mochi.ron` in `{}`", path.display()));

		let config_file = project_dir.join("mochi.ron");

		if !config_file.exists() {
			exit_panic!("cannot find mochi.ron in '{}'", project_dir.display());
		}

		let mut config = ProjectConfig::load(&config_file).unwrap_or_else(|e| exit_panic!("{e}"));

		// Önce derle
		if !self.no_compile {
			CompileInfo::compile_project(&project_dir, self.force_recompile);
		}

		// Scene override
		if let Some(scene) = self.scene {
			let scene_path = PathBuf::from(&scene);
			let rel = if scene_path.is_absolute() {
				scene_path
					.strip_prefix(&project_dir)
					.unwrap_or_else(|_| exit_panic!("scene `{scene}` is outside project directory"))
					.to_string_lossy()
					.replace('\\', "/")
			} else {
				scene.replace('\\', "/")
			};
			config.scene.start_scene = rel;
		} else if path.is_file() && path.file_name().is_none_or(|n| n != "mochi.ron") {
			let rel = path
				.strip_prefix(&project_dir)
				.unwrap_or_else(|_| exit_panic!("scene `{}` is outside project directory", path.display()));
			config.scene.start_scene = rel.to_string_lossy().replace('\\', "/");
		}

		let cooked_scene = config.scene.start_scene.strip_suffix(".ron").unwrap_or(&config.scene.start_scene);
		let compiled_scene_path = project_dir.join("target").join(cooked_scene);
		if !compiled_scene_path.exists() {
			exit_panic!("compiled scene not found: `{}`", compiled_scene_path.display());
		}

		// Validation override
		if self.validation {
			config.rendering.validation = true;
		}

		// Backend override
		if let Some(rhi) = self.backend_rhi {
			config.rhi = Some(rhi);
		}
		if let Some(ahi) = self.backend_ahi {
			config.ahi = Some(ahi);
		}
		if let Some(phi) = self.backend_phi {
			config.phi = Some(phi);
		}

		eprintln!("{:>12}", "Running".green().bold());

		if let Some((_, Some((width, height)))) = self.record {
			(config.window.width, config.window.height) = (width, height);
		}
		let recording = self.record.is_some();
		// Nobody may be there to close a box while a recording runs.
		let fail = |err: String| -> ! {
			if recording {
				exit_panic!("{err}");
			}
			exit_start_failed(&err)
		};
		let engine = Engine::try_new(config, EngineOptions::default()).unwrap_or_else(|err| fail(err));

		let ended = match self.record {
			Some((options, _)) => engine.record(options),
			None => engine.run(),
		};
		if let Err(err) = ended {
			fail(err.to_string());
		}

		eprintln!("{:>12}", "Finished".green().bold());
	}
}
