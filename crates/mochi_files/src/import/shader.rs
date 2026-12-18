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
	let spirv = qw::compile_shader(path, QwShaderTarget::Spirv).map_err(ImportError::Shader)?;
	let has_dxc = Command::new("dxc").arg("--version").output().is_ok_and(|o| o.status.success());
	let dxil = if has_dxc { qw::compile_shader(path, QwShaderTarget::Dxil).map_err(ImportError::Shader)? } else { Vec::new() };
	Ok((spirv, dxil))
}
