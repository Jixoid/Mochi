// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};


#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedServer {
	/// `host:port`
	pub addr: String,
	/// The project to open; `None` when the server hosts only one.
	#[serde(default)]
	pub project: Option<String>,
	pub token: String,
	/// Unix seconds.
	#[serde(default)]
	pub last_used: u64,
}

impl SavedServer {
	pub fn label(&self) -> String {
		match &self.project {
			Some(project) => format!("{project} @ {}", self.addr),
			None => self.addr.clone(),
		}
	}
}


/// The servers this user connects to, newest first (`servers.ron` in the user config folder). It holds tokens,
/// so it is written readable by its owner only.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedServers {
	pub servers: Vec<SavedServer>,
}

impl SavedServers {
	pub fn file() -> Option<PathBuf> {
		Some(mochi_project::UserDirs::for_app("Mochi")?.config().join("servers.ron"))
	}

	pub fn load() -> Self {
		Self::file().map(|f| Self::load_from(&f)).unwrap_or_default()
	}

	pub fn load_from(path: &Path) -> Self {
		std::fs::read_to_string(path).ok().and_then(|text| ron::from_str(&text).ok()).unwrap_or_default()
	}

	pub fn save(&self) -> Result<(), String> {
		let file = Self::file().ok_or("no user config folder on this platform")?;
		self.save_to(&file)
	}

	pub fn save_to(&self, path: &Path) -> Result<(), String> {
		let text = ron::ser::to_string_pretty(self, ron::ser::PrettyConfig::default()).map_err(|e| e.to_string())?;
		if let Some(dir) = path.parent() {
			std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
		}
		write_private(path, &text).map_err(|e| format!("{}: {e}", path.display()))
	}

	/// The newest token saved for `addr`.
	pub fn token(&self, addr: &str) -> Option<&str> {
		self.servers.iter().find(|s| s.addr == addr).map(|s| s.token.as_str())
	}

	/// Adds the server, or updates its token, and moves it to the top.
	pub fn remember(&mut self, addr: &str, project: Option<&str>, token: &str) {
		self.forget(addr, project);
		let last_used = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
		self.servers.insert(
			0,
			SavedServer {
				addr: addr.to_string(),
				project: project.map(str::to_string),
				token: token.to_string(),
				last_used,
			},
		);
	}

	pub fn forget(&mut self, addr: &str, project: Option<&str>) {
		self.servers.retain(|s| !(s.addr == addr && s.project.as_deref() == project));
	}
}


fn write_private(path: &Path, text: &str) -> std::io::Result<()> {
	use std::io::Write;
	let mut options = std::fs::OpenOptions::new();
	options.write(true).create(true).truncate(true);
	#[cfg(unix)]
	std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
	let mut file = options.open(path)?;
	#[cfg(unix)]
	file.set_permissions(std::os::unix::fs::PermissionsExt::from_mode(0o600))?;
	file.write_all(text.as_bytes())
}


#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn remember_moves_to_top_and_keeps_projects_apart() {
		let mut saved = SavedServers::default();
		saved.remember("a:1", None, "t1");
		saved.remember("b:2", Some("game"), "t2");
		saved.remember("b:2", Some("demo"), "t3");
		saved.remember("a:1", None, "t4");
		let labels: Vec<_> = saved.servers.iter().map(SavedServer::label).collect();
		assert_eq!(labels, ["a:1", "demo @ b:2", "game @ b:2"]);
		assert_eq!(saved.token("a:1"), Some("t4"));
		assert_eq!(saved.token("b:2"), Some("t3"));

		let dir = std::env::temp_dir().join(format!("mochi_saved_servers_{}", std::process::id()));
		let file = dir.join("servers.ron");
		saved.save_to(&file).unwrap();
		assert_eq!(SavedServers::load_from(&file), saved);
		#[cfg(unix)]
		assert_eq!(std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(&file).unwrap().permissions()) & 0o777, 0o600);
		let _ = std::fs::remove_dir_all(dir);
	}
}
