// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::fs;
use std::path::Path;

use mochi_files::mpost::PostEffect;
use mochi_rendering::shaders;


/// The files an [`eject_effect`] call wrote, relative to the project.
#[derive(Debug, Default)]
pub struct EjectReport {
	/// The project path of the copied effect.
	pub effect: String,
	pub written: Vec<String>,
	/// Shader library files already in the project, left as they were.
	pub kept: Vec<String>,
}

/// Copies an engine post effect (`engine://post/bloom.mpost.ron`) into the project's `post/` folder: the effect file,
/// its pass shaders and the shader library (`post/lib/`) they import. The copy points at the copied shaders.
pub fn eject_effect(project_dir: &Path, effect: &str) -> Result<EjectReport, String> {
	let text = shaders::engine_effect(effect).ok_or_else(|| format!("'{effect}' is not an engine post effect"))?;
	let parsed: PostEffect = ron::from_str(text).map_err(|e| format!("'{effect}': {e}"))?;
	let name = mochi_rendering::effect_name(effect);
	let mut report = EjectReport {
		effect: format!("post/{name}.mpost.ron"),
		..Default::default()
	};
	if project_dir.join(&report.effect).exists() {
		return Err(format!("'{}' already exists", report.effect));
	}

	let mut files: Vec<(String, &str, bool)> = Vec::new();
	let mut copied = text.to_string();
	for pass in &parsed.passes {
		let Some(shader) = pass.shader.strip_prefix(shaders::ENGINE_SHADERS) else {
			continue;
		};
		let source = source(shader).ok_or_else(|| format!("engine shader '{}' has no source", pass.shader))?;
		let dest = format!("post/{shader}");
		copied = copied.replace(&pass.shader, &dest);
		if !files.iter().any(|(p, ..)| *p == dest) {
			files.push((dest, source, true));
		}
	}
	if !files.is_empty() {
		files.extend(shaders::sources().iter().filter(|(p, _)| p.starts_with("lib/")).map(|(p, s)| (format!("post/{p}"), *s, false)));
	}
	files.push((report.effect.clone(), copied.as_str(), true));

	if let Some((path, ..)) = files.iter().find(|(p, _, required)| *required && project_dir.join(p).exists()) {
		return Err(format!("'{path}' already exists"));
	}
	for (path, contents, _) in files {
		let full = project_dir.join(&path);
		if full.exists() {
			report.kept.push(path);
			continue;
		}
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
