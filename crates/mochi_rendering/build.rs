// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın



use std::env;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;


/// Embeds the `.qw` sources of `res/shaders` (compiled at startup into the user's shader cache) and the effect files
/// of `res/post`. With the `embed_shaders` feature, also compiles the shaders now and embeds the bytecode, for
/// platforms that cannot run QW (Android).
fn main() {
	let manifest_dir = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("set by cargo"));
	let shader_dir = manifest_dir.join("../../res/shaders").canonicalize().expect("res/shaders exists");
	println!("cargo:rerun-if-changed={}", shader_dir.display());

	let mut sources = Vec::new();
	collect_sources(&shader_dir, &shader_dir, &mut sources);
	sources.sort();
	let programs: Vec<String> = sources
		.iter()
		.filter(|(rel, _)| !rel.contains('/'))
		.map(|(rel, _)| rel.trim_end_matches(".qw").to_string())
		.collect();

	let mut out = String::from("/// Every engine shader source, by path relative to `res/shaders`.\npub(crate) const SOURCES: &[(&str, &str)] = &[\n");
	for (rel, abs) in &sources {
		writeln!(out, "\t({rel:?}, include_str!({:?})),", abs.display().to_string()).unwrap();
	}
	out.push_str("];\n\n/// The engine shader files, by name (`pbr` is `pbr.qw`).\npub(crate) const PROGRAMS: &[&str] = &[\n");
	for name in &programs {
		writeln!(out, "\t{name:?},").unwrap();
	}
	out.push_str("];\n\n");

	let post_dir = manifest_dir.join("../../res/post").canonicalize().expect("res/post exists");
	println!("cargo:rerun-if-changed={}", post_dir.display());
	let mut effects: Vec<(String, PathBuf)> = fs::read_dir(&post_dir)
		.unwrap()
		.flatten()
		.map(|e| e.path())
		.filter(|p| p.to_string_lossy().ends_with(".mpost.ron"))
		.map(|p| (p.file_name().unwrap().to_string_lossy().into_owned(), p))
		.collect();
	effects.sort();
	out.push_str("/// The engine's post effects (`res/post`), by file name.\npub(crate) const POST_EFFECTS: &[(&str, &str)] = &[\n");
	for (name, abs) in &effects {
		writeln!(out, "\t({name:?}, include_str!({:?})),", abs.display().to_string()).unwrap();
	}
	out.push_str("];\n\n");

	let out_dir = PathBuf::from(env::var_os("OUT_DIR").expect("set by cargo"));
	if env::var_os("CARGO_FEATURE_EMBED_SHADERS").is_some() {
		let embed_dir = out_dir.join("embedded_shaders");
		fs::create_dir_all(&embed_dir).unwrap();
		out.push_str("/// Bytecode compiled at build time (`embed_shaders`).\npub(crate) const EMBEDDED: Option<&[EmbeddedShader]> = Some(&[\n");
		let jobs: Vec<(&String, &str)> = programs.iter().flat_map(|name| [(name, "spirv-unknown-vulkan"), (name, "dxil-unknown-directx")]).collect();
		let next = std::sync::atomic::AtomicUsize::new(0);
		std::thread::scope(|scope| {
			for _ in 0..std::thread::available_parallelism().map_or(4, |n| n.get()) {
				scope.spawn(|| {
					while let Some(&(name, target)) = jobs.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
						compile(&shader_dir.join(format!("{name}.qw")), target, &embed_dir.join(name));
					}
				});
			}
		});
		for name in &programs {
			let dir = embed_dir.join(name);
			let mut dxil: Vec<PathBuf> = fs::read_dir(&dir).unwrap().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "dxil")).collect();
			dxil.sort();
			write!(out, "\t({name:?}, include_bytes!({:?}), &[", dir.join("out.spv").display().to_string()).unwrap();
			for path in dxil {
				let entry = path.file_stem().unwrap().to_string_lossy().trim_start_matches("out.").to_string();
				write!(out, "({entry:?}, include_bytes!({:?})), ", path.display().to_string()).unwrap();
			}
			out.push_str("]),\n");
		}
		out.push_str("]);\n");
	} else {
		out.push_str("/// Bytecode compiled at build time (`embed_shaders`).\npub(crate) const EMBEDDED: Option<&[EmbeddedShader]> = None;\n");
	}
	fs::write(out_dir.join("engine_shaders.rs"), out).unwrap();
}

fn collect_sources(root: &Path, dir: &Path, out: &mut Vec<(String, PathBuf)>) {
	for entry in fs::read_dir(dir).unwrap().flatten() {
		let path = entry.path();
		if path.is_dir() {
			collect_sources(root, &path, out);
		} else if path.extension().is_some_and(|e| e == "qw") {
			let rel = path.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/");
			out.push((rel, path));
		}
	}
}

fn compile(src: &Path, target: &str, out_dir: &Path) {
	let output = Command::new("qw")
		.envs(library_env())
		.args(["compile", "-O2", "--target", target, "--outdir"])
		.arg(out_dir)
		.arg("--path")
		.arg(src)
		.output()
		.unwrap_or_else(|e| panic!("embed_shaders needs the QW compiler in PATH: {e}"));
	if !output.status.success() {
		panic!(
			"QW could not compile {} for {target}:\n{}{}",
			src.display(),
			String::from_utf8_lossy(&output.stderr),
			String::from_utf8_lossy(&output.stdout)
		);
	}
}

/// Same lookup as `mochi_files::qw::command` (a build script cannot use the crate it builds for).
fn library_env() -> Vec<(&'static str, PathBuf)> {
	let mut roots = Vec::new();
	let path = env::var_os("PATH").unwrap_or_default();
	let binary = env::split_paths(&path).map(|dir| dir.join(format!("qw{}", env::consts::EXE_SUFFIX))).find(|p| p.is_file());
	if let Some(real) = binary.and_then(|p| fs::canonicalize(p).ok()) {
		roots.extend(real.ancestors().skip(2).take(2).map(Path::to_path_buf));
	}
	if cfg!(unix) {
		roots.push(PathBuf::from("/usr/lib/qwc"));
	}
	let mut found = Vec::new();
	for (key, name) in [("QW_CORE", "core"), ("QW_STD", "std"), ("QW_SYS", "sys"), ("QW_RTL", "rtl")] {
		if env::var_os(key).is_some_and(|v| Path::new(&v).is_dir()) {
			continue;
		}
		if let Some(dir) = roots.iter().flat_map(|r| [r.join("libs").join(name), r.join(name)]).find(|d| d.is_dir()) {
			found.push((key, dir));
		}
	}
	found
}
