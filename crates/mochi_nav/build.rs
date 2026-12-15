// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::path::Path;


const MODULES: [&str; 3] = ["Recast", "Detour", "DetourCrowd"];


fn main() {
	let vendor = Path::new("vendor/recastnavigation");
	let mut build = cc::Build::new();
	build.cpp(true).warnings(false).file("src/shim.cpp");
	for module in MODULES {
		build.include(vendor.join(module).join("Include"));
		let sources = vendor.join(module).join("Source");
		for entry in std::fs::read_dir(&sources).expect("vendored recastnavigation sources") {
			let path = entry.expect("readable source entry").path();
			if path.extension().is_some_and(|e| e == "cpp") {
				build.file(path);
			}
		}
	}
	if build.get_compiler().is_like_msvc() {
		build.flag("/EHsc");
	} else {
		build.flag("-std=c++11");
	}
	build.compile("mochi_recast");

	println!("cargo:rerun-if-changed=src/shim.cpp");
	println!("cargo:rerun-if-changed=vendor/recastnavigation");
}
