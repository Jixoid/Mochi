// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::collections::HashSet;
use std::hash::{DefaultHasher, Hash, Hasher};

use super::*;
use crate::mshader::{ShaderCode, ShaderFile};
use crate::qw::{self, QwShaderTarget, WorkDir};


/// Whether the QW file at `path` declares an entry point of its own; the others in a `shaders` folder are modules.
pub fn has_entry_point(path: &Path) -> bool {
	let stage = |line: &str| {
		let attributes = line.trim_start().strip_prefix("![");
		attributes.is_some_and(|a| a.split([',', '(', ']', ' ']).any(|word| ["vertex", "fragment", "compute"].contains(&word)))
	};
	fs::read_to_string(path).is_ok_and(|text| text.lines().any(stage))
}

/// Cooks a shader graph (`.mshader.ron`) or QW shader code.
pub(super) fn cook_shader(path: &Path, source: &str) -> Result<Vec<u8>, ImportError> {
	let sources = source_hash(path);
	if source.ends_with(".qw") {
		return Ok(compile_qw(path, sources)?.to_bytes());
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
	Ok(compile_qw(&qw_path, sources)?.to_bytes())
}

/// A hash of the code that a shader is compiled from: its file, the modules it reaches, and the engine library if it
/// imports that.
pub(super) fn source_hash(path: &Path) -> u64 {
	let mut hasher = DefaultHasher::new();
	let mut pending = vec![path.to_path_buf()];
	let mut seen = HashSet::new();
	// The code of a shader graph uses the library.
	let mut engine = path.extension().is_none_or(|e| e != "qw");
	while let Some(path) = pending.pop() {
		if !seen.insert(path.clone()) {
			continue;
		}
		let Ok(text) = fs::read_to_string(&path) else { continue };
		text.hash(&mut hasher);
		let dir = path.parent().unwrap_or(Path::new("."));
		let own_dir = path.with_extension("");
		for module in text.lines().filter_map(module_name) {
			let files = [dir, own_dir.as_path()]
				.into_iter()
				.flat_map(|d| [d.join(format!("{module}.qw")), d.join(module).join("mod.qw")]);
			let found = files.filter(|f| f.is_file()).collect::<Vec<_>>();
			engine |= module == qw::ENGINE_MODULE && found.is_empty();
			pending.extend(found);
		}
	}
	if engine {
		qw::ENGINE_LIBRARY.hash(&mut hasher);
	}
	hasher.finish()
}

/// `name` in the line `mod name;`.
fn module_name(line: &str) -> Option<&str> {
	let line = line.trim();
	line.strip_prefix("pub ").unwrap_or(line).strip_prefix("mod ")?.strip_suffix(';').map(str::trim)
}

/// Compiles QW shader code to SPIR-V, and to DXIL when `dxc` is installed.
fn compile_qw(path: &Path, sources: u64) -> Result<ShaderFile, ImportError> {
	let staged = stage_engine_library(path)?;
	let path = staged.as_ref().map_or(path.to_path_buf(), |(_, p)| p.clone());
	let spirv = qw::compile_shader(&path, QwShaderTarget::Spirv).map_err(ImportError::Shader)?;
	let has_dxc = Command::new("dxc").arg("--version").output().is_ok_and(|o| o.status.success());
	let dxil = if has_dxc { qw::compile_shader(&path, QwShaderTarget::Dxil).map_err(ImportError::Shader)? } else { ShaderCode::default() };
	Ok(ShaderFile { sources, spirv, dxil })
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
