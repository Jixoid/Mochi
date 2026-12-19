// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use mochi_project::UserDirs;
use serde::{Deserialize, Serialize};


/// How to reach a running Studio: written by Studio, read by `mochi mcp`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectionInfo {
	pub pid: u32,
	pub port: u16,
	pub token: String,
	pub project_dir: PathBuf,
	pub started_unix: u64,
}

impl ConnectionInfo {
	fn file_in(dir: &Path, pid: u32) -> PathBuf {
		dir.join(format!("studio-{pid}.json"))
	}

	/// Writes the file readable by the user only, as it holds the token. The file goes when the result is dropped.
	pub fn announce(&self, dir: &Path) -> Result<Announcement, String> {
		self.write(dir).map(Announcement)
	}

	fn write(&self, dir: &Path) -> Result<PathBuf, String> {
		fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
		let path = Self::file_in(dir, self.pid);
		let text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
		let mut options = fs::OpenOptions::new();
		options.write(true).create(true).truncate(true);
		#[cfg(unix)]
		std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
		let mut file = options.open(&path).map_err(|e| format!("{}: {e}", path.display()))?;
		file.write_all(text.as_bytes()).map_err(|e| format!("{}: {e}", path.display()))?;
		Ok(path)
	}

	fn read_all(dir: &Path) -> Vec<(PathBuf, Self)> {
		let Ok(entries) = fs::read_dir(dir) else {
			return Vec::new();
		};
		entries
			.flatten()
			.map(|e| e.path())
			.filter(|p| p.extension().is_some_and(|e| e == "json"))
			.filter_map(|p| {
				let info = serde_json::from_str(&fs::read_to_string(&p).ok()?).ok()?;
				Some((p, info))
			})
			.collect()
	}
}


/// A connection file; removed when dropped.
pub struct Announcement(PathBuf);

impl Drop for Announcement {
	fn drop(&mut self) {
		let _ = fs::remove_file(&self.0);
	}
}


/// Where running Studios announce themselves.
pub fn discovery_dir() -> Option<PathBuf> {
	Some(UserDirs::for_app("Mochi")?.state().join("mcp"))
}


/// Running Studios, newest first; only those with `project` open when it is given. Each comes with its file.
pub fn find_studio(dir: &Path, project: Option<&Path>) -> Vec<(PathBuf, ConnectionInfo)> {
	let wanted = project.map(|p| fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf()));
	let mut found: Vec<_> = ConnectionInfo::read_all(dir)
		.into_iter()
		.filter(|(_, info)| {
			wanted
				.as_ref()
				.is_none_or(|w| fs::canonicalize(&info.project_dir).unwrap_or_else(|_| info.project_dir.clone()) == *w)
		})
		.collect();
	found.sort_by_key(|(_, info)| std::cmp::Reverse(info.started_unix));
	found
}


#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn finds_newest_studio_and_filters_by_project() {
		let dir = std::env::temp_dir().join(format!("mochi_mcp_discovery_{}", std::process::id()));
		let _ = fs::remove_dir_all(&dir);
		let project_a = dir.join("a");
		let project_b = dir.join("b");
		fs::create_dir_all(&project_a).unwrap();
		fs::create_dir_all(&project_b).unwrap();
		let info = |pid, project: &Path, started_unix| ConnectionInfo {
			pid,
			port: 1000,
			token: "t".into(),
			project_dir: project.to_path_buf(),
			started_unix,
		};
		info(1, &project_a, 10).write(&dir).unwrap();
		info(2, &project_b, 20).write(&dir).unwrap();
		info(3, &project_a, 30).write(&dir).unwrap();

		let all: Vec<u32> = find_studio(&dir, None).iter().map(|(_, i)| i.pid).collect();
		assert_eq!(all, [3, 2, 1]);
		let only_b: Vec<u32> = find_studio(&dir, Some(&project_b)).iter().map(|(_, i)| i.pid).collect();
		assert_eq!(only_b, [2]);
		let _ = fs::remove_dir_all(&dir);
	}
}
