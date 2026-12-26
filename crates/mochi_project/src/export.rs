// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::ProjectConfig;


/// What a game can be exported for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Platform {
	Linux,
	Windows,
	Android,
}

impl Platform {
	pub const ALL: [Self; 3] = [Self::Linux, Self::Windows, Self::Android];

	pub fn name(self) -> &'static str {
		match self {
			Self::Linux => "Linux",
			Self::Windows => "Windows",
			Self::Android => "Android",
		}
	}

	/// The name for commands and files, the same as [`std::env::consts::OS`].
	pub fn id(self) -> &'static str {
		match self {
			Self::Linux => "linux",
			Self::Windows => "windows",
			Self::Android => "android",
		}
	}

	pub fn from_id(id: &str) -> Option<Self> {
		Self::ALL.into_iter().find(|platform| platform.id() == id)
	}

	/// The one that this program runs on.
	pub fn host() -> Option<Self> {
		Self::from_id(std::env::consts::OS)
	}
}

/// What an export asks for. Empty texts stand for the defaults that [`ProjectConfig`] gives.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ExportConfig {
	pub linux: DesktopExport,
	pub windows: DesktopExport,
	pub android: AndroidExport,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DesktopExport {
	/// The folder to write, from the project folder.
	pub output: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AndroidExport {
	/// The `.apk` file to write, from the project folder.
	pub output: String,
	pub package_id: String,
	/// Has to grow with each release for stores and updates.
	pub version_code: u32,
	pub abi: String,
	/// The oldest Android that can run the game, as an API level.
	pub min_api: u32,
	/// The file with the signing key, from the project folder. Without one the game is signed for tests only.
	pub keystore: String,
	pub key_alias: String,
	/// Brings the Turnip driver for Adreno 6xx and 7xx GPUs along. Their own drivers refuse some valid shaders.
	pub adreno_driver: bool,
}

impl Default for AndroidExport {
	fn default() -> Self {
		Self {
			output: String::new(),
			package_id: String::new(),
			version_code: 1,
			abi: "arm64-v8a".to_string(),
			min_api: 29,
			keystore: String::new(),
			key_alias: String::new(),
			adreno_driver: false,
		}
	}
}

fn or<'a>(set: &'a str, default: &'a str) -> &'a str {
	if set.trim().is_empty() { default } else { set.trim() }
}

impl ProjectConfig {
	/// The project's name for files and package ids: small letters, digits and `_`.
	fn slug(&self) -> String {
		let words = self.name.split(|c: char| !c.is_ascii_alphanumeric()).filter(|word| !word.is_empty());
		let slug = words.map(str::to_ascii_lowercase).collect::<Vec<_>>().join("_");
		if slug.starts_with(|c: char| c.is_ascii_alphabetic()) { slug } else { format!("game_{slug}").trim_end_matches('_').to_string() }
	}

	/// The file or folder that an export writes, as it is written in the settings.
	pub fn export_output(&self, platform: Platform) -> String {
		let folder = || format!("dist/{}-{}", self.slug(), platform.id());
		match platform {
			Platform::Linux => or(&self.export.linux.output, &folder()).to_string(),
			Platform::Windows => or(&self.export.windows.output, &folder()).to_string(),
			Platform::Android => or(&self.export.android.output, &format!("dist/{}.apk", self.slug())).to_string(),
		}
	}

	pub fn android_package_id(&self) -> String {
		or(&self.export.android.package_id, &format!("org.qaos.mochi.{}", self.slug())).to_string()
	}

	pub fn android_keystore(&self, project: &Path) -> Option<PathBuf> {
		let keystore = self.export.android.keystore.trim();
		(!keystore.is_empty()).then(|| project.join(keystore))
	}
}

/// What Android does not accept about a package id.
pub fn check_package_id(id: &str) -> Result<(), String> {
	let is_name = |part: &str| part.starts_with(|c: char| c.is_ascii_alphabetic()) && part.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
	if id.contains('.') && id.split('.').all(is_name) {
		return Ok(());
	}
	Err(format!("`{id}` is not a package id: it needs two or more names with dots between them, like `com.studio.game`"))
}


#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn empty_settings_have_defaults() {
		let mut config = ProjectConfig { name: "Mochi - Shader Test!".into(), ..Default::default() };
		assert_eq!(config.export_output(Platform::Android), "dist/mochi_shader_test.apk");
		assert_eq!(config.export_output(Platform::Windows), "dist/mochi_shader_test-windows");
		assert_eq!(config.android_package_id(), "org.qaos.mochi.mochi_shader_test");
		assert_eq!(config.android_keystore(Path::new("/p")), None);
		config.name = "2048".into();
		assert_eq!(config.android_package_id(), "org.qaos.mochi.game_2048");
		config.name = "Çay".into();
		assert_eq!(check_package_id(&config.android_package_id()), Ok(()));
		config.export.android.package_id = " com.me.tea ".into();
		config.export.android.keystore = "keys/a.jks".into();
		assert_eq!(config.android_package_id(), "com.me.tea");
		assert_eq!(config.android_keystore(Path::new("/p")), Some("/p/keys/a.jks".into()));
	}

	#[test]
	fn package_ids_follow_the_rules_of_android() {
		assert!(check_package_id("com.studio.my_game2").is_ok());
		for wrong in ["game", "com..game", "com.2d.game", "com.my-game", "com.game.", ""] {
			assert!(check_package_id(wrong).is_err(), "{wrong}");
		}
	}
}
