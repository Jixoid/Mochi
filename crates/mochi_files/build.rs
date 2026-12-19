// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


fn main() {
	if std::env::var_os("CARGO_FEATURE_RAW").is_some() {
		embed_engine_library();
	}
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


/// The engine's shader library (`res/shaders/lib`), which project shaders import as module `mochi`.
fn embed_engine_library() {
	let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../res/shaders/lib");
	println!("cargo:rerun-if-changed={}", dir.display());
	let mut files: Vec<_> = std::fs::read_dir(&dir)
		.expect("res/shaders/lib")
		.flatten()
		.map(|e| e.path())
		.filter(|p| p.extension().is_some_and(|e| e == "qw"))
		.collect();
	files.sort();
	let mut out = String::from("/// The engine shader library: `(file name, source)`.\npub const ENGINE_LIBRARY: &[(&str, &str)] = &[\n");
	for path in files {
		println!("cargo:rerun-if-changed={}", path.display());
		let name = path.file_name().unwrap().to_string_lossy().into_owned();
		out.push_str(&format!("\t({name:?}, include_str!({:?})),\n", path.canonicalize().unwrap().display().to_string()));
	}
	out.push_str("];\n");
	let dest = std::path::Path::new(&std::env::var("OUT_DIR").unwrap()).join("engine_library.rs");
	std::fs::write(dest, out).unwrap();
}
