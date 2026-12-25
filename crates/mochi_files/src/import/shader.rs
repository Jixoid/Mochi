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

/// Cooks a shader graph (`.mshader.ron`) or QW shader code. `cache` keeps the compiled shader library.
pub(super) fn cook_shader(path: &Path, source: &str, cache: &Path) -> Result<Vec<u8>, ImportError> {
	let sources = Sources::of(path);
	if source.ends_with(".qw") {
		return Ok(compile_qw(path, sources, cache)?.to_bytes());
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
	Ok(compile_qw(&qw_path, sources, cache)?.to_bytes())
}

/// The code that a shader is compiled from.
pub(super) struct Sources {
	/// Of its file, the modules it reaches, and the engine library if it uses that.
	pub(super) hash: u64,
	uses_engine: bool,
}

impl Sources {
	pub(super) fn of(path: &Path) -> Self {
		let mut hasher = DefaultHasher::new();
		let mut pending = vec![path.to_path_buf()];
		let mut seen = HashSet::new();
		// The code of a shader graph uses the library.
		let mut uses_engine = path.extension().is_none_or(|e| e != "qw");
		while let Some(path) = pending.pop() {
			if !seen.insert(path.clone()) {
				continue;
			}
			let Ok(text) = fs::read_to_string(&path) else { continue };
			text.hash(&mut hasher);
			uses_engine |= text.contains(&format!("{}::", qw::ENGINE_CRATE));
			let dir = path.parent().unwrap_or(Path::new("."));
			let own_dir = path.with_extension("");
			for module in text.lines().filter_map(module_name) {
				let files = [dir, own_dir.as_path()]
					.into_iter()
					.flat_map(|d| [d.join(format!("{module}.qw")), d.join(module).join("mod.qw")]);
				pending.extend(files.filter(|f| f.is_file()));
			}
		}
		if uses_engine {
			qw::ENGINE_LIBRARY.hash(&mut hasher);
		}
		Self { hash: hasher.finish(), uses_engine }
	}
}

/// `name` in the line `mod name;`.
fn module_name(line: &str) -> Option<&str> {
	let line = line.trim();
	line.strip_prefix("pub ").unwrap_or(line).strip_prefix("mod ")?.strip_suffix(';').map(str::trim)
}

/// Compiles QW shader code to SPIR-V, and to DXIL when `dxc` is installed.
fn compile_qw(path: &Path, sources: Sources, cache: &Path) -> Result<ShaderFile, ImportError> {
	let compile = |target| {
		let library = if sources.uses_engine { Some(qw::engine_library(cache, target)?) } else { None };
		qw::compile_shader(path, target, library.as_deref())
	};
	let spirv = compile(QwShaderTarget::Spirv).map_err(ImportError::Shader)?;
	let has_dxc = Command::new("dxc").arg("--version").output().is_ok_and(|o| o.status.success());
	let dxil = if has_dxc { compile(QwShaderTarget::Dxil).map_err(ImportError::Shader)? } else { ShaderCode::default() };
	Ok(ShaderFile { sources: sources.hash, spirv, dxil })
}
