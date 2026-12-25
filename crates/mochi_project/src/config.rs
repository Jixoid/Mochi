// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::fs;
use std::path::{Path, PathBuf};
use serde::{Deserialize, Serialize};

fn default_root_dir() -> PathBuf {
	PathBuf::from(".")
}


#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WindowConfig {
	pub title: String,
	pub width: u32,
	pub height: u32,
	pub vsync: bool,
}

impl Default for WindowConfig {
	fn default() -> Self {
		Self {
			title: "Mochi Engine".to_string(),
			width: 1280,
			height: 720,
			vsync: true,
		}
	}
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct RenderingConfig {
	pub validation: bool,
	/// The anti-aliasing a game starts with. Scripts can change it.
	pub anti_aliasing: mochi_rendering::AntiAliasingMode,
	/// A project shader (`shaders/my_pbr.qw`) that replaces the engine's PBR shader for every material without
	/// its own `shader`.
	pub default_surface_shader: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SceneConfig {
	pub start_scene: String,
}

impl Default for SceneConfig {
	fn default() -> Self {
		Self {
			start_scene: "scenes/main.mscene.ron".to_string(),
		}
	}
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProjectConfig {
	pub name: String,
	pub version: String,
	pub window: WindowConfig,
	pub scene: SceneConfig,

	#[serde(default)]
	pub rendering: RenderingConfig,

	#[serde(default)]
	pub audio: mochi_audio::BusLayout,

	/// The actions scripts ask for by name, and the keys, buttons and sticks that drive them.
	#[serde(default)]
	pub input: mochi_input::ActionMap,

	#[serde(default)]
	pub export: crate::ExportConfig,

	#[serde(skip, default = "default_root_dir")]
	pub root_dir: PathBuf,

	// Backend
	#[serde(default)]
	pub rhi: Option<String>,
	#[serde(default)]
	pub ahi: Option<String>,
	#[serde(default)]
	pub phi: Option<String>,
}

impl Default for ProjectConfig {
	fn default() -> Self {
		Self {
			name: "Mochi Engine".to_string(),
			version: "0.1.0".to_string(),
			window: WindowConfig::default(),
			rendering: RenderingConfig::default(),
			audio: mochi_audio::BusLayout::default(),
			input: mochi_input::ActionMap::default(),
			scene: SceneConfig::default(),
			export: crate::ExportConfig::default(),
			root_dir: default_root_dir(),

			rhi: None,
			ahi: None,
			phi: None,
		}
	}
}

impl ProjectConfig {
	/// The folder with `mochi.ron` that holds `start`, as an absolute path.
	pub fn find_project_root(start: impl AsRef<Path>) -> Option<PathBuf> {
		let absolute = std::path::absolute(Path::new(".").join(start)).ok()?;
		let p = absolute.as_path();
		let mut current = if p.is_file() { p.parent() } else { Some(p) };
		while let Some(dir) = current {
			if dir.join("mochi.ron").exists() {
				return Some(dir.to_path_buf());
			}
			current = dir.parent();
		}
		None
	}

	pub fn from_ron_str(content: &str) -> Result<Self, String> {
		ron::from_str::<Self>(content).map_err(|e| format!("cannot parse mochi.ron: {e}"))
	}

	pub fn load(path: impl AsRef<Path>) -> Result<Self, String> {
		let p = path.as_ref();
		let (target_file, root_dir) = if p.is_file() {
			let root = Self::find_project_root(p).ok_or_else(|| format!("cannot find mochi.ron in '{}'", p.display()))?;
			(p.to_path_buf(), root)
		} else {
			let root = Self::find_project_root(p).ok_or_else(|| format!("cannot find mochi.ron in '{}'", p.display()))?;
			(root.join("mochi.ron"), root)
		};

		if !target_file.exists() {
			return Err(format!("cannot find mochi.ron in '{}'", root_dir.display()));
		}

		let content = fs::read_to_string(&target_file).map_err(|e| format!("cannot read '{}': {e}", target_file.display()))?;

		let mut config = ron::from_str::<Self>(&content).map_err(|e| format!("cannot parse '{}': {e}", target_file.display()))?;

		config.root_dir = root_dir;
		Ok(config)
	}

	pub fn resolve_path(&self, rel_path: impl AsRef<Path>) -> PathBuf {
		let p = rel_path.as_ref();
		if p.is_absolute() { p.to_path_buf() } else { self.root_dir.join(p) }
	}

	pub fn to_ron_string(&self) -> Result<String, String> {
		ron::ser::to_string_pretty(self, ron::ser::PrettyConfig::default()).map_err(|e| format!("Failed to serialize config: {e}"))
	}

	pub fn save_to_file(&self, path: &str) -> Result<(), String> {
		fs::write(path, self.to_ron_string()?).map_err(|e| format!("Failed to write config file: {e}"))
	}
}
