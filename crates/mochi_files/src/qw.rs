// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın



use std::fs;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::OnceLock;
use std::time::SystemTime;

use crate::mshader::ShaderCode;


/// A shader bytecode target of the QW compiler.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum QwShaderTarget {
	Spirv,
	Dxil,
}

impl QwShaderTarget {
	pub fn triple(self) -> &'static str {
		match self {
			Self::Spirv => "spirv-unknown-vulkan",
			Self::Dxil => "dxil-unknown-directx",
		}
	}

	pub fn extension(self) -> &'static str {
		match self {
			Self::Spirv => "spv",
			Self::Dxil => "dxil",
		}
	}
}

/// A `qw` command with the QW library folders (`QW_CORE`, `QW_STD`, `QW_SYS`, `QW_RTL`) set when the environment
/// does not name existing ones: looked up next to the real `qw` binary, then in `/usr/lib/qwc`.
pub fn command() -> Command {
	static LIBRARY_ENV: OnceLock<Vec<(&'static str, PathBuf)>> = OnceLock::new();
	let mut cmd = Command::new("qw");
	cmd.envs(LIBRARY_ENV.get_or_init(library_env).iter().map(|(k, v)| (*k, v)));
	cmd
}

/// The folder of a QW library: `core`, `std` or `sys`.
pub fn library_dir(name: &str) -> Option<PathBuf> {
	let key = format!("QW_{}", name.to_ascii_uppercase());
	let named = std::env::var_os(&key).map(PathBuf::from).filter(|dir| dir.is_dir());
	named.or_else(|| library_env().into_iter().find(|(k, _)| *k == key).map(|(_, dir)| dir))
}

/// The `qw` in `PATH`, behind its links.
fn binary() -> Option<PathBuf> {
	let path = std::env::var_os("PATH").unwrap_or_default();
	let qw = std::env::split_paths(&path).map(|dir| dir.join(format!("qw{}", std::env::consts::EXE_SUFFIX))).find(|p| p.is_file())?;
	fs::canonicalize(qw).ok()
}

/// When the compiler or one of its libraries was last built or installed. What was compiled before that has to be compiled
/// again, since QW does not mix units of two builds. `None` without a compiler.
pub fn changed() -> Option<SystemTime> {
	let compiler = binary()?.with_file_name(format!("qw-compiler{}", std::env::consts::EXE_SUFFIX));
	let mut newest = changed_at(&compiler)?;
	let mut open: Vec<_> = ["core", "std", "sys"].into_iter().filter_map(library_dir).collect();
	while let Some(dir) = open.pop() {
		for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
			match entry.file_type() {
				Ok(kind) if kind.is_dir() => open.push(entry.path()),
				_ => newest = newest.max(changed_at(&entry.path()).unwrap_or(newest)),
			}
		}
	}
	Some(newest)
}

/// The time a file got its content or, if that is later, its place: a package keeps the time of the build.
fn changed_at(path: &Path) -> Option<SystemTime> {
	let meta = fs::metadata(path).ok()?;
	let modified = meta.modified().ok()?;
	#[cfg(unix)]
	let placed = {
		use std::os::unix::fs::MetadataExt;
		SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(meta.ctime().max(0) as u64)
	};
	#[cfg(not(unix))]
	let placed = meta.created().unwrap_or(modified);
	Some(modified.max(placed))
}

fn library_env() -> Vec<(&'static str, PathBuf)> {
	let mut roots = Vec::new();
	if let Some(real) = binary() {
		roots.extend(real.ancestors().skip(2).take(2).map(Path::to_path_buf));
	}
	if cfg!(unix) {
		roots.push(PathBuf::from("/usr/lib/qwc"));
	}
	let mut env = Vec::new();
	for (key, name) in [("QW_CORE", "core"), ("QW_STD", "std"), ("QW_SYS", "sys"), ("QW_RTL", "rtl")] {
		if std::env::var_os(key).is_some_and(|v| Path::new(&v).is_dir()) {
			continue;
		}
		if let Some(dir) = roots.iter().flat_map(|r| [r.join("libs").join(name), r.join(name)]).find(|d| d.is_dir()) {
			env.push((key, dir));
		}
	}
	env
}

/// Writes the source of the shader library into `dir`, as the crate `mochi` that shaders use.
pub fn write_engine_library(dir: &Path) -> std::io::Result<()> {
	let dir = dir.join("src");
	fs::create_dir_all(&dir)?;
	for (name, source) in ENGINE_LIBRARY {
		let file = dir.join(if *name == "mod.qw" { "lib.qw" } else { name });
		if fs::read_to_string(&file).ok().as_deref() != Some(*source) {
			fs::write(file, source)?;
		}
	}
	Ok(())
}

/// The folder with the shader library compiled for `target`; `cache` keeps it for the next shaders.
pub fn engine_library(cache: &Path, target: QwShaderTarget) -> Result<PathBuf, String> {
	let failed = |e: std::io::Error| format!("could not prepare the shader library in '{}': {e}", cache.display());
	fs::create_dir_all(cache).map_err(failed)?;
	// Shaders are compiled side by side, also by several programs, and the first one makes what all need.
	let lock = fs::File::create(cache.join("lock")).map_err(failed)?;
	lock.lock().map_err(failed)?;

	let mut hasher = std::hash::DefaultHasher::new();
	ENGINE_LIBRARY.hash(&mut hasher);
	let stamp = format!("{:016x}", hasher.finish());
	let dir = cache.join(target.extension());
	let stamp_file = dir.join("stamp");
	let compiled = fs::metadata(&stamp_file).and_then(|m| m.modified()).ok();
	let is_current = compiled.is_some_and(|at| changed().is_none_or(|t| t <= at));
	if is_current && fs::read_to_string(&stamp_file).is_ok_and(|s| s == stamp) {
		return Ok(dir);
	}
	let source = cache.join("source");
	write_engine_library(&source).map_err(failed)?;
	fs::create_dir_all(&dir).map_err(failed)?;
	let mut cmd = command();
	cmd.args(["compile", "-O2", "--target", target.triple(), "--krate-name", ENGINE_CRATE, "--outdir"]).arg(&dir);
	let output = cmd.arg("--path").arg(source.join("src/lib.qw")).output();
	let output = output.map_err(|e| format!("could not run the QW compiler (`qw`): {e}"))?;
	if !output.status.success() {
		return Err(format!("QW could not compile the shader library for {}: {}", target.triple(), output_text(&output)));
	}
	fs::write(&stamp_file, stamp).map_err(failed)?;
	Ok(dir)
}

/// The version line of the `qw` compiler in `PATH`.
pub fn version() -> Result<String, String> {
	let output = command().arg("--version").output().map_err(|e| format!("could not run the QW compiler (`qw`): {e}"))?;
	if !output.status.success() {
		return Err(format!("`qw --version` failed: {}", output_text(&output)));
	}
	Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

/// Compiles the QW shader at `source` and returns its entry points. `library` is the folder of [`engine_library`], for a
/// shader that uses it.
pub fn compile_shader(source: &Path, target: QwShaderTarget, library: Option<&Path>) -> Result<ShaderCode, String> {
	let work = WorkDir::new()?;
	let dep = library.map(|dir| format!("--dep={ENGINE_CRATE}={}", dir.display()));
	let output = command()
		.args(["compile", "-O2", "--target", target.triple()])
		.args(dep)
		.arg("--outdir")
		.arg(&work.0)
		.arg("--path")
		.arg(source)
		.output()
		.map_err(|e| format!("could not run the QW compiler (`qw`): {e}"))?;
	if !output.status.success() {
		return Err(format!("QW could not compile '{}' for {}: {}", source.display(), target.triple(), output_text(&output)));
	}
	let failed = |e: String| format!("QW output for '{}': {e}", source.display());
	let code = match target {
		QwShaderTarget::Spirv => ShaderCode::from_spirv(fs::read(work.0.join("out.spv")).map_err(|e| failed(e.to_string()))?),
		QwShaderTarget::Dxil => {
			let mut containers = Vec::new();
			for file in fs::read_dir(&work.0).map_err(|e| failed(e.to_string()))?.flatten() {
				let name = file.file_name().to_string_lossy().into_owned();
				if let Some(entry) = name.strip_prefix("out.").and_then(|n| n.strip_suffix(".dxil")) {
					containers.push((entry.to_string(), fs::read(file.path()).map_err(|e| failed(e.to_string()))?));
				}
			}
			containers.sort();
			ShaderCode::from_dxil(containers)
		}
	}
	.map_err(failed)?;
	if code.is_empty() {
		return Err(format!("'{}' has no `![vertex]`, `![fragment]` or `![compute]` function", source.display()));
	}
	Ok(code)
}

fn output_text(out: &Output) -> String {
	let stderr = String::from_utf8_lossy(&out.stderr);
	let stdout = String::from_utf8_lossy(&out.stdout);
	match (stderr.trim(), stdout.trim()) {
		("", "") => format!("{} (no output)", out.status),
		(err, "") => err.to_string(),
		("", std) => std.to_string(),
		(err, std) => format!("{err}\n{std}"),
	}
}

include!(concat!(env!("OUT_DIR"), "/engine_library.rs"));

/// The crate name of the engine library in project shaders (`use mochi::math::...`).
pub const ENGINE_CRATE: &str = "mochi";

/// A temporary directory removed on drop.
pub struct WorkDir(pub PathBuf);

impl WorkDir {
	pub fn new() -> Result<Self, String> {
		static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
		let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
		let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
		let dir = std::env::temp_dir().join(format!("mochi_qw_{}_{nanos}_{n}", std::process::id()));
		fs::create_dir_all(&dir).map_err(|e| format!("could not create '{}': {e}", dir.display()))?;
		Ok(Self(dir))
	}
}

impl Drop for WorkDir {
	fn drop(&mut self) {
		let _ = fs::remove_dir_all(&self.0);
	}
}
