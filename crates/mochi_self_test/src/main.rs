// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::Instant;

use owo_colors::OwoColorize;


const TOTAL_STEPS: usize = 10;

pub fn main() -> ExitCode {
	match self_test() {
		Err(()) => ExitCode::FAILURE,
		Ok(()) => ExitCode::SUCCESS,
	}
}

fn self_test() -> Result<(), ()> {
	let total_start = Instant::now();
	let qw_envs = detect_qw_env();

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
		cargo_cmd(&["test", "--workspace"], &qw_envs)
	})?;

	run_step(4, "Tests (workspace, --all-features)", || {
		cargo_cmd(&["test", "--workspace", "--all-features"], &qw_envs)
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

	run_step(9, "Shader Sync (res/shaders/: .qw -> .spv + .dxil)", || check_shaders(&qw_envs))?;

	run_step(10, "Docs Links (docs/, README*.md)", check_doc_links)?;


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
		let cargo = env::var("CARGO").unwrap_or_else(|_| "cargo".to_owned());
		let has_xwin = Command::new(&cargo)
			.args(["xwin", "--version"])
			.output()
			.is_ok_and(|o| o.status.success());

		if has_xwin {
			cargo_cmd(
				&[
					"xwin",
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
		} else {
			println!(
				"{:>12} `cargo-xwin` not found; checking `mochi_rhi_directx` only",
				"Skipped".yellow().bold()
			);
			cargo_cmd(
				&["check", "--target", "x86_64-pc-windows-msvc", "-p", "mochi_rhi_directx"],
				&[],
			)
		}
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

fn find_in_path(name: &str) -> Option<PathBuf> {
	let path_var = env::var_os("PATH")?;
	let bin = format!("{name}{}", env::consts::EXE_SUFFIX);
	env::split_paths(&path_var)
		.map(|dir| dir.join(&bin))
		.find(|p| p.is_file())
}

fn detect_qw_env() -> Vec<(&'static str, String)> {
	let mut roots: Vec<PathBuf> = Vec::new();
	if let Some(qw_bin) = find_in_path("qw")
		&& let Ok(real) = fs::canonicalize(qw_bin)
	{
		if let Some(r) = real.parent().and_then(|p| p.parent()) {
			roots.push(r.to_path_buf());
		}
		if let Some(r) = real.parent().and_then(|p| p.parent()).and_then(|p| p.parent()) {
			roots.push(r.to_path_buf());
		}
	}
	#[cfg(unix)]
	roots.push(PathBuf::from("/usr/lib/qwc"));

	let mut envs = Vec::new();
	for (key, name) in [("QW_CORE", "core"), ("QW_STD", "std"), ("QW_SYS", "sys"), ("QW_RTL", "rtl")] {
		if let Some(val) = env::var_os(key)
			&& Path::new(&val).is_dir()
		{
			continue;
		}
		let found = roots
			.iter()
			.flat_map(|r| [r.join("libs").join(name), r.join(name)])
			.find(|d| d.is_dir());
		if let Some(dir) = found {
			envs.push((key, dir.to_string_lossy().into_owned()));
		}
	}
	envs
}

fn check_shaders(qw_envs: &[(&'static str, String)]) -> Result<(), ()> {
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
	let mut dxils: Vec<PathBuf> = Vec::new();

	for entry in entries.flatten() {
		let path = entry.path();
		if !path.is_file() {
			continue;
		}
		match path.extension().and_then(|e| e.to_str()) {
			Some("qw") => sources.push(path),
			Some("spv") => spvs.push(path),
			Some("dxil") => dxils.push(path),
			_ => {}
		}
	}

	sources.sort();
	spvs.sort();
	dxils.sort();

	let mut failed = false;

	// Every .qw source must have corresponding .spv and .dxil files.
	for src in &sources {
		let stem = src.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
		let spv_path = shader_dir.join(format!("{stem}.spv"));
		if !spv_path.is_file() {
			eprintln!("missing compiled SPIR-V for shader source: {}", src.display());
			failed = true;
		}
		let dxil_path = shader_dir.join(format!("{stem}.dxil"));
		if !dxil_path.is_file() {
			eprintln!("missing compiled DXIL for shader source: {}", src.display());
			failed = true;
		}
	}

	// Every .spv file must have a matching .qw source and valid SPIR-V header.
	for spv in &spvs {
		let stem = spv.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
		let src_path = shader_dir.join(format!("{stem}.qw"));
		if !src_path.is_file() {
			eprintln!("orphan SPIR-V without .qw source: {}", spv.display());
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

	// Every .dxil file must have a matching .qw source and valid DXBC/DXIL header.
	for dxil in &dxils {
		let stem = dxil.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
		let src_path = shader_dir.join(format!("{stem}.qw"));
		if !src_path.is_file() {
			eprintln!("orphan DXIL without .qw source: {}", dxil.display());
			failed = true;
		}

		match fs::read(dxil) {
			Ok(bytes) => {
				if bytes.len() < 32 || &bytes[0..4] != b"DXBC" {
					eprintln!("invalid DXIL container header: {}", dxil.display());
					failed = true;
				}
			}
			Err(e) => {
				eprintln!("failed to read {}: {e}", dxil.display());
				failed = true;
			}
		}
	}

	// If spirv-val is installed, validate every .spv file.
	let has_spirv_val = Command::new("spirv-val")
		.arg("--version")
		.output()
		.is_ok_and(|o| o.status.success());

	if has_spirv_val {
		for spv in &spvs {
			match Command::new("spirv-val").arg(spv).output() {
				Ok(o) if o.status.success() => {}
				Ok(o) => {
					eprintln!(
						"spirv-val failed for {}:\n{}",
						spv.display(),
						String::from_utf8_lossy(&o.stderr)
					);
					failed = true;
				}
				Err(e) => {
					eprintln!("failed to run spirv-val on {}: {e}", spv.display());
					failed = true;
				}
			}
		}
	}

	// If qw is installed, compile-check every .qw shader source.
	let has_qw = Command::new("qw")
		.arg("--version")
		.output()
		.is_ok_and(|o| o.status.success());

	if has_qw {
		let has_dxc = Command::new("dxc")
			.arg("--version")
			.output()
			.is_ok_and(|o| o.status.success());
		let tmp_root = env::temp_dir().join(format!("mochi_self_test_shaders_{}", std::process::id()));
		let _ = fs::create_dir_all(&tmp_root);

		for src in &sources {
			let stem = src.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
			let spv_dir = tmp_root.join(format!("spv_{stem}"));
			let spv_out = tmp_root.join(format!("{stem}.spv"));
			match Command::new("qw")
				.envs(qw_envs.iter().map(|(k, v)| (*k, v)))
				.arg("compile")
				.arg("--target")
				.arg("spirv-unknown-vulkan")
				.arg("--outdir")
				.arg(&spv_dir)
				.arg("-o")
				.arg(&spv_out)
				.arg("--path")
				.arg(src)
				.output()
			{
				Ok(o) if o.status.success() => {}
				Ok(o) => {
					eprintln!(
						"qw SPIR-V compile failed for {}:\n{}\n{}",
						src.display(),
						String::from_utf8_lossy(&o.stdout),
						String::from_utf8_lossy(&o.stderr)
					);
					failed = true;
				}
				Err(e) => {
					eprintln!("failed to run qw on {}: {e}", src.display());
					failed = true;
				}
			}

			if has_dxc {
				let dxil_dir = tmp_root.join(format!("dxil_{stem}"));
				let dxil_out = tmp_root.join(format!("{stem}.dxil"));
				match Command::new("qw")
					.envs(qw_envs.iter().map(|(k, v)| (*k, v)))
					.arg("compile")
					.arg("--target")
					.arg("dxil-unknown-directx")
					.arg("--outdir")
					.arg(&dxil_dir)
					.arg("-o")
					.arg(&dxil_out)
					.arg("--path")
					.arg(src)
					.output()
				{
					Ok(o) if o.status.success() => match fs::read(&dxil_out) {
						Ok(bytes) if bytes.len() >= 32 && &bytes[0..4] == b"DXBC" => {}
						Ok(_) => {
							eprintln!("qw DXIL output missing DXBC header for {}", src.display());
							failed = true;
						}
						Err(e) => {
							eprintln!("failed to read qw DXIL output for {}: {e}", src.display());
							failed = true;
						}
					},
					Ok(o) => {
						eprintln!(
							"qw DXIL compile failed for {}:\n{}\n{}",
							src.display(),
							String::from_utf8_lossy(&o.stdout),
							String::from_utf8_lossy(&o.stderr)
						);
						failed = true;
					}
					Err(e) => {
						eprintln!("failed to run qw on {}: {e}", src.display());
						failed = true;
					}
				}
			}
		}

		let _ = fs::remove_dir_all(&tmp_root);
	}

	if failed { Err(()) } else { Ok(()) }
}


fn check_doc_links() -> Result<(), ()> {
	let docs_dir = Path::new("docs");
	if !docs_dir.is_dir() {
		eprintln!("docs directory not found: {}", docs_dir.display());
		return Err(());
	}

	let mut files: Vec<PathBuf> = fs::read_dir(".")
		.map_err(|e| eprintln!("failed to read the workspace root: {e}"))?
		.flatten()
		.map(|e| e.path())
		.filter(|p| p.is_file() && p.extension().is_some_and(|e| e == "md"))
		.collect();
	collect_markdown(docs_dir, &mut files)?;
	files.sort();

	let mut failed = false;
	let mut checked = 0;
	for file in &files {
		let text = fs::read_to_string(file).map_err(|e| eprintln!("failed to read {}: {e}", file.display()))?;
		for (line, target) in markdown_links(&text) {
			checked += 1;
			if let Err(msg) = check_link(file, &target) {
				eprintln!("{}:{line}: {msg}", file.display());
				failed = true;
			}
		}
	}

	println!("{:>12} {checked} links in {} files", "Checked".green().bold(), files.len());
	if failed { Err(()) } else { Ok(()) }
}

fn collect_markdown(dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), ()> {
	let entries = fs::read_dir(dir).map_err(|e| eprintln!("failed to read {}: {e}", dir.display()))?;
	for entry in entries.flatten() {
		let path = entry.path();
		if path.is_dir() {
			collect_markdown(&path, out)?;
		} else if path.extension().is_some_and(|e| e == "md") {
			out.push(path);
		}
	}
	Ok(())
}

/// Returns `(line number, target)` for every inline and reference-style link outside code.
fn markdown_links(text: &str) -> Vec<(usize, String)> {
	let mut links = Vec::new();
	let mut in_fence = false;

	for (idx, line) in text.lines().enumerate() {
		let trimmed = line.trim_start();
		if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
			in_fence = !in_fence;
			continue;
		}
		if in_fence {
			continue;
		}

		if trimmed.starts_with('[')
			&& let Some(pos) = trimmed.find("]:")
		{
			let target = trimmed[pos + 2..].split_whitespace().next().unwrap_or_default();
			links.push((idx + 1, target.trim_matches(['<', '>']).to_owned()));
			continue;
		}

		let prose: String = line.split('`').step_by(2).collect::<Vec<_>>().join(" ");
		let mut rest = prose.as_str();
		while let Some(pos) = rest.find("](") {
			rest = &rest[pos + 2..];
			let target = if let Some(inner) = rest.strip_prefix('<') {
				inner.split('>').next().unwrap_or_default()
			} else {
				let mut depth = 0usize;
				let end = rest
					.char_indices()
					.find(|&(_, c)| match c {
						'(' => {
							depth += 1;
							false
						}
						')' if depth == 0 => true,
						')' => {
							depth -= 1;
							false
						}
						c => c.is_whitespace(),
					})
					.map_or(rest.len(), |(i, _)| i);
				&rest[..end]
			};
			links.push((idx + 1, target.to_owned()));
		}
	}

	links
}

fn check_link(file: &Path, target: &str) -> Result<(), String> {
	if target.contains("://") || target.starts_with("mailto:") {
		return Ok(());
	}

	let (path_part, anchor) = target.split_once('#').unwrap_or((target, ""));
	let path_part = path_part.replace("%20", " ");
	let resolved = if path_part.is_empty() {
		file.to_path_buf()
	} else if let Some(from_root) = path_part.strip_prefix('/') {
		PathBuf::from(from_root)
	} else {
		file.parent().unwrap_or(Path::new(".")).join(&path_part)
	};

	if !resolved.exists() {
		return Err(format!("broken link `{target}`: {} does not exist", resolved.display()));
	}

	if !anchor.is_empty() && resolved.extension().is_some_and(|e| e == "md") {
		let text = fs::read_to_string(&resolved).map_err(|e| format!("failed to read {}: {e}", resolved.display()))?;
		if !heading_anchors(&text).iter().any(|a| a == anchor) {
			return Err(format!("broken link `{target}`: no heading `#{anchor}` in {}", resolved.display()));
		}
	}

	Ok(())
}

/// GitHub-style heading anchors, with `-1`, `-2`, ... suffixes for repeated headings.
fn heading_anchors(text: &str) -> Vec<String> {
	let mut anchors: Vec<String> = Vec::new();
	let mut in_fence = false;

	for line in text.lines() {
		let trimmed = line.trim_start();
		if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
			in_fence = !in_fence;
			continue;
		}
		let hashes = trimmed.chars().take_while(|&c| c == '#').count();
		if in_fence || hashes == 0 || hashes > 6 || !trimmed[hashes..].starts_with(' ') {
			continue;
		}

		let title = trimmed[hashes..].trim().trim_end_matches('#').trim();
		let base: String = title
			.to_lowercase()
			.chars()
			.filter_map(|c| match c {
				' ' => Some('-'),
				c if c.is_alphanumeric() || c == '-' || c == '_' => Some(c),
				_ => None,
			})
			.collect();
		let mut anchor = base.clone();
		let mut n = 0;
		while anchors.contains(&anchor) {
			n += 1;
			anchor = format!("{base}-{n}");
		}
		anchors.push(anchor);
	}

	anchors
}
