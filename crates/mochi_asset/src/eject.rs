// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::fs;
use std::path::Path;

use mochi_files::asset_path::split_label;
use mochi_files::mpost::PostEffect;
use mochi_rendering::shaders;


/// The files an eject wrote, relative to the project.
#[derive(Debug, Default)]
pub struct EjectReport {
	/// The project path of the copy (the effect file, or the shader).
	pub path: String,
	pub written: Vec<String>,
}

/// Copies an engine file into the project to change it: a post effect (`engine://post/bloom.mpost.ron`) into `post/`
/// with its pass shaders in `shaders/`, or a shader (`engine://shaders/pbr.qw`) into `shaders/`. Copied shaders import the
/// engine shader library as `mochi` instead of `lib`.
pub fn eject(project_dir: &Path, path: &str) -> Result<EjectReport, String> {
	if shaders::engine_effect(path).is_some() {
		return eject_effect(project_dir, path);
	}
	let name = shaders::engine_shader_name(path).ok_or_else(|| format!("'{path}' is not an engine post effect or shader"))?;
	let file = format!("{name}.qw");
	let source = source(&file).ok_or_else(|| format!("engine shader '{path}' has no source"))?;
	let dest = format!("shaders/{file}");
	write_all(project_dir, dest.clone(), vec![(dest, use_engine_module(source))])
}

fn eject_effect(project_dir: &Path, effect: &str) -> Result<EjectReport, String> {
	let text = shaders::engine_effect(effect).ok_or_else(|| format!("'{effect}' is not an engine post effect"))?;
	let parsed: PostEffect = ron::from_str(text).map_err(|e| format!("'{effect}': {e}"))?;
	let dest = format!("post/{}.mpost.ron", mochi_rendering::effect_name(effect));
	let mut files: Vec<(String, String)> = Vec::new();
	let mut copied = text.to_string();
	for pass in &parsed.passes {
		let Some(shader) = pass.shader.strip_prefix(shaders::ENGINE_SHADERS) else {
			continue;
		};
		let (file, _) = split_label(shader);
		let source = source(file).ok_or_else(|| format!("engine shader '{}' has no source", pass.shader))?;
		copied = copied.replace(&pass.shader, &format!("shaders/{shader}"));
		let shader_dest = format!("shaders/{file}");
		if !files.iter().any(|(p, _)| *p == shader_dest) {
			files.push((shader_dest, use_engine_module(source)));
		}
	}
	files.push((dest.clone(), copied));
	write_all(project_dir, dest, files)
}

fn write_all(project_dir: &Path, path: String, files: Vec<(String, String)>) -> Result<EjectReport, String> {
	if let Some((existing, _)) = files.iter().find(|(p, _)| project_dir.join(p).exists()) {
		return Err(format!("'{existing}' already exists"));
	}
	let mut report = EjectReport { path, written: Vec::new() };
	for (path, contents) in files {
		let full = project_dir.join(&path);
		if let Some(dir) = full.parent() {
			fs::create_dir_all(dir).map_err(|e| format!("could not create '{}': {e}", dir.display()))?;
		}
		fs::write(&full, contents).map_err(|e| format!("could not write '{path}': {e}"))?;
		report.written.push(path);
	}
	Ok(report)
}

fn source(shader: &str) -> Option<&'static str> {
	shaders::sources().iter().find(|(p, _)| *p == shader).map(|(_, s)| *s)
}

/// Engine shaders declare `mod lib;`; a project copy imports the same library as `mochi` (see `mochi_files::qw`).
fn use_engine_module(source: &str) -> String {
	let mut out = String::with_capacity(source.len());
	for line in source.split_inclusive('\n') {
		if line.trim() == "mod lib;" {
			out.push_str("mod mochi;\n");
			continue;
		}
		let mut rest = line;
		while let Some(i) = rest.find("lib::") {
			let starts_word = rest[..i].chars().next_back().is_none_or(|c| !(c.is_alphanumeric() || c == '_'));
			out.push_str(&rest[..i]);
			out.push_str(if starts_word { "mochi::" } else { "lib::" });
			rest = &rest[i + 5..];
		}
		out.push_str(rest);
	}
	out
}
