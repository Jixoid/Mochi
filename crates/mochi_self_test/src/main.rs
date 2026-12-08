// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::Instant;

use owo_colors::OwoColorize;


const TOTAL_STEPS: usize = 9;

pub fn main() -> ExitCode {
	match self_test() {
		Err(()) => ExitCode::FAILURE,
		Ok(()) => ExitCode::SUCCESS,
	}
}

fn self_test() -> Result<(), ()> {
	let total_start = Instant::now();

	run_step(1, "Clippy (workspace, default features)", || {
		cargo_cmd(&["clippy", "--workspace", "--all-targets", "--", "-D", "warnings"], &[])
	})?;

	run_step(2, "Clippy (workspace, --all-features)", || {
		cargo_cmd(
			&["clippy", "--workspace", "--all-targets", "--all-features", "--", "-D", "warnings"],
			&[],
		)
	})?;

	run_step(3, "Tests (workspace, default features)", || {
		cargo_cmd(&["test", "--workspace"], &[])
	})?;

	run_step(4, "Tests (workspace, --all-features)", || {
		cargo_cmd(&["test", "--workspace", "--all-features"], &[])
	})?;

	run_step(5, "Android (arm64-v8a: mochi_studio, mochi_runtime)", check_android)?;

	run_step(
		6,
		"Windows (x86_64-pc-windows-msvc: mochi_cli, mochi_studio, mochi_runtime)",
		check_windows,
	)?;

	run_step(7, "Cargo Deny (licenses & bans)", || {
		cargo_cmd(&["deny", "check", "--hide-inclusion-graph"], &[])
	})?;

	run_step(8, "Cargo Audit (security advisories)", || cargo_cmd(&["audit"], &[]))?;

	run_step(9, "Shader-SPIR-V Sync (res/shaders/)", check_shaders)?;


	let elapsed = total_start.elapsed().as_secs_f64();
	println!("\n{:>12} all {TOTAL_STEPS} stages in {:.2}s!", "Passed".green().bold(), elapsed);

	Ok(())
}

fn run_step(idx: usize, label: &str, f: impl FnOnce() -> Result<(), ()>) -> Result<(), ()> {
	println!("\n{} {}", format!("[{idx}/{TOTAL_STEPS}]").cyan().bold(), label.bold());
	let start = Instant::now();
	match f() {
		Ok(()) => {
			println!("{:>12} {} ({:.2}s)", "OK".green().bold(), label, start.elapsed().as_secs_f64());
			Ok(())
		}
		Err(()) => {
			eprintln!("{:>12} {} ({:.2}s)", "FAILED".red().bold(), label, start.elapsed().as_secs_f64());
			Err(())
		}
	}
}

fn cargo_cmd(args: &[&str], envs: &[(&str, String)]) -> Result<(), ()> {
	let cargo = env::var("CARGO").unwrap_or_else(|_| "cargo".to_owned());
	let mut cmd = Command::new(cargo);
	cmd.args(args);
	for (k, v) in envs {
		cmd.env(k, v);
	}

	let status = cmd.status().map_err(|e| {
		eprintln!("failed to execute cargo {args:?}: {e}");
	})?;

	if !status.success() {
		eprintln!("command failed ({status}): cargo {}", args.join(" "));
		return Err(());
	}

	Ok(())
}

fn check_android() -> Result<(), ()> {
	if !has_rustup_target("aarch64-linux-android") {
		println!(
			"{:>12} rustup target `aarch64-linux-android` not installed",
			"Skipped".yellow().bold()
		);
		return Ok(());
	}

	let cargo = env::var("CARGO").unwrap_or_else(|_| "cargo".to_owned());
	let has_ndk_subcmd = Command::new(&cargo)
		.args(["ndk", "--version"])
		.output()
		.is_ok_and(|o| o.status.success());
	if !has_ndk_subcmd {
		println!("{:>12} `cargo-ndk` not found in PATH", "Skipped".yellow().bold());
		return Ok(());
	}

	let Some((sdk_home, ndk_home, android_jar)) = detect_android_env() else {
		println!(
			"{:>12} Android SDK/NDK not found (set ANDROID_HOME / ANDROID_NDK_HOME)",
			"Skipped".yellow().bold()
		);
		return Ok(());
	};

	let envs = [
		("ANDROID_HOME", sdk_home.to_string_lossy().into_owned()),
		("ANDROID_SDK_ROOT", sdk_home.to_string_lossy().into_owned()),
		("ANDROID_NDK_HOME", ndk_home.to_string_lossy().into_owned()),
		("ANDROID_NDK_ROOT", ndk_home.to_string_lossy().into_owned()),
		("ANDROID_JAR", android_jar.to_string_lossy().into_owned()),
	];

	cargo_cmd(
		&[
			"ndk",
			"-t",
			"arm64-v8a",
			"-P",
			"29",
			"check",
			"-p",
			"mochi_studio",
			"-p",
			"mochi_runtime",
			"--lib",
		],
		&envs,
	)
}

fn check_windows() -> Result<(), ()> {
	if !has_rustup_target("x86_64-pc-windows-msvc") {
		println!(
			"{:>12} rustup target `x86_64-pc-windows-msvc` not installed",
			"Skipped".yellow().bold()
		);
		return Ok(());
	}

	if cfg!(target_os = "windows") {
		cargo_cmd(
			&[
				"check",
				"--target",
				"x86_64-pc-windows-msvc",
				"-p",
				"mochi_cli",
				"-p",
				"mochi_studio",
				"-p",
				"mochi_runtime",
			],
			&[],
		)
	} else {
		cargo_cmd(
			&[
				"check",
				"--target",
				"x86_64-pc-windows-msvc",
				"--no-default-features",
				"-p",
				"mochi_cli",
				"-p",
				"mochi_studio",
				"-p",
				"mochi_runtime",
			],
			&[],
		)
	}
}

fn has_rustup_target(target: &str) -> bool {
	let Ok(out) = Command::new("rustup").args(["target", "list", "--installed"]).output() else {
		return false;
	};
	if !out.status.success() {
		return false;
	}
	String::from_utf8_lossy(&out.stdout).lines().any(|line| line.trim() == target)
}

fn detect_android_env() -> Option<(PathBuf, PathBuf, PathBuf)> {
	let home = env::var_os("ANDROID_HOME")
		.or_else(|| env::var_os("ANDROID_SDK_ROOT"))
		.map(PathBuf::from)
		.or_else(|| env::var_os("HOME").map(|h| PathBuf::from(h).join("Android/Sdk")))?;
	if !home.is_dir() {
		return None;
	}

	let ndk = env::var_os("ANDROID_NDK_HOME")
		.map(PathBuf::from)
		.or_else(|| latest_subdir(&home.join("ndk")))?;
	if !ndk.is_dir() {
		return None;
	}

	let jar = env::var_os("ANDROID_JAR")
		.map(PathBuf::from)
		.or_else(|| latest_android_platform_jar(&home.join("platforms")))?;
	if !jar.is_file() {
		return None;
	}

	Some((home, ndk, jar))
}

fn latest_subdir(parent: &Path) -> Option<PathBuf> {
	let mut dirs: Vec<PathBuf> = fs::read_dir(parent)
		.ok()?
		.flatten()
		.map(|e| e.path())
		.filter(|p| p.is_dir())
		.collect();
	dirs.sort();
	dirs.pop()
}

fn latest_android_platform_jar(platforms_dir: &Path) -> Option<PathBuf> {
	let mut best: Option<(u32, PathBuf)> = None;
	for entry in fs::read_dir(platforms_dir).ok()?.flatten() {
		let path = entry.path();
		if let Some(name) = path.file_name().and_then(|n| n.to_str())
			&& let Some(num_str) = name.strip_prefix("android-")
			&& let Ok(api) = num_str.parse::<u32>()
			&& best.as_ref().is_none_or(|(b, _)| api > *b)
		{
			best = Some((api, path.join("android.jar")));
		}
	}
	best.map(|(_, jar)| jar)
}

fn check_shaders() -> Result<(), ()> {
	let shader_dir = Path::new("res/shaders");
	if !shader_dir.is_dir() {
		eprintln!("shader directory not found: {}", shader_dir.display());
		return Err(());
	}

	let entries = fs::read_dir(shader_dir).map_err(|e| {
		eprintln!("failed to read {}: {e}", shader_dir.display());
	})?;

	let mut sources: Vec<PathBuf> = Vec::new();
	let mut spvs: Vec<PathBuf> = Vec::new();

	for entry in entries.flatten() {
		let path = entry.path();
		if !path.is_file() {
			continue;
		}
		match path.extension().and_then(|e| e.to_str()) {
			Some("vert" | "frag" | "comp") => sources.push(path),
			Some("spv") => spvs.push(path),
			_ => {}
		}
	}

	sources.sort();
	spvs.sort();

	let mut failed = false;

	// Every GLSL source must have a corresponding .spv file.
	for src in &sources {
		let mut spv_name = src.file_name().unwrap_or_default().to_os_string();
		spv_name.push(".spv");
		let spv_path = shader_dir.join(spv_name);
		if !spv_path.is_file() {
			eprintln!("missing compiled SPIR-V for shader source: {}", src.display());
			failed = true;
		}
	}

	// Every .spv file must have a matching source and valid SPIR-V header.
	for spv in &spvs {
		let stem = spv.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
		let src_path = shader_dir.join(stem);
		if !src_path.is_file() {
			eprintln!("orphan SPIR-V without GLSL source: {}", spv.display());
			failed = true;
		}

		match fs::read(spv) {
			Ok(bytes) => {
				if bytes.len() < 20 || !bytes.len().is_multiple_of(4) {
					eprintln!("invalid SPIR-V size ({} bytes): {}", bytes.len(), spv.display());
					failed = true;
				} else {
					let magic = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
					if magic != 0x0723_0203 {
						eprintln!("invalid SPIR-V magic 0x{magic:08x}: {}", spv.display());
						failed = true;
					}
				}
			}
			Err(e) => {
				eprintln!("failed to read {}: {e}", spv.display());
				failed = true;
			}
		}
	}

	// If glslc is installed, verify every GLSL source compiles cleanly.
	let has_glslc = Command::new("glslc").arg("--version").output().is_ok_and(|o| o.status.success());

	if has_glslc {
		let tmp_out = env::temp_dir().join(format!("mochi_self_test_shader_{}.spv", std::process::id()));
		for src in &sources {
			let out = Command::new("glslc")
				.arg("-I")
				.arg(shader_dir)
				.arg("--target-env=vulkan1.3")
				.arg(src)
				.arg("-o")
				.arg(&tmp_out)
				.output();
			match out {
				Ok(o) if o.status.success() => {}
				Ok(o) => {
					eprintln!("glslc failed for {}:\n{}", src.display(), String::from_utf8_lossy(&o.stderr));
					failed = true;
				}
				Err(e) => {
					eprintln!("failed to run glslc on {}: {e}", src.display());
					failed = true;
				}
			}
		}
		let _ = fs::remove_file(&tmp_out);
	}

	if failed { Err(()) } else { Ok(()) }
}
