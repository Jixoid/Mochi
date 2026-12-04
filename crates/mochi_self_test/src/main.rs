/*
	This file is part of QAOS

	This file is licensed under the GNU General Public License version 3 (GPL3).

	You should have received a copy of the GNU General Public License
	along with QAOS. If not, see <https://www.gnu.org/licenses/>.

	Copyright (c) 2025-2026 by Kadir Aydın.
*/


use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::Instant;

use owo_colors::OwoColorize;


const TOTAL_STEPS: usize = 8;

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

	run_step(6, "Windows (x86_64-pc-windows-msvc: mochi_cli, mochi_studio, mochi_runtime)", check_windows)?;

	run_step(7, "Cargo Deny (licenses & bans)", || {
		cargo_cmd(&["deny", "check", "--hide-inclusion-graph"], &[])
	})?;

	run_step(8, "Cargo Audit (security advisories)", || {
		cargo_cmd(&["audit"], &[])
	})?;


	let elapsed = total_start.elapsed().as_secs_f64();
	println!(
		"\n{:>12} all {TOTAL_STEPS} stages in {:.2}s!",
		"Passed".green().bold(),
		elapsed
	);

	Ok(())
}

fn run_step(idx: usize, label: &str, f: impl FnOnce() -> Result<(), ()>) -> Result<(), ()> {
	println!("\n{} {}", format!("[{idx}/{TOTAL_STEPS}]").cyan().bold(), label.bold());
	let start = Instant::now();
	match f() {
		Ok(()) => {
			println!(
				"{:>12} {} ({:.2}s)",
				"OK".green().bold(),
				label,
				start.elapsed().as_secs_f64()
			);
			Ok(())
		}
		Err(()) => {
			eprintln!(
				"{:>12} {} ({:.2}s)",
				"FAILED".red().bold(),
				label,
				start.elapsed().as_secs_f64()
			);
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
		println!("{:>12} rustup target `aarch64-linux-android` not installed", "Skipped".yellow().bold());
		return Ok(());
	}

	let has_ndk_subcmd = Command::new("cargo-ndk").arg("--version").output().is_ok_and(|o| o.status.success());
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
		("ANDROID_JAR", android_jar.to_string_lossy().into_owned()),
	];

	cargo_cmd(
		&["ndk", "-t", "arm64-v8a", "-P", "29", "check", "-p", "mochi_studio", "-p", "mochi_runtime", "--lib"],
		&envs,
	)
}

fn check_windows() -> Result<(), ()> {
	if !has_rustup_target("x86_64-pc-windows-msvc") {
		println!("{:>12} rustup target `x86_64-pc-windows-msvc` not installed", "Skipped".yellow().bold());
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
