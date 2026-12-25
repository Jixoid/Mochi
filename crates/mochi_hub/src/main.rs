// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


fn main() {
	let cwd = std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from("."));
	if let Err(err) = mochi_hub::run(cwd) {
		eprintln!("[Mochi Hub] Fatal error: {err}");
		mochi_nimbus::app::show_error("Mochi Hub could not start", &err);
		std::process::exit(1);
	}
}
