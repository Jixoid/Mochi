// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use super::*;
use crate::qw::{self, QwShaderTarget, WorkDir};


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
	let dir = WorkDir::new().map_err(ImportError::Shader)?;
	let qw_path = dir.0.join("shader.qw");
	fs::write(&qw_path, qw)?;
	let (spirv, dxil) = compile_qw(&qw_path)?;
	Ok(write_shader(ShaderStage::Fragment, "main", &spirv, &dxil))
}

/// Compiles QW shader code to SPIR-V, and to DXIL when `dxc` is installed.
fn compile_qw(path: &Path) -> Result<(Vec<u8>, Vec<u8>), ImportError> {
	let staged = stage_engine_library(path)?;
	let path = staged.as_ref().map_or(path.to_path_buf(), |(_, p)| p.clone());
	let spirv = qw::compile_shader(&path, QwShaderTarget::Spirv).map_err(ImportError::Shader)?;
	let has_dxc = Command::new("dxc").arg("--version").output().is_ok_and(|o| o.status.success());
	let dxil = if has_dxc { qw::compile_shader(&path, QwShaderTarget::Dxil).map_err(ImportError::Shader)? } else { Vec::new() };
	Ok((spirv, dxil))
}

/// A shader that declares `mod mochi;` is compiled from a work folder holding its own folder's QW files and the
/// engine library as `mochi/` (QW finds modules next to the file; a `--dep` library cannot give shaders functions).
/// The project's own `mochi/` folder, if it has one, wins.
fn stage_engine_library(path: &Path) -> Result<Option<(WorkDir, PathBuf)>, ImportError> {
	let declares = fs::read_to_string(path)?.lines().any(|l| l.trim() == format!("mod {};", qw::ENGINE_MODULE));
	let dir = path.parent().unwrap_or(Path::new("."));
	if !declares || dir.join(qw::ENGINE_MODULE).is_dir() {
		return Ok(None);
	}
	let work = WorkDir::new().map_err(ImportError::Shader)?;
	copy_qw_files(dir, &work.0, 0)?;
	let lib = work.0.join(qw::ENGINE_MODULE);
	fs::create_dir_all(&lib)?;
	for (name, source) in qw::ENGINE_LIBRARY {
		fs::write(lib.join(name), source)?;
	}
	let staged = work.0.join(path.file_name().unwrap_or_default());
	Ok(Some((work, staged)))
}

fn copy_qw_files(from: &Path, to: &Path, depth: usize) -> Result<(), ImportError> {
	fs::create_dir_all(to)?;
	for entry in fs::read_dir(from)?.flatten() {
		let path = entry.path();
		let name = entry.file_name();
		if path.is_dir() {
			if depth < 4 && !name.to_string_lossy().starts_with('.') && name != "target" {
				copy_qw_files(&path, &to.join(&name), depth + 1)?;
			}
		} else if path.extension().is_some_and(|e| e == "qw") {
			fs::copy(&path, to.join(&name))?;
		}
	}
	Ok(())
}
