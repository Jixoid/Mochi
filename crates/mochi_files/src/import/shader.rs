// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use super::*;


/// Cooks a shader graph (`.mshader.ron`) or QW shader code (`<name>.<stage>.qw`).
pub(super) fn cook_shader(path: &Path, source: &str, settings: &ImportSettings) -> Result<Vec<u8>, ImportError> {
	if let Some(stage) = ShaderStage::of_path(source) {
		let (spirv, dxil) = compile_qw(path)?;
		return Ok(write_shader(stage, &settings.entry, &spirv, &dxil));
	}

	let src = fs::read_to_string(path)?;
	let graph: crate::shader_graph::ShaderGraph =
		ron::from_str(&src).map_err(|e| ImportError::Shader(format!("invalid shader graph '{source}': {e}")))?;
	let qw = graph
		.generate_qw()
		.map_err(|e| ImportError::Shader(format!("shader graph '{source}' cannot be turned into code: {e}")))?;
	let dir = TempDir::new("mochi_sg")?;
	let qw_path = dir.0.join("shader.qw");
	fs::write(&qw_path, qw)?;
	let (spirv, dxil) = compile_qw(&qw_path)?;
	Ok(write_shader(ShaderStage::Fragment, "main", &spirv, &dxil))
}

/// Compiles QW shader code to SPIR-V, and to DXIL when `dxc` is installed.
fn compile_qw(path: &Path) -> Result<(Vec<u8>, Vec<u8>), ImportError> {
	let dir = TempDir::new("mochi_shader")?;
	let spirv = run_qw(path, &dir.0, "spirv64-unknown-vulkan", "out.spv")?;
	if spirv.len() < 20 || !spirv.len().is_multiple_of(4) {
		return Err(ImportError::Shader(format!("invalid SPIR-V for '{}': {} bytes", path.display(), spirv.len())));
	}
	let has_dxc = Command::new("dxc").arg("--version").output().is_ok_and(|o| o.status.success());
	let dxil = if has_dxc { run_qw(path, &dir.0, "dxil-unknown-directx", "out.dxil")? } else { Vec::new() };
	Ok((spirv, dxil))
}

fn run_qw(path: &Path, dir: &Path, target: &str, out_name: &str) -> Result<Vec<u8>, ImportError> {
	let out_dir = dir.join(format!("{out_name}.d"));
	fs::create_dir_all(&out_dir)?;
	let out = dir.join(out_name);
	let output = Command::new("qw")
		.arg("compile")
		.arg("--path")
		.arg(path)
		.arg("--outdir")
		.arg(&out_dir)
		.args(["--target", target, "-o"])
		.arg(&out)
		.output()
		.map_err(|e| ImportError::Shader(format!("could not run the QW compiler: {e}")))?;
	if !output.status.success() {
		return Err(ImportError::Shader(format!(
			"QW compile of '{}' for {target} failed ({}): {}",
			path.display(),
			output.status,
			process_output_text(&output)
		)));
	}
	Ok(fs::read(&out)?)
}

fn process_output_text(out: &std::process::Output) -> String {
	let stderr = String::from_utf8_lossy(&out.stderr);
	let stdout = String::from_utf8_lossy(&out.stdout);
	match (stderr.trim(), stdout.trim()) {
		("", "") => "<no output>".to_string(),
		(err, "") => err.to_string(),
		("", std) => std.to_string(),
		(err, std) => format!("{err}\n{std}"),
	}
}

/// A temporary directory removed on drop.
struct TempDir(PathBuf);

impl TempDir {
	fn new(prefix: &str) -> Result<Self, ImportError> {
		let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
		let dir = std::env::temp_dir().join(format!("{prefix}_{}_{nanos}", std::process::id()));
		fs::create_dir_all(&dir)?;
		Ok(Self(dir))
	}
}

impl Drop for TempDir {
	fn drop(&mut self) {
		let _ = fs::remove_dir_all(&self.0);
	}
}
