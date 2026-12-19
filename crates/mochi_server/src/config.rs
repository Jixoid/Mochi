// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::path::{Path, PathBuf};

use mochi_editor::ActorKind;
use serde::{Deserialize, Serialize};


#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Role {
	Editor,
	/// Sees everything, changes nothing.
	Viewer,
}


#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserConfig {
	pub id: String,
	pub name: String,
	pub kind: ActorKind,
	pub role: Role,
	/// What the user's clients send to log in; unique per user.
	pub token: String,
}


#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectEntry {
	/// What clients ask for.
	pub name: String,
	pub dir: PathBuf,
}


/// `server.ron`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerConfig {
	/// `host:port`. Plain TCP: keep it on a trusted network or behind an SSH tunnel.
	#[serde(default = "default_listen")]
	pub listen: String,
	pub projects: Vec<ProjectEntry>,
	pub users: Vec<UserConfig>,
}

fn default_listen() -> String {
	"127.0.0.1:7270".into()
}

impl ServerConfig {
	pub fn load(path: &Path) -> Result<Self, String> {
		let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
		let mut config: Self = ron::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
		let base = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
		let base = std::fs::canonicalize(base).unwrap_or_else(|_| base.to_path_buf());
		for p in &mut config.projects {
			if p.dir.is_relative() {
				p.dir = base.join(&p.dir);
			}
		}
		config.check().map_err(|e| format!("{}: {e}", path.display()))?;
		Ok(config)
	}

	pub fn check(&self) -> Result<(), String> {
		for (i, u) in self.users.iter().enumerate() {
			if u.token.len() < 16 {
				return Err(format!("user `{}`: the token must be at least 16 characters", u.id));
			}
			if self.users[..i].iter().any(|o| o.id == u.id || o.token == u.token) {
				return Err(format!("user `{}`: ids and tokens must be unique", u.id));
			}
		}
		for p in &self.projects {
			if !p.dir.join("mochi.ron").is_file() {
				return Err(format!(
					"project `{}`: {} is not a Mochi project (no mochi.ron); set its `dir` to the project folder",
					p.name,
					p.dir.display()
				));
			}
		}
		Ok(())
	}

	/// A starting `server.ron` with fresh tokens.
	pub fn example() -> Self {
		let user = |id: &str, name: &str, kind, role| UserConfig {
			id: id.into(),
			name: name.into(),
			kind,
			role,
			token: mochi_mcp::new_token(),
		};
		Self {
			listen: default_listen(),
			projects: vec![ProjectEntry {
				name: "game".into(),
				dir: PathBuf::from("game"),
			}],
			users: vec![
				user("alice", "Alice", ActorKind::Human, Role::Editor),
				user("bob", "Bob", ActorKind::Human, Role::Viewer),
				user("claude", "Claude", ActorKind::Agent, Role::Editor),
			],
		}
	}

	pub fn to_text(&self) -> String {
		ron::ser::to_string_pretty(self, ron::ser::PrettyConfig::default()).unwrap_or_default()
	}
}


/// The token for a server address: `MOCHI_TOKEN`, else `servers.ron` in the user config folder (a map of
/// `"host:port": "token"`).
pub fn client_token(addr: &str) -> Result<String, String> {
	if let Ok(token) = std::env::var("MOCHI_TOKEN")
		&& !token.is_empty()
	{
		return Ok(token);
	}
	let file = credentials_file().ok_or("no user config folder on this platform; set MOCHI_TOKEN")?;
	let text = std::fs::read_to_string(&file).unwrap_or_default();
	let tokens: std::collections::BTreeMap<String, String> = ron::from_str(&text).unwrap_or_default();
	tokens.get(addr).cloned().ok_or_else(|| {
		format!(
			"no token for {addr}: add `\"{addr}\": \"<token>\"` to {} or set MOCHI_TOKEN",
			file.display()
		)
	})
}

/// Where `mochi server` looks for its configuration when the current folder has none.
pub fn server_config_file() -> Option<PathBuf> {
	Some(mochi_project::UserDirs::for_app("Mochi")?.config().join("server.ron"))
}

pub fn credentials_file() -> Option<PathBuf> {
	Some(mochi_project::UserDirs::for_app("Mochi")?.config().join("servers.ron"))
}


#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn the_example_reads_back() {
		let example = ServerConfig::example();
		let back: ServerConfig = ron::from_str(&example.to_text()).unwrap();
		assert_eq!(back, example);
	}
}
