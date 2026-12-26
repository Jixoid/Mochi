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


const TOTAL_STEPS: usize = 9;

pub fn main() -> ExitCode {
	match self_test() {
		Err(()) => ExitCode::FAILURE,
		Ok(()) => ExitCode::SUCCESS,
	}
}

fn self_test() -> Result<(), ()> {
	let total_start = Instant::now();
	let qw_envs = detect_qw_env();

	run_step(1, "Crate layers (crates/*/Cargo.toml)", check_layers)?;

	run_step(2, "Clippy (workspace, default features)", || {
		cargo_cmd(&["clippy", "--workspace", "--all-targets", "--", "-D", "warnings"], &[])
	})?;

	run_step(3, "Clippy (workspace, --all-features)", || {
		cargo_cmd(
			&["clippy", "--workspace", "--all-targets", "--all-features", "--", "-D", "warnings"],
			&[],
		)
	})?;

	run_step(4, "Tests (workspace, default features)", || {
		cargo_cmd(&["test", "--workspace"], &qw_envs)
	})?;

	run_step(5, "Tests (workspace, --all-features)", || {
		cargo_cmd(&["test", "--workspace", "--all-features"], &qw_envs)
	})?;

	run_step(6, "Cargo Deny (licenses & bans)", || {
		cargo_cmd(&["deny", "check", "--hide-inclusion-graph"], &[])
	})?;

	run_step(7, "Cargo Audit (security advisories)", || cargo_cmd(&["audit"], &[]))?;

	run_step(8, "Engine shaders compile (res/shaders/*.qw -> SPIR-V + DXIL)", || check_shaders(&qw_envs))?;

	run_step(9, "Docs Links (docs/, README*.md)", check_doc_links)?;


	let elapsed = total_start.elapsed().as_secs_f64();
	println!("\n{:>12} all {TOTAL_STEPS} stages in {:.2}s!", "Passed".green().bold(), elapsed);

	Ok(())
}

/// The layers of `docs/engine/architecture.md`, lowest first. A crate depends only on its own layer and those below,
/// and only `mochi_core` names concrete backends.
const LAYERS: &[(&str, &[&str])] = &[
	("Foundation", &["mochi_except", "mochi_math"]),
	("ECS", &["mochi_reflect_derive", "mochi_reflect", "mochi_ecs"]),
	("Abstraction", &["mochi_rhi", "mochi_phi", "mochi_ahi"]),
	(
		"Backends",
		&["mochi_rhi_vulkan", "mochi_rhi_directx", "mochi_phi_baryon", "mochi_phi_jolt", "mochi_phi_physx", "mochi_ahi_cpal"],
	),
	("Data", &["mochi_files"]),
	(
		"Engine",
		&[
			"mochi_project", "mochi_material", "mochi_rendering", "mochi_animation", "mochi_physics", "mochi_audio", "mochi_script",
			"mochi_nav", "mochi_input", "mochi_display", "mochi_asset",
		],
	),
	("Core", &["mochi_core", "mochi"]),
	(
		"App",
		&[
			"mochi_cli", "mochi_runtime", "mochi_studio", "mochi_hub", "mochi_paint", "mochi_editor", "mochi_server", "mochi_mcp",
			"mochi_nimbus", "mochi_plugin", "mochi_self_test",
		],
	),
];

fn check_layers() -> Result<(), ()> {
	let layer_of = |name: &str| LAYERS.iter().position(|(_, crates)| crates.contains(&name));
	let backends = layer_of("mochi_rhi_vulkan");
	let mut manifests = vec![("mochi".to_owned(), PathBuf::from("Cargo.toml"))];
	for entry in fs::read_dir("crates").map_err(|e| eprintln!("cannot read crates/: {e}"))?.flatten() {
		let manifest = entry.path().join("Cargo.toml");
		if manifest.is_file() {
			manifests.push((entry.file_name().to_string_lossy().into_owned(), manifest));
		}
	}
	manifests.sort();

	let mut problems = Vec::new();
	for (name, manifest) in &manifests {
		let Some(layer) = layer_of(name) else {
			problems.push(format!("{name}: not in a layer; add it to LAYERS in crates/mochi_self_test/src/main.rs"));
			continue;
		};
		let text = fs::read_to_string(manifest).map_err(|e| eprintln!("cannot read {}: {e}", manifest.display()))?;
		for dep in normal_mochi_dependencies(&text) {
			let Some(dep_layer) = layer_of(&dep) else { continue };
			if dep_layer > layer {
				problems.push(format!("{name} ({}) depends on {dep} ({})", LAYERS[layer].0, LAYERS[dep_layer].0));
			} else if Some(dep_layer) == backends && name != "mochi_core" && Some(layer) != backends {
				problems.push(format!("{name} depends on the concrete backend {dep}; only mochi_core may"));
			}
		}
	}
	for p in &problems {
		eprintln!("{p}");
	}
	if problems.is_empty() { Ok(()) } else { Err(()) }
}

/// The `mochi*` crates of `[dependencies]` and `[target.'...'.dependencies]`; dev and build dependencies may cross layers.
fn normal_mochi_dependencies(manifest: &str) -> Vec<String> {
	let mut deps = Vec::new();
	let mut normal = false;
	for line in manifest.lines().map(str::trim) {
		if line.starts_with('[') {
			normal = line == "[dependencies]" || (line.starts_with("[target.") && line.ends_with(".dependencies]"));
		} else if normal && line.starts_with("mochi") {
			let name: String = line.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
			deps.push(name);
		}
	}
	deps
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

/// The engine ships no compiled shaders: it compiles `res/shaders` at startup. This stage makes sure every shader still
/// compiles for both targets with the QW in `PATH`, and that the output looks like SPIR-V / DXIL.
const SPIRV: &str = "spirv-unknown-vulkan";

fn check_shaders(qw_envs: &[(&'static str, String)]) -> Result<(), ()> {
	let shader_dir = Path::new("res/shaders");
	let mut sources: Vec<PathBuf> = fs::read_dir(shader_dir)
		.map_err(|e| eprintln!("failed to read {}: {e}", shader_dir.display()))?
		.flatten()
		.map(|e| e.path())
		.filter(|p| p.is_file() && p.extension().is_some_and(|e| e == "qw"))
		.collect();
	sources.sort();
	let leftovers: Vec<PathBuf> = fs::read_dir(shader_dir)
		.map_err(|e| eprintln!("failed to read {}: {e}", shader_dir.display()))?
		.flatten()
		.map(|e| e.path())
		.filter(|p| p.extension().is_some_and(|e| e == "spv" || e == "dxil"))
		.collect();
	for path in &leftovers {
		eprintln!("compiled shader in the repo (the engine compiles shaders itself): {}", path.display());
	}

	let out_dir = env::temp_dir().join(format!("mochi_self_test_shaders_{}", std::process::id()));
	let _ = fs::remove_dir_all(&out_dir);
	fs::create_dir_all(&out_dir).map_err(|e| eprintln!("failed to create {}: {e}", out_dir.display()))?;
	let has_spirv_val = Command::new("spirv-val").arg("--version").output().is_ok_and(|o| o.status.success());

	let jobs: Vec<(&PathBuf, &str)> = sources.iter().flat_map(|src| [(src, SPIRV), (src, "dxil-unknown-directx")]).collect();
	let next = std::sync::atomic::AtomicUsize::new(0);
	let errors = std::sync::Mutex::new(Vec::new());
	let workers = std::thread::available_parallelism().map_or(4, |n| n.get());
	std::thread::scope(|scope| {
		for _ in 0..workers {
			scope.spawn(|| {
				while let Some(&(src, target)) = jobs.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
					if let Err(e) = compile_shader(src, target, &out_dir, qw_envs, has_spirv_val) {
						errors.lock().unwrap_or_else(|e| e.into_inner()).push(e);
					}
				}
			});
		}
	});
	let _ = fs::remove_dir_all(&out_dir);

	let mut errors = errors.into_inner().unwrap_or_else(|e| e.into_inner());
	errors.sort();
	for e in &errors {
		eprintln!("{e}");
	}
	if errors.is_empty() && leftovers.is_empty() && !sources.is_empty() {
		Ok(())
	} else {
		Err(())
	}
}

fn compile_shader(src: &Path, target: &str, out_dir: &Path, qw_envs: &[(&'static str, String)], spirv_val: bool) -> Result<(), String> {
	let out = out_dir.join(target).join(src.file_stem().unwrap_or_default());
	let output = Command::new("qw")
		.args(["compile", "-O2", "--target", target, "--outdir"])
		.arg(&out)
		.arg("--path")
		.arg(src)
		.envs(qw_envs.iter().map(|(k, v)| (*k, v.as_str())))
		.output()
		.map_err(|e| format!("could not run qw: {e}"))?;
	if !output.status.success() {
		return Err(format!(
			"{} does not compile for {target}:\n{}{}",
			src.display(),
			String::from_utf8_lossy(&output.stderr),
			String::from_utf8_lossy(&output.stdout)
		));
	}
	if target == SPIRV {
		let module = out.join("out.spv");
		let bytes = fs::read(&module).map_err(|e| format!("{}: no SPIR-V output: {e}", src.display()))?;
		let magic = bytes.get(..4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
		if bytes.len() < 20 || !bytes.len().is_multiple_of(4) || magic != Some(0x0723_0203) {
			return Err(format!("{}: invalid SPIR-V output", src.display()));
		}
		if spirv_val {
			let val = Command::new("spirv-val")
				.args(["--target-env", "vulkan1.3", "--scalar-block-layout"])
				.arg(&module)
				.output()
				.map_err(|e| format!("could not run spirv-val: {e}"))?;
			if !val.status.success() {
				return Err(format!("spirv-val failed for {}:\n{}", src.display(), String::from_utf8_lossy(&val.stderr)));
			}
		}
		return Ok(());
	}
	let files = fs::read_dir(&out).map_err(|e| format!("{}: no DXIL output: {e}", src.display()))?;
	let containers: Vec<PathBuf> = files.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "dxil")).collect();
	if containers.is_empty() {
		return Err(format!("{}: no DXIL output", src.display()));
	}
	match containers.iter().find(|p| !fs::read(p).is_ok_and(|bytes| bytes.len() >= 32 && bytes.starts_with(b"DXBC"))) {
		Some(path) => Err(format!("{}: invalid DXIL container '{}'", src.display(), path.display())),
		None => Ok(()),
	}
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


#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn only_normal_and_target_dependencies_count() {
		let manifest = r#"
[package]
name = "mochi_x"

[dependencies]
mochi_math = { path = "../mochi_math" }
serde = "1"

[target.'cfg(windows)'.dependencies]
mochi_rhi_directx = { path = "../mochi_rhi_directx", optional = true }

[dev-dependencies]
mochi_core = { path = "../mochi_core" }

[build-dependencies]
mochi_files.workspace = true
"#;
		assert_eq!(normal_mochi_dependencies(manifest), ["mochi_math", "mochi_rhi_directx"]);
	}
}
