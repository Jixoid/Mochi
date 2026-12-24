// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::alloc::Layout;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;
use libloading::Library;
use mochi_except::*;


static REVISION_COUNTER: AtomicU64 = AtomicU64::new(1);

pub const SCRIPT_ABI_VERSION: u32 = 6;

type AbiVersionFn = unsafe extern "C" fn() -> u32;
type BindFn = unsafe extern "C" fn(usize);
type ScriptFn = unsafe extern "C" fn(*mut ScriptTable);
type FiniFn = unsafe extern "C" fn(*mut u8);
type HookFn = unsafe extern "C" fn(*mut u8, u64);
type TickFn = unsafe extern "C" fn(*mut u8, u64, f32);
type PairFn = unsafe extern "C" fn(*mut u8, u64, u64);


/// `Slot` in `mochi.qw`: the script fills in the functions, and its first state where `state` points.
#[repr(C)]
#[derive(Copy, Clone)]
struct ScriptTable {
	state: *mut u8,
	size: usize,
	align: usize,
	fini: Option<FiniFn>,
	start: Option<HookFn>,
	update: Option<TickFn>,
	fixed_update: Option<TickFn>,
	collision_enter: Option<PairFn>,
	collision_exit: Option<PairFn>,
	trigger_enter: Option<PairFn>,
	trigger_exit: Option<PairFn>,
	destroy: Option<HookFn>,
}

impl ScriptTable {
	/// The table of a script that makes no state, or its first one at `state`.
	unsafe fn of(script: ScriptFn, state: *mut u8) -> Self {
		let mut table = Self {
			state,
			size: 0,
			align: 0,
			fini: None,
			start: None,
			update: None,
			fixed_update: None,
			collision_enter: None,
			collision_exit: None,
			trigger_enter: None,
			trigger_exit: None,
			destroy: None,
		};
		unsafe { script(&mut table) };
		table
	}
}


pub struct ScriptModule {
	pub source_path: PathBuf,
	pub layout: Layout,
	temp_so_path: Option<PathBuf>,
	lib: Option<Library>,
	script: ScriptFn,
	table: ScriptTable,
}

// SAFETY: the table holds functions of the library and no state.
unsafe impl Send for ScriptModule {}
unsafe impl Sync for ScriptModule {}

impl Drop for ScriptModule {
	fn drop(&mut self) {
		self.lib = None;
		if let Some(temp) = self.temp_so_path.take() {
			let _ = fs::remove_file(temp);
		}
	}
}

impl ScriptModule {
	fn from_library(lib: Library, source_path: PathBuf, temp_so_path: Option<PathBuf>) -> Result<Self, String> {
		let name = source_path.display().to_string();

		let version = unsafe { lib.get::<AbiVersionFn>(b"mochi_abi_version").ok().map(|f| f()) };
		match version {
			Some(SCRIPT_ABI_VERSION) => {}
			Some(v) => {
				return Err(format!(
					"script '{name}' was built for script ABI v{v}, engine expects v{SCRIPT_ABI_VERSION}; recompile it"
				));
			}
			None => {
				return Err(format!(
					"script '{name}' does not export `mochi_abi_version`; it was not linked against the Mochi engine unit"
				));
			}
		}

		let bind =
			unsafe { lib.get::<BindFn>(b"mochi_bind") }.map_err(|_| format!("script '{name}' is missing required export `mochi_bind`"))?;
		unsafe { bind(&crate::engine_vmt::ENGINE_HOST as *const _ as usize) };

		let script = unsafe { lib.get::<ScriptFn>(b"mochi_script") }
			.map(|s| *s)
			.map_err(|_| format!("script '{name}' is missing required export `mochi_script`"))?;
		let table = unsafe { ScriptTable::of(script, std::ptr::null_mut()) };
		if table.start.is_none() {
			return Err(format!("`mochi_script` of script '{name}' does not call `slot.fill`"));
		}
		let (size, align) = (table.size, table.align);
		let layout = Layout::from_size_align(size, align)
			.map_err(|e| format!("script '{name}' reports an invalid layout (size {size}, align {align}): {e}"))?;

		mochi_log!("Loaded QW script '{name}' (state {size} bytes, align {align})");

		Ok(Self {
			source_path,
			layout,
			temp_so_path,
			lib: Some(lib),
			script,
			table,
		})
	}

	pub fn load_compiled_file(so_path: &Path) -> Result<Self, String> {
		let lib = unsafe { Library::new(so_path).map_err(|e| format!("Failed to load dynamic library {}: {e}", so_path.display()))? };
		Self::from_library(lib, so_path.to_path_buf(), None)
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
		// On failure no module owns the temp file, so remove it here.
		Self::from_library(lib, PathBuf::from(name), Some(temp_so.clone())).inspect_err(|_| {
			let _ = fs::remove_file(&temp_so);
		})
	}

	pub fn compile_and_load(source_path: &Path) -> Result<Self, String> {
		let cache_dir = find_project_root(source_path)
			.map(|r| r.join("target/qw_cache"))
			.unwrap_or_else(|| PathBuf::from("target/qw_cache"));
		fs::create_dir_all(&cache_dir).map_err(|e| format!("Failed to create cache dir {}: {e}", cache_dir.display()))?;

		let stem = source_path.file_stem().and_then(|s| s.to_str()).unwrap_or("script");
		let rev = REVISION_COUNTER.fetch_add(1, Ordering::SeqCst);
		let target_so = cache_dir.join(format!("{stem}_v{rev}.{}", std::env::consts::DLL_EXTENSION));

		compile_qw_script(source_path, &target_so)?;

		let lib = unsafe { Library::new(&target_so).map_err(|e| format!("Failed to load dynamic library {}: {e}", target_so.display()))? };
		Self::from_library(lib, source_path.to_path_buf(), None)
	}

	/// Makes the first state of an instance at `this`.
	pub(crate) unsafe fn init(&self, this: *mut u8) {
		unsafe { ScriptTable::of(self.script, this) };
	}

	pub(crate) unsafe fn call_fini(&self, this: *mut u8) {
		if let Some(f) = self.table.fini {
			unsafe { f(this) }
		}
	}

	pub(crate) unsafe fn call_start(&self, this: *mut u8, entity: u64) {
		if let Some(f) = self.table.start {
			unsafe { f(this, entity) }
		}
	}

	pub(crate) unsafe fn call_destroy(&self, this: *mut u8, entity: u64) {
		if let Some(f) = self.table.destroy {
			unsafe { f(this, entity) }
		}
	}

	pub(crate) unsafe fn call_update(&self, this: *mut u8, entity: u64, dt: f32) {
		if let Some(f) = self.table.update {
			unsafe { f(this, entity, dt) }
		}
	}

	pub(crate) unsafe fn call_fixed_update(&self, this: *mut u8, entity: u64, dt: f32) {
		if let Some(f) = self.table.fixed_update {
			unsafe { f(this, entity, dt) }
		}
	}

	pub(crate) unsafe fn call_contact(&self, this: *mut u8, entity: u64, other: u64, kind: ContactKind) {
		let f = match kind {
			ContactKind::CollisionEnter => self.table.collision_enter,
			ContactKind::CollisionExit => self.table.collision_exit,
			ContactKind::TriggerEnter => self.table.trigger_enter,
			ContactKind::TriggerExit => self.table.trigger_exit,
		};
		if let Some(f) = f {
			unsafe { f(this, entity, other) }
		}
	}
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum ContactKind {
	CollisionEnter,
	CollisionExit,
	TriggerEnter,
	TriggerExit,
}

static DEFAULT_MOCHI_QW: &str = include_str!("mochi.qw");

/// Changes whenever compiled scripts stop fitting this engine: a new script ABI or a changed `mochi.qw`. Build tools
/// store it next to compiled scripts and rebuild them all when it differs.
pub fn engine_unit_stamp() -> String {
	let hash = DEFAULT_MOCHI_QW
		.bytes()
		.fold(0xcbf2_9ce4_8422_2325_u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3));
	format!("abi {SCRIPT_ABI_VERSION} mochi.qw {hash:016x}\n")
}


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
			let compiled = qwu_meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
			src_meta.modified().unwrap_or(SystemTime::UNIX_EPOCH) > compiled || mochi_files::qw::changed().is_some_and(|t| t > compiled)
		} else {
			true
		}
	};

	if needs_compile {
		fs::create_dir_all(&dep_dir).map_err(|e| format!("Failed to create {}: {e}", dep_dir.display()))?;

		let mut cmd = Command::new("qw");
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
		let output = cmd.output().map_err(|e| format!("Failed to execute qw: {e}. Is qw in PATH?"))?;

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

	let mut cmd = Command::new("qw");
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
	let output = cmd.output().map_err(|e| format!("Failed to execute qw: {e}. Is qw in PATH?"))?;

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

	let obj_dir = output_so_path.parent().unwrap_or_else(|| Path::new(".")).join(format!(
		".qw_obj_{}",
		source_path.file_stem().and_then(|s| s.to_str()).unwrap_or("script")
	));
	fs::create_dir_all(&obj_dir).map_err(|e| format!("Failed to create {}: {e}", obj_dir.display()))?;

	let compile_out = Command::new("qw")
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
		.map_err(|e| format!("Failed to execute qw: {e}. Is qw in PATH?"))?;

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
	let runtime_name = runtime_so.file_name().and_then(|n| n.to_str()).unwrap_or("libmochi_runtime.so");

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
