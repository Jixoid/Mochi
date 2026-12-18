// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::fs;
use std::path::{Component, Path, PathBuf};

use crate::asset_path::sidecar_path;


/// What [`move_asset`] changed.
#[derive(Debug, Default)]
pub struct MoveReport {
	/// Project files whose references were rewritten.
	pub updated: Vec<String>,
}

/// Moves or renames a project file or folder and rewrites the references to it in the project's text files: scenes,
/// prefabs, materials, sidecars, animation graphs, `mochi.ron` and scripts. A reference is a string literal equal to the
/// path, to the path with a sub-asset label (`models/car.glb#material0`) or, for a folder, starting with `<folder>/`.
/// A file's sidecar (`<file>.meta.ron`) moves with it.
pub fn move_asset(project_dir: &Path, from: &str, to: &str) -> Result<MoveReport, String> {
	let (from, to) = (from.trim_end_matches('/'), to.trim_end_matches('/'));
	for p in [from, to] {
		if p.is_empty() || !Path::new(p).components().all(|c| matches!(c, Component::Normal(_))) {
			return Err(format!("'{p}' is not a path inside the project"));
		}
	}
	let (src, dst) = (project_dir.join(from), project_dir.join(to));
	if !src.exists() {
		return Err(format!("'{from}' does not exist"));
	}
	if dst.exists() {
		return Err(format!("'{to}' already exists"));
	}
	if to.starts_with(&format!("{from}/")) {
		return Err(format!("cannot move '{from}' into itself"));
	}
	if let Some(parent) = dst.parent() {
		fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
	}
	fs::rename(&src, &dst).map_err(|e| format!("cannot move '{from}': {e}"))?;
	if dst.is_file() {
		let (old_sidecar, new_sidecar) = (project_dir.join(sidecar_path(from)), project_dir.join(sidecar_path(to)));
		if old_sidecar.is_file() && !new_sidecar.exists() {
			fs::rename(&old_sidecar, &new_sidecar).map_err(|e| format!("cannot move the sidecar of '{from}': {e}"))?;
		}
	}

	let mut report = MoveReport::default();
	let mut files = Vec::new();
	text_files(project_dir, project_dir, &mut files);
	for file in files {
		let Ok(text) = fs::read_to_string(&file) else { continue };
		if let Some(new) = rename_references(&text, from, to) {
			fs::write(&file, new).map_err(|e| format!("{}: {e}", file.display()))?;
			report.updated.push(file.strip_prefix(project_dir).unwrap_or(&file).to_string_lossy().replace('\\', "/"));
		}
	}
	report.updated.sort();
	Ok(report)
}

/// `text` with every string literal that refers to `from` pointed at `to`, or `None` when there is none.
pub fn rename_references(text: &str, from: &str, to: &str) -> Option<String> {
	let mut out = String::with_capacity(text.len());
	let mut changed = false;
	let mut rest = text;
	while let Some(start) = rest.find('"') {
		out.push_str(&rest[..=start]);
		rest = &rest[start + 1..];
		let Some(end) = closing_quote(rest) else {
			break;
		};
		let literal = &rest[..end];
		let renamed = if literal == from {
			Some(to.to_string())
		} else {
			[(from, '#'), (from, '/')]
				.iter()
				.find_map(|(p, sep)| literal.strip_prefix(p).filter(|r| r.starts_with(*sep)).map(|r| format!("{to}{r}")))
		};
		match renamed {
			Some(new) => {
				out.push_str(&new);
				changed = true;
			}
			None => out.push_str(literal),
		}
		out.push('"');
		rest = &rest[end + 1..];
	}
	out.push_str(rest);
	changed.then_some(out)
}

fn closing_quote(s: &str) -> Option<usize> {
	let mut escaped = false;
	for (i, c) in s.char_indices() {
		match c {
			'\\' if !escaped => escaped = true,
			'"' if !escaped => return Some(i),
			_ => escaped = false,
		}
	}
	None
}

fn text_files(root: &Path, dir: &Path, out: &mut Vec<PathBuf>) {
	let Ok(entries) = fs::read_dir(dir) else { return };
	for entry in entries.flatten() {
		let path = entry.path();
		let name = entry.file_name().to_string_lossy().to_string();
		if name.starts_with('.') || (dir == root && name == "target") {
			continue;
		}
		if path.is_dir() {
			text_files(root, &path, out);
		} else if name.ends_with(".ron") || name.ends_with(".qw") {
			out.push(path);
		}
	}
}


#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn references_follow_files_labels_and_folders() {
		let text = r#"(mesh: Asset(path: "models/car.glb"), m: ["models/car.glb#material0", "models/car.glbx", "x\"models/car.glb"])"#;
		let renamed = rename_references(text, "models/car.glb", "vehicles/car.glb").unwrap();
		assert_eq!(
			renamed,
			r#"(mesh: Asset(path: "vehicles/car.glb"), m: ["vehicles/car.glb#material0", "models/car.glbx", "x\"models/car.glb"])"#
		);
		assert_eq!(rename_references(r#"("models/a.png")"#, "models", "art").as_deref(), Some(r#"("art/a.png")"#));
		assert_eq!(rename_references(r#"("modelsx/a.png")"#, "models", "art"), None);
	}
}
