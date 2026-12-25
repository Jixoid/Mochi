// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın



use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::UNIX_EPOCH;

use mochi_files::mshader::ShaderCode;
use mochi_files::qw::{self, QwShaderTarget, WorkDir};
use mochi_rhi::ShaderFormat;

use crate::shaders::{ShaderLibrary, from_file, programs, sources, to_file};


/// How far [`ShaderCache::prepare`] got: `done` of `total` shaders, `current` being the last one finished.
#[derive(Copy, Clone, Debug)]
pub struct ShaderProgress<'a> {
	pub done: usize,
	pub total: usize,
	pub current: &'a str,
	pub compiled: bool,
}

/// Compiled engine shaders on disk, one folder per format: `<dir>/<format>/<name>-<source hash>.mshader`.
///
/// A file is valid while its sources (the shader and every shared `lib/` module) hash the same. The QW version and
/// its build are kept in `<format>/compiler`; a different compiler clears the folder. Without QW the cached files are still used.
#[derive(Clone, Debug)]
pub struct ShaderCache {
	dir: PathBuf,
}

impl ShaderCache {
	pub fn new(dir: impl Into<PathBuf>) -> Self {
		Self { dir: dir.into() }
	}

	pub fn dir(&self) -> &Path {
		&self.dir
	}

	/// Loads every engine shader for `formats`, compiling the ones missing from the cache in parallel.
	pub fn prepare(&self, formats: &[ShaderFormat], progress: &(dyn Fn(ShaderProgress<'_>) + Sync)) -> Result<ShaderLibrary, String> {
		let compiler = qw::version().map(|version| {
			let changed = qw::changed().and_then(|t| t.duration_since(UNIX_EPOCH).ok());
			format!("{version} {}", changed.map_or(0, |t| t.as_secs()))
		});
		let lib_hash = lib_sources_hash();
		let mut library = ShaderLibrary::new();
		let mut jobs = Vec::new();
		for &format in formats {
			let target = qw_target(format);
			let dir = self.dir.join(target.extension());
			if let Ok(version) = &compiler {
				sync_compiler_stamp(&dir, version)?;
			}
			for &name in programs() {
				let path = dir.join(format!("{name}-{:016x}.mshader", program_hash(name, lib_hash)));
				match fs::read(&path).ok().and_then(|bytes| from_file(&bytes, format).ok()) {
					Some(code) if !code.is_empty() => library.insert(name, format, code),
					_ => jobs.push((name, format, path)),
				}
			}
		}

		let total = programs().len() * formats.len();
		let cached = total - jobs.len();
		progress(ShaderProgress { done: cached, total, current: "", compiled: false });
		if jobs.is_empty() {
			return Ok(library);
		}
		if let Err(e) = compiler {
			return Err(format!("{} engine shaders are not compiled yet and {e}", jobs.len()));
		}

		let sources_dir = WorkDir::new()?;
		for (rel, text) in sources() {
			let path = sources_dir.0.join(rel);
			if let Some(parent) = path.parent() {
				fs::create_dir_all(parent).map_err(|e| format!("could not create '{}': {e}", parent.display()))?;
			}
			fs::write(&path, text).map_err(|e| format!("could not write '{}': {e}", path.display()))?;
		}

		let next = AtomicUsize::new(0);
		let done = AtomicUsize::new(cached);
		let results = Mutex::new(Vec::with_capacity(jobs.len()));
		let workers = std::thread::available_parallelism().map_or(4, |n| n.get()).min(jobs.len());
		std::thread::scope(|scope| {
			for _ in 0..workers {
				scope.spawn(|| {
					while let Some((name, format, path)) = jobs.get(next.fetch_add(1, Ordering::Relaxed)) {
						let result = compile_into(&sources_dir.0.join(format!("{name}.qw")), *format, path);
						let finished = done.fetch_add(1, Ordering::Relaxed) + 1;
						progress(ShaderProgress { done: finished, total, current: name, compiled: true });
						results.lock().unwrap_or_else(|e| e.into_inner()).push((*name, *format, result));
					}
				});
			}
		});

		let mut errors = Vec::new();
		for (name, format, result) in results.into_inner().unwrap_or_else(|e| e.into_inner()) {
			match result {
				Ok(code) => library.insert(name, format, code),
				Err(e) => errors.push(e),
			}
		}
		if errors.is_empty() {
			Ok(library)
		} else {
			errors.sort();
			Err(format!("{} engine shader(s) failed to compile:\n{}", errors.len(), errors.join("\n")))
		}
	}
}

pub(crate) fn qw_target(format: ShaderFormat) -> QwShaderTarget {
	match format {
		ShaderFormat::Spirv => QwShaderTarget::Spirv,
		ShaderFormat::Dxil => QwShaderTarget::Dxil,
	}
}

fn compile_into(source: &Path, format: ShaderFormat, path: &Path) -> Result<ShaderCode, String> {
	let code = qw::compile_shader(source, qw_target(format), None)?;
	write_atomic(path, &to_file(&code, format))?;
	if let (Some(dir), Some(stem)) = (path.parent(), path.file_name().and_then(|n| n.to_str())) {
		let prefix = stem.rsplit_once('-').map_or(stem, |(p, _)| p);
		for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
			let other = entry.file_name();
			let other = other.to_string_lossy();
			if other != stem && other.rsplit_once('-').is_some_and(|(p, _)| p == prefix) {
				let _ = fs::remove_file(entry.path());
			}
		}
	}
	Ok(code)
}

fn sync_compiler_stamp(dir: &Path, version: &str) -> Result<(), String> {
	let stamp = dir.join("compiler");
	if fs::read_to_string(&stamp).is_ok_and(|v| v == version) {
		return Ok(());
	}
	if dir.exists() {
		fs::remove_dir_all(dir).map_err(|e| format!("could not clear the shader cache '{}': {e}", dir.display()))?;
	}
	write_atomic(&stamp, version.as_bytes())
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
	if let Some(parent) = path.parent() {
		fs::create_dir_all(parent).map_err(|e| format!("could not create '{}': {e}", parent.display()))?;
	}
	let tmp = path.with_extension(format!("tmp{}", std::process::id()));
	fs::write(&tmp, bytes).map_err(|e| format!("could not write '{}': {e}", tmp.display()))?;
	fs::rename(&tmp, path).map_err(|e| format!("could not write '{}': {e}", path.display()))
}

fn lib_sources_hash() -> u64 {
	sources().iter().filter(|(rel, _)| rel.contains('/')).fold(FNV_OFFSET, |h, (rel, text)| fnv1a(fnv1a(h, rel.as_bytes()), text.as_bytes()))
}

fn program_hash(name: &str, lib_hash: u64) -> u64 {
	let rel = format!("{name}.qw");
	let text = sources().iter().find(|(r, _)| *r == rel).map_or("", |(_, t)| t);
	fnv1a(lib_hash, text.as_bytes())
}

const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;

fn fnv1a(mut hash: u64, bytes: &[u8]) -> u64 {
	for &b in bytes {
		hash ^= u64::from(b);
		hash = hash.wrapping_mul(0x0100_0000_01b3);
	}
	hash
}
