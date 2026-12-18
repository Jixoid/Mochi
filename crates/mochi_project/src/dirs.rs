// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın



use std::path::{Path, PathBuf};


/// Per-user folders of one application, where each platform expects them:
///
/// | | Linux (XDG) | Windows | macOS |
/// |---|---|---|---|
/// | config | `$XDG_CONFIG_HOME/<app>` (`~/.config`) | `%APPDATA%\<App>\config` | `~/Library/Application Support/<App>` |
/// | data | `$XDG_DATA_HOME/<app>` (`~/.local/share`) | `%APPDATA%\<App>\data` | `~/Library/Application Support/<App>` |
/// | state | `$XDG_STATE_HOME/<app>` (`~/.local/state`) | `%LOCALAPPDATA%\<App>\state` | `~/Library/Application Support/<App>` |
/// | cache | `$XDG_CACHE_HOME/<app>` (`~/.cache`) | `%LOCALAPPDATA%\<App>\cache` | `~/Library/Caches/<App>` |
///
/// `<app>` is the lowercase name on Linux. Config holds settings the user chose, data files the user would back up
/// (plugins, saves), state things worth keeping but not backing up (window layout, recent files), and cache what can
/// be rebuilt (compiled shaders, pipeline caches). The folders are not created here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UserDirs {
	config: PathBuf,
	data: PathBuf,
	state: PathBuf,
	cache: PathBuf,
}

impl UserDirs {
	/// The folders of `app` ("Mochi" for the engine and Studio, a game's name for games), or `None` when the platform
	/// gives no home folder (Android: use [`UserDirs::under`] with the app's data folder).
	pub fn for_app(app: &str) -> Option<Self> {
		let env = |name: &str| std::env::var_os(name).map(PathBuf::from).filter(|p| p.is_absolute());
		Self::resolve(app, std::env::consts::OS, env)
	}

	/// All four folders inside `root`, for platforms that hand an app one private folder.
	pub fn under(root: &Path) -> Self {
		Self {
			config: root.join("config"),
			data: root.join("data"),
			state: root.join("state"),
			cache: root.join("cache"),
		}
	}

	pub fn config(&self) -> &Path {
		&self.config
	}

	pub fn data(&self) -> &Path {
		&self.data
	}

	pub fn state(&self) -> &Path {
		&self.state
	}

	pub fn cache(&self) -> &Path {
		&self.cache
	}

	fn resolve(app: &str, os: &str, env: impl Fn(&str) -> Option<PathBuf>) -> Option<Self> {
		match os {
			"windows" => {
				let roaming = env("APPDATA")?.join(app);
				let local = env("LOCALAPPDATA").map_or_else(|| roaming.clone(), |p| p.join(app));
				Some(Self {
					config: roaming.join("config"),
					data: roaming.join("data"),
					state: local.join("state"),
					cache: local.join("cache"),
				})
			}
			"macos" | "ios" => {
				let library = env("HOME")?.join("Library");
				let support = library.join("Application Support").join(app);
				Some(Self {
					config: support.clone(),
					data: support.clone(),
					state: support,
					cache: library.join("Caches").join(app),
				})
			}
			"android" => None,
			_ => {
				let home = env("HOME");
				let base = |var: &str, fallback: &str| env(var).or_else(|| home.as_ref().map(|h| h.join(fallback)));
				let app = app.to_lowercase();
				Some(Self {
					config: base("XDG_CONFIG_HOME", ".config")?.join(&app),
					data: base("XDG_DATA_HOME", ".local/share")?.join(&app),
					state: base("XDG_STATE_HOME", ".local/state")?.join(&app),
					cache: base("XDG_CACHE_HOME", ".cache")?.join(&app),
				})
			}
		}
	}
}


#[cfg(test)]
mod tests {
	use super::*;

	fn env<'a>(vars: &'a [(&str, &str)]) -> impl Fn(&str) -> Option<PathBuf> + 'a {
		|name| vars.iter().find(|(k, _)| *k == name).map(|(_, v)| PathBuf::from(v))
	}

	#[test]
	fn linux_follows_xdg_with_home_fallbacks() {
		let dirs = UserDirs::resolve("Mochi", "linux", env(&[("HOME", "/home/u"), ("XDG_CONFIG_HOME", "/cfg")])).unwrap();
		assert_eq!(dirs.config(), Path::new("/cfg/mochi"));
		assert_eq!(dirs.data(), Path::new("/home/u/.local/share/mochi"));
		assert_eq!(dirs.state(), Path::new("/home/u/.local/state/mochi"));
		assert_eq!(dirs.cache(), Path::new("/home/u/.cache/mochi"));
		assert_eq!(UserDirs::resolve("Mochi", "linux", env(&[])), None);
	}

	#[test]
	fn windows_splits_roaming_and_local_app_data() {
		let vars = [("APPDATA", r"C:\Users\u\AppData\Roaming"), ("LOCALAPPDATA", r"C:\Users\u\AppData\Local")];
		let dirs = UserDirs::resolve("Mochi", "windows", env(&vars)).unwrap();
		assert_eq!(dirs.config(), Path::new(r"C:\Users\u\AppData\Roaming").join("Mochi").join("config"));
		assert_eq!(dirs.cache(), Path::new(r"C:\Users\u\AppData\Local").join("Mochi").join("cache"));
	}

	#[test]
	fn macos_uses_library_folders() {
		let dirs = UserDirs::resolve("Mochi", "macos", env(&[("HOME", "/Users/u")])).unwrap();
		assert_eq!(dirs.config(), Path::new("/Users/u/Library/Application Support/Mochi"));
		assert_eq!(dirs.cache(), Path::new("/Users/u/Library/Caches/Mochi"));
	}
}
