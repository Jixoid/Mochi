// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın
//! Runs the `game.mpak` next to it. `mochi export` puts a copy of it, named after the game, into desktop builds.
#![cfg_attr(windows, windows_subsystem = "windows")]


#[cfg(not(target_os = "android"))]
fn main() {
	mochi::except::start();
	let run = || -> Result<(), String> {
		let exe = std::env::current_exe().map_err(|e| e.to_string())?;
		let engine = mochi::core::Engine::from_pak(&[exe.with_file_name("game.mpak")], |_| {})?;
		engine.run().map_err(|e| e.to_string())
	};
	if let Err(e) = run() {
		let game = std::env::current_exe().ok().and_then(|p| Some(p.file_stem()?.to_string_lossy().into_owned()));
		mochi::core::show_error(&format!("{} could not start", game.as_deref().unwrap_or("The game")), &e);
		std::process::exit(1);
	}
}

#[cfg(target_os = "android")]
fn main() {}
