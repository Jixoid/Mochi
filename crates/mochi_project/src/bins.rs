// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::path::PathBuf;


/// Another Mochi program (`mochi`, `mochi-studio`, `mochi-hub`, `mochi-server`): the one next to this executable
/// (debug builds also try `<name>.debug`), else the bare name, found through `PATH`.
pub fn sibling_binary(name: &str) -> PathBuf {
	let suffix = std::env::consts::EXE_SUFFIX;
	if let Ok(exe) = std::env::current_exe()
		&& let Some(dir) = exe.parent()
	{
		let debug = format!("{name}.debug");
		let candidates: &[&str] = if cfg!(debug_assertions) { &[&debug, name] } else { &[name] };
		for candidate in candidates {
			let path = dir.join(format!("{candidate}{suffix}"));
			if path.is_file() {
				return path;
			}
		}
	}
	PathBuf::from(format!("{name}{suffix}"))
}
