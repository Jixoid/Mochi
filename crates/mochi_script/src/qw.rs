// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with QW. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;
use libloading::Library;
use mochi_except::*;


static REVISION_COUNTER: AtomicU64 = AtomicU64::new(1);

type OnStartFn = unsafe extern "C" fn(u64);
type OnUpdateFn = unsafe extern "C" fn(u64, f32);
type OnFixedUpdateFn = unsafe extern "C" fn(u64, f32);
type OnCollisionFn = unsafe extern "C" fn(u64, u64);

pub struct LoadedQwScript {
	pub source_path: PathBuf,
	pub last_mtime: SystemTime,
	watch_source: bool,
	temp_so_path: Option<PathBuf>,
	_lib: Option<Library>,
	on_start: Option<OnStartFn>,
	on_update: Option<OnUpdateFn>,
	on_fixed_update: Option<OnFixedUpdateFn>,
	on_collision: Option<OnCollisionFn>,
	on_trigger_enter: Option<OnCollisionFn>,
}

impl Drop for LoadedQwScript {
	fn drop(&mut self) {
		self._lib = None;
		if let Some(temp) = self.temp_so_path.take() {
			let _ = fs::remove_file(temp);
		}
	}
}

impl LoadedQwScript {
	pub fn empty(source_path: &Path) -> Self {
		Self {
			source_path: source_path.to_path_buf(),
			last_mtime: SystemTime::UNIX_EPOCH,
			watch_source: false,
			temp_so_path: None,
			_lib: None,
			on_start: None,
			on_update: None,
			on_fixed_update: None,
			on_collision: None,
			on_trigger_enter: None,
		}
	}

	pub fn load_compiled_file(so_path: &Path) -> Result<Self, String> {
		let lib = unsafe { Library::new(so_path).map_err(|e| format!("Failed to load dynamic library {}: {e}", so_path.display()))? };
		let on_start = unsafe { lib.get::<OnStartFn>(b"on_start").ok().map(|s| *s) };
		let on_update = unsafe { lib.get::<OnUpdateFn>(b"on_update").ok().map(|s| *s) };
		let on_fixed_update = unsafe { lib.get::<OnFixedUpdateFn>(b"on_fixed_update").ok().map(|s| *s) };
		let on_collision = unsafe { lib.get::<OnCollisionFn>(b"on_collision").ok().map(|s| *s) };
		let on_trigger_enter = unsafe { lib.get::<OnCollisionFn>(b"on_trigger_enter").ok().map(|s| *s) };

		mochi_log!(
			"Loaded precompiled QW script '{}' (on_start: {}, on_update: {}, on_fixed_update: {})",
			so_path.display(),
			on_start.is_some(),
			on_update.is_some(),
			on_fixed_update.is_some()
		);

		Ok(Self {
			source_path: so_path.to_path_buf(),
			last_mtime: SystemTime::UNIX_EPOCH,
			watch_source: false,
			temp_so_path: None,
			_lib: Some(lib),
			on_start,
			on_update,
			on_fixed_update,
			on_collision,
			on_trigger_enter,
		})
	}

	pub fn load_compiled_bytes(name: &str, bytes: &[u8]) -> Result<Self, String> {
		let cache_dir = std::env::temp_dir().join("mochi_scripts");
		fs::create_dir_all(&cache_dir).map_err(|e| format!("Failed to create script temp dir {}: {e}", cache_dir.display()))?;

		let stem = Path::new(name).file_stem().and_then(|s| s.to_str()).unwrap_or("script");
		let rev = REVISION_COUNTER.fetch_add(1, Ordering::SeqCst);
		let pid = std::process::id();
		let temp_so = cache_dir.join(format!("{stem}_{pid}_v{rev}.{}", std::env::consts::DLL_EXTENSION));

		fs::write(&temp_so, bytes).map_err(|e| format!("Failed to write temp script {}: {e}", temp_so.display()))?;

		let lib = match unsafe { Library::new(&temp_so) } {
			Ok(lib) => lib,
			Err(e) => {
				let _ = fs::remove_file(&temp_so);
				return Err(format!("Failed to load dynamic library {}: {e}", temp_so.display()));
			}
		};

		let on_start = unsafe { lib.get::<OnStartFn>(b"on_start").ok().map(|s| *s) };
		let on_update = unsafe { lib.get::<OnUpdateFn>(b"on_update").ok().map(|s| *s) };
		let on_fixed_update = unsafe { lib.get::<OnFixedUpdateFn>(b"on_fixed_update").ok().map(|s| *s) };
		let on_collision = unsafe { lib.get::<OnCollisionFn>(b"on_collision").ok().map(|s| *s) };
		let on_trigger_enter = unsafe { lib.get::<OnCollisionFn>(b"on_trigger_enter").ok().map(|s| *s) };

		mochi_log!(
			"Loaded packed QW script '{name}' (on_start: {}, on_update: {}, on_fixed_update: {})",
			on_start.is_some(),
			on_update.is_some(),
			on_fixed_update.is_some()
		);

		Ok(Self {
			source_path: PathBuf::from(name),
			last_mtime: SystemTime::UNIX_EPOCH,
			watch_source: false,
			temp_so_path: Some(temp_so),
			_lib: Some(lib),
			on_start,
			on_update,
			on_fixed_update,
			on_collision,
			on_trigger_enter,
		})
	}

	pub fn load(source_path: &Path) -> Result<Self, String> {
		let metadata = fs::metadata(source_path).map_err(|e| format!("Failed to read metadata for {}: {e}", source_path.display()))?;
		let mtime = metadata
			.modified()
			.map_err(|e| format!("Failed to get mtime for {}: {e}", source_path.display()))?;

		let cache_dir = find_project_root(source_path)
			.map(|r| r.join("target/qw_cache"))
			.unwrap_or_else(|| PathBuf::from("target/qw_cache"));
		fs::create_dir_all(&cache_dir).map_err(|e| format!("Failed to create cache dir {}: {e}", cache_dir.display()))?;

		let stem = source_path.file_stem().and_then(|s| s.to_str()).unwrap_or("script");
		let rev = REVISION_COUNTER.fetch_add(1, Ordering::SeqCst);
		let target_so = cache_dir.join(format!("{stem}_v{rev}.{}", std::env::consts::DLL_EXTENSION));

		compile_qw_script(source_path, &target_so)?;

		let lib = unsafe { Library::new(&target_so).map_err(|e| format!("Failed to load dynamic library {}: {e}", target_so.display()))? };

		let on_start = unsafe { lib.get::<OnStartFn>(b"on_start").ok().map(|s| *s) };

		let on_update = unsafe { lib.get::<OnUpdateFn>(b"on_update").ok().map(|s| *s) };
		let on_fixed_update = unsafe { lib.get::<OnFixedUpdateFn>(b"on_fixed_update").ok().map(|s| *s) };
		let on_collision = unsafe { lib.get::<OnCollisionFn>(b"on_collision").ok().map(|s| *s) };
		let on_trigger_enter = unsafe { lib.get::<OnCollisionFn>(b"on_trigger_enter").ok().map(|s| *s) };

		mochi_log!(
			"Loaded QW script '{}' (on_start: {}, on_update: {}, on_fixed_update: {})",
			source_path.display(),
			on_start.is_some(),
			on_update.is_some(),
			on_fixed_update.is_some()
		);

		Ok(Self {
			source_path: source_path.to_path_buf(),
			last_mtime: mtime,
			watch_source: true,
			temp_so_path: None,
			_lib: Some(lib),
			on_start,
			on_update,
			on_fixed_update,
			on_collision,
			on_trigger_enter,
		})
	}

	pub fn reload_if_changed(&mut self) -> Result<bool, String> {
		if !self.watch_source {
			return Ok(false);
		}
		let metadata = match fs::metadata(&self.source_path) {
			Ok(m) => m,
			Err(e) => return Err(format!("Failed to read metadata: {e}")),
		};

		let current_mtime = match metadata.modified() {
			Ok(t) => t,
			Err(e) => return Err(format!("Failed to get mtime: {e}")),
		};

		if current_mtime <= self.last_mtime {
			return Ok(false);
		}

		mochi_log!("Detected change in '{}', recompiling...", self.source_path.display());
		let reloaded = Self::load(&self.source_path)?;
		*self = reloaded;
		Ok(true)
	}

	pub fn call_start(&self, entity_id: u64) {
		if let Some(on_start) = self.on_start {
			unsafe {
				on_start(entity_id);
			}
		}
	}

	pub fn call_update(&self, entity_id: u64, dt: f32) {
		if let Some(on_update) = self.on_update {
			unsafe {
				on_update(entity_id, dt);
			}
		}
	}

	pub fn call_fixed_update(&self, entity_id: u64, dt: f32) {
		if let Some(on_fixed_update) = self.on_fixed_update {
			unsafe {
				on_fixed_update(entity_id, dt);
			}
		}
	}

	pub fn call_collision(&self, entity_id: u64, other_id: u64) {
		if let Some(on_collision) = self.on_collision {
			unsafe {
				on_collision(entity_id, other_id);
			}
		}
	}

	pub fn call_trigger_enter(&self, entity_id: u64, other_id: u64) {
		if let Some(on_trigger_enter) = self.on_trigger_enter {
			unsafe {
				on_trigger_enter(entity_id, other_id);
			}
		}
	}

	pub fn has_update(&self) -> bool {
		self.on_update.is_some()
	}

	pub fn has_fixed_update(&self) -> bool {
		self.on_fixed_update.is_some()
	}
}

static DEFAULT_MOCHI_QW: &str = include_str!("mochi.qw");


pub fn ensure_engine_unit() -> Result<PathBuf, String> {
	ensure_engine_unit_for_target(None)
}

pub fn ensure_engine_unit_for_target(target: Option<&str>) -> Result<PathBuf, String> {
	let dep_dir = match target {
		Some(t) => PathBuf::from(format!("target/qw_cache/mochi_{t}")),
		None => PathBuf::from("target/qw_cache/mochi"),
	};
	let qwu_file = dep_dir.join("out.qwu");
	let obj_file = dep_dir.join("out.o");

	let source_path = if Path::new("crates/mochi_script/src/mochi.qw").exists() {
		PathBuf::from("crates/mochi_script/src/mochi.qw")
	} else if Path::new("src/script/mochi.qw").exists() {
		PathBuf::from("src/script/mochi.qw")
	} else {
		fs::create_dir_all(&dep_dir).map_err(|e| format!("Failed to create {}: {e}", dep_dir.display()))?;
		let fallback = dep_dir.join("mochi.qw");
		if fs::read_to_string(&fallback).ok().as_deref() != Some(DEFAULT_MOCHI_QW) {
			fs::write(&fallback, DEFAULT_MOCHI_QW).map_err(|e| format!("Failed to write fallback mochi.qw: {e}"))?;
		}
		fallback
	};

	let needs_compile = !qwu_file.exists() || !obj_file.exists() || {
		if let (Ok(src_meta), Ok(qwu_meta)) = (fs::metadata(&source_path), fs::metadata(&qwu_file)) {
			src_meta.modified().unwrap_or(SystemTime::UNIX_EPOCH) > qwu_meta.modified().unwrap_or(SystemTime::UNIX_EPOCH)
		} else {
			true
		}
	};

	if needs_compile {
		fs::create_dir_all(&dep_dir).map_err(|e| format!("Failed to create {}: {e}", dep_dir.display()))?;

		let mut cmd = Command::new("qw.debug");
		cmd
			.arg("compile")
			.arg("--path")
			.arg(&source_path)
			.arg("--outdir")
			.arg(&dep_dir)
			.arg("--link")
			.arg("shared");
		if let Some(t) = target {
			cmd.arg("--target").arg(t);
		}
		let output = cmd
			.output()
			.map_err(|e| format!("Failed to execute qw.debug: {e}. Is qw.debug in PATH?"))?;

		if !output.status.success() {
			let stderr = String::from_utf8_lossy(&output.stderr);
			let stdout = String::from_utf8_lossy(&output.stdout);
			return Err(format!("Failed to compile engine mochi unit:\n{stderr}\n{stdout}"));
		}
	}

	let canonical = fs::canonicalize(&dep_dir).unwrap_or(dep_dir);
	Ok(canonical)
}

pub fn compile_qw_script(source_path: &Path, output_so_path: &Path) -> Result<(), String> {
	compile_qw_script_for_target(source_path, output_so_path, None)
}

pub fn compile_qw_script_for_target(source_path: &Path, output_so_path: &Path, target: Option<&str>) -> Result<(), String> {
	let mochi_dep_dir = ensure_engine_unit_for_target(target)?;

	let mut cmd = Command::new("qw.debug");
	cmd
		.arg("compile")
		.arg("--path")
		.arg(source_path)
		.arg("--dep")
		.arg(format!("mochi={}", mochi_dep_dir.display()))
		.arg("-o")
		.arg(output_so_path)
		.arg("--link")
		.arg("shared");
	if let Some(t) = target {
		cmd.arg("--target").arg(t);
	}
	let output = cmd
		.output()
		.map_err(|e| format!("Failed to execute qw.debug: {e}. Is qw.debug in PATH?"))?;

	if !output.status.success() {
		let stderr = String::from_utf8_lossy(&output.stderr);
		let stdout = String::from_utf8_lossy(&output.stdout);
		return Err(format!("QW compilation failed for {}:\n{stderr}\n{stdout}", source_path.display()));
	}

	if !output_so_path.exists() {
		return Err(format!("QW compilation finished but {} was not created", output_so_path.display()));
	}

	Ok(())
}

/// Compiles a `.qw` script to an Android shared library linked against `libmochi_runtime.so`
/// via NDK `ld.lld` so Android's Bionic linker resolves `mochi_*` symbols via `DT_NEEDED`.
pub fn compile_qw_script_for_android(
	source_path: &Path,
	output_so_path: &Path,
	target: &str,
	ld_lld: &Path,
	runtime_so: &Path,
	soname: &str,
) -> Result<(), String> {
	let mochi_dep_dir = ensure_engine_unit_for_target(Some(target))?;
	let mochi_obj = mochi_dep_dir.join("out.o");

	let obj_dir = output_so_path
		.parent()
		.unwrap_or_else(|| Path::new("."))
		.join(format!(
			".qw_obj_{}",
			source_path.file_stem().and_then(|s| s.to_str()).unwrap_or("script")
		));
	fs::create_dir_all(&obj_dir).map_err(|e| format!("Failed to create {}: {e}", obj_dir.display()))?;

	let compile_out = Command::new("qw.debug")
		.arg("compile")
		.arg("--path")
		.arg(source_path)
		.arg("--dep")
		.arg(format!("mochi={}", mochi_dep_dir.display()))
		.arg("--outdir")
		.arg(&obj_dir)
		.arg("--link")
		.arg("shared")
		.arg("--no-link")
		.arg("--target")
		.arg(target)
		.output()
		.map_err(|e| format!("Failed to execute qw.debug: {e}. Is qw.debug in PATH?"))?;

	if !compile_out.status.success() {
		let stderr = String::from_utf8_lossy(&compile_out.stderr);
		let stdout = String::from_utf8_lossy(&compile_out.stdout);
		let _ = fs::remove_dir_all(&obj_dir);
		return Err(format!("QW compilation failed for {}:\n{stderr}\n{stdout}", source_path.display()));
	}

	let script_obj = obj_dir.join("out.o");
	let runtime_dir = runtime_so
		.parent()
		.ok_or_else(|| format!("Invalid runtime_so path: {}", runtime_so.display()))?;
	let runtime_name = runtime_so
		.file_name()
		.and_then(|n| n.to_str())
		.unwrap_or("libmochi_runtime.so");

	let link_out = Command::new(ld_lld)
		.arg("-shared")
		.args(["-z", "max-page-size=16384"])
		.arg("--allow-shlib-undefined")
		.arg("--no-as-needed")
		.arg("-soname")
		.arg(soname)
		.arg("-L")
		.arg(runtime_dir)
		.arg(format!("-l:{runtime_name}"))
		.arg("-o")
		.arg(output_so_path)
		.arg(&script_obj)
		.arg(&mochi_obj)
		.output()
		.map_err(|e| format!("Failed to execute {}: {e}", ld_lld.display()))?;

	let _ = fs::remove_dir_all(&obj_dir);

	if !link_out.status.success() {
		let stderr = String::from_utf8_lossy(&link_out.stderr);
		let stdout = String::from_utf8_lossy(&link_out.stdout);
		return Err(format!("NDK ld.lld failed for {}:\n{stderr}\n{stdout}", source_path.display()));
	}

	if !output_so_path.exists() {
		return Err(format!("NDK ld.lld finished but {} was not created", output_so_path.display()));
	}

	Ok(())
}

fn find_project_root(start: &Path) -> Option<PathBuf> {
	let mut current = if start.is_file() { start.parent() } else { Some(start) };
	while let Some(dir) = current {
		if dir.join("mochi.ron").exists() {
			return Some(dir.to_path_buf());
		}
		current = dir.parent();
	}
	None
}
