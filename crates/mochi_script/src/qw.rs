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
use libloading::Library;
use mochi_except::*;
use mochi_project::UserDirs;


static REVISION_COUNTER: AtomicU64 = AtomicU64::new(1);

pub const SCRIPT_ABI_VERSION: u32 = 8;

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
		let cache_dir = find_project_root(source_path).map_or_else(units_dir, |r| r.join("target/qw_cache"));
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
	format!("abi {SCRIPT_ABI_VERSION} O2 mochi.qw {:016x}\n", source_hash())
}

fn source_hash() -> u64 {
	DEFAULT_MOCHI_QW
		.bytes()
		.fold(0xcbf2_9ce4_8422_2325_u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3))
}


/// A compiled crate that scripts are linked with, in its folder.
struct Unit {
	name: &'static str,
	dir: PathBuf,
}

impl Unit {
	/// Compiles the crate `name` at `source` with `deps` unless its files are newer than the source and the compiler.
	fn ensure(name: &'static str, source: &Path, deps: &[&Self], target: Option<&str>) -> Result<Self, String> {
		let dir = match target {
			Some(t) => units_dir().join(format!("{name}_{t}")),
			None => units_dir().join(name),
		};
		let modified = |path: &Path| fs::metadata(path).and_then(|m| m.modified()).ok();
		let compiled = modified(&dir.join("out.qwu")).min(modified(&dir.join("out.o")));
		let is_current = compiled.is_some_and(|at| {
			modified(source).is_some_and(|t| t <= at) && mochi_files::qw::changed().is_none_or(|t| t <= at)
		});
		if !is_current {
			fs::create_dir_all(&dir).map_err(|e| format!("Failed to create {}: {e}", dir.display()))?;
			let mut cmd = compiler(source, target);
			cmd.arg("--krate-name").arg(name).arg("--outdir").arg(&dir);
			for dep in deps {
				cmd.arg("--dep").arg(dep.arg());
			}
			run_qw(cmd, &format!("failed to compile `{name}` for scripts")).inspect_err(|_| {
				// Written before the link, and the next run would take them for a finished unit.
				let _ = fs::remove_file(dir.join("out.qwu"));
			})?;
		}
		Ok(Self { name, dir })
	}

	fn arg(&self) -> String {
		format!("{}={}", self.name, self.dir.display())
	}
}

/// What a script is compiled with: the engine's `mochi`, and QW's `std` with the `sys` it needs if the script uses it.
struct ScriptUnits {
	mochi: Unit,
	std: Option<[Unit; 2]>,
}

impl ScriptUnits {
	fn of(script: &Path, target: Option<&str>) -> Result<Self, String> {
		let dir = units_dir();
		fs::create_dir_all(&dir).map_err(|e| format!("Failed to create {}: {e}", dir.display()))?;
		// Scripts are compiled side by side, also by several programs, and the first one makes what all need.
		let lock = fs::File::create(dir.join("lock")).map_err(|e| format!("Failed to create a lock in {}: {e}", dir.display()))?;
		lock.lock().map_err(|e| format!("Failed to lock {}: {e}", dir.display()))?;
		let mochi = Unit::ensure("mochi", &engine_source()?, &[], target)?;
		let text = fs::read_to_string(script).map_err(|e| format!("could not read {}: {e}", script.display()))?;
		if !text.contains("std::") {
			return Ok(Self { mochi, std: None });
		}
		let source = |name| {
			let dir = mochi_files::qw::library_dir(name).ok_or_else(|| format!("the `{name}` library of QW was not found"))?;
			Ok::<_, String>(dir.join("src/lib.qw"))
		};
		let sys = Unit::ensure("sys", &source("sys")?, &[], target)?;
		let std = Unit::ensure("std", &source("std")?, &[&sys], target)?;
		Ok(Self { mochi, std: Some([std, sys]) })
	}

	fn add_to(&self, cmd: &mut Command) {
		cmd.arg("--dep").arg(self.mochi.arg());
		if let Some([std, sys]) = &self.std {
			cmd.arg("--dep").arg(std.arg()).arg("--indirect-dep").arg(sys.arg());
		}
	}

	/// QW's `core`, which a link without QW has to add: QW leaves it next to each library that it links.
	fn core_object(&self) -> PathBuf {
		self.mochi.dir.join("core/out.o")
	}

	fn objects(&self) -> impl Iterator<Item = PathBuf> + '_ {
		[&self.mochi].into_iter().chain(self.std.iter().flatten()).map(|unit| unit.dir.join("out.o"))
	}
}

/// What the processor cannot do itself, such as 128-bit division, for a link without QW.
fn builtins(target: &str) -> Option<PathBuf> {
	let file = mochi_files::qw::library_dir("rtl")?.join(target).join("obj/libclang_rt.builtins.a");
	file.is_file().then_some(file)
}

/// Where the crates of this version of the engine are compiled for all projects of the user.
fn units_dir() -> PathBuf {
	let cache = UserDirs::for_app("Mochi").map_or_else(|| std::env::temp_dir().join("mochi"), |dirs| dirs.cache().to_path_buf());
	cache.join("scripts").join(format!("{:016x}", source_hash()))
}

fn engine_source() -> Result<PathBuf, String> {
	let file = units_dir().join("mochi.qw");
	if fs::read_to_string(&file).ok().as_deref() != Some(DEFAULT_MOCHI_QW) {
		fs::write(&file, DEFAULT_MOCHI_QW).map_err(|e| format!("Failed to write {}: {e}", file.display()))?;
	}
	Ok(file)
}

/// The folder with the source of the `mochi` crate, for tools that read scripts, such as a language server.
pub fn library_dir() -> Result<PathBuf, String> {
	let dir = units_dir().join("source/mochi");
	let file = dir.join("src/lib.qw");
	if fs::read_to_string(&file).ok().as_deref() != Some(DEFAULT_MOCHI_QW) {
		let write = fs::create_dir_all(dir.join("src")).and_then(|()| fs::write(&file, DEFAULT_MOCHI_QW));
		write.map_err(|e| format!("Failed to write {}: {e}", file.display()))?;
	}
	Ok(dir)
}

fn compiler(source: &Path, target: Option<&str>) -> Command {
	let mut cmd = mochi_files::qw::command();
	cmd.arg("compile").arg("--path").arg(source).args(["--link", "shared", "-O2"]);
	if let Some(target) = target {
		cmd.arg("--target").arg(target);
	}
	cmd
}

fn run_qw(mut cmd: Command, failure: &str) -> Result<(), String> {
	let output = cmd.output().map_err(|e| format!("Failed to execute qw: {e}. Is qw in PATH?"))?;
	if output.status.success() {
		return Ok(());
	}
	let (stderr, stdout) = (String::from_utf8_lossy(&output.stderr), String::from_utf8_lossy(&output.stdout));
	Err(format!("{failure}:\n{stderr}\n{stdout}"))
}

pub fn compile_qw_script(source_path: &Path, output_so_path: &Path) -> Result<(), String> {
	compile_qw_script_for_target(source_path, output_so_path, None)
}

pub fn compile_qw_script_for_target(source_path: &Path, output_so_path: &Path, target: Option<&str>) -> Result<(), String> {
	let mut cmd = compiler(source_path, target);
	ScriptUnits::of(source_path, target)?.add_to(&mut cmd);
	cmd.arg("-o").arg(output_so_path);
	run_qw(cmd, &format!("QW compilation failed for {}", source_path.display()))?;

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
	let units = ScriptUnits::of(source_path, Some(target))?;

	let obj_dir = output_so_path.parent().unwrap_or_else(|| Path::new(".")).join(format!(
		".qw_obj_{}",
		source_path.file_stem().and_then(|s| s.to_str()).unwrap_or("script")
	));
	fs::create_dir_all(&obj_dir).map_err(|e| format!("Failed to create {}: {e}", obj_dir.display()))?;

	let mut cmd = compiler(source_path, Some(target));
	units.add_to(&mut cmd);
	cmd.arg("--no-link").arg("--outdir").arg(&obj_dir);
	if let Err(e) = run_qw(cmd, &format!("QW compilation failed for {}", source_path.display())) {
		let _ = fs::remove_dir_all(&obj_dir);
		return Err(e);
	}

	let script_obj = obj_dir.join("out.o");
	let runtime_dir = runtime_so
		.parent()
		.ok_or_else(|| format!("Invalid runtime_so path: {}", runtime_so.display()))?;
	let runtime_name = runtime_so.file_name().and_then(|n| n.to_str()).unwrap_or("libmochi_runtime.so");

	let emulation = if target.starts_with("x86_64") { "elf_x86_64" } else { "aarch64linux" };
	let link_out = Command::new(ld_lld)
		.args(["-m", emulation, "-shared"])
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
		.args(units.objects())
		.arg(units.core_object())
		.args(builtins(target))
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
