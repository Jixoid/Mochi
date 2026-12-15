// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


fn main() {
	#[cfg(feature = "compress")]
	{
		let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
		if target_os == "linux" {
			println!("cargo:rustc-link-lib=stdc++");
		} else if target_os == "macos" {
			println!("cargo:rustc-link-lib=c++");
		}
	}
}
