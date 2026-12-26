// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::fs;
use std::path::{Path, PathBuf};

use mochi::project::{Platform, ProjectConfig};
use mochi::rhi::ShaderFormat;
use mochi_files::mpak::MPakWriter;
use mochi_files::asset_path::{AssetKind, cooked_path, navmesh_path_for_scene, split_label};
use owo_colors::OwoColorize;

use crate::compile::{CompileInfo, project_script_strings};
use crate::exit_panic;


pub struct PackInfo {
	pub path: PathBuf,
	pub output: PathBuf,
	pub no_compile: bool,
	pub force: bool,
}

impl PackInfo {
	pub fn doit(self) {
		let proj_path = self
			.path
			.canonicalize()
			.unwrap_or_else(|e| exit_panic!("path could not resolved (`{}`): {e}", self.path.display()));

		match self.output.extension().and_then(|e| e.to_str()) {
			Some("mpak") => {}
			Some(ext) => exit_panic!("output file is not compatible. expected `.mpak` but found `.{ext}`"),
			None => exit_panic!("output file is not compatible. expected `.mpak`"),
		}

		let project_dir = ProjectConfig::find_project_root(proj_path.clone())
			.unwrap_or_else(|| exit_panic!("cannot find `mochi.ron` in `{}`", proj_path.display()));

		let config_file = project_dir.join("mochi.ron");
		if !config_file.exists() {
			exit_panic!("cannot find mochi.ron in '{}'", project_dir.display());
		}

		let config = ProjectConfig::load(&config_file).unwrap_or_else(|e| exit_panic!("{e}"));

		// Önce derle
		if !self.no_compile {
			CompileInfo::compile_project(&project_dir, self.force);
		}

		let host = Platform::host().unwrap_or_else(|| exit_panic!("games cannot be packed for this system"));
		pack_desktop(&project_dir, &project_dir.join("target"), &config, host, &self.output);
		eprintln!("{:>12}", "Finished".green().bold());
	}
}


/// Writes the pak of the game for a desktop from what was compiled for it into `target_dir`.
pub(crate) fn pack_desktop(project_dir: &Path, target_dir: &Path, config: &ProjectConfig, platform: Platform, output: &Path) {
	eprintln!("{:>12} {}", "Packing".cyan().bold(), output.display());
	let (extension, formats): (_, &[ShaderFormat]) = match platform {
		Platform::Windows => ("dll", &[ShaderFormat::Spirv, ShaderFormat::Dxil]),
		Platform::Linux | Platform::Android => ("so", &[ShaderFormat::Spirv]),
	};
	let script_key = |path: &str| Path::new(path).with_extension(extension).to_string_lossy().replace('\\', "/");
	let mut mpak = MPakWriter::default();
	push_game_files(&mut mpak, project_dir, target_dir, config, script_key);
	push_engine_shaders(&mut mpak, formats);

	if let Some(parent) = output.parent()
		&& !parent.as_os_str().is_empty()
	{
		fs::create_dir_all(parent).unwrap_or_else(|e| exit_panic!("could not create output directory (`{}`): {e}", parent.display()));
	}
	fs::write(output, mpak.save()).unwrap_or_else(|e| exit_panic!("could not write file (`{}`): {e}", output.display()));
}

/// Everything of the project that the game loads, from its start scene and from the strings in its scripts. Returns the
/// scripts by their source path, each with its compiled file, whose key `script_key` gives.
pub(crate) fn push_game_files(
	mpak: &mut MPakWriter,
	project_dir: &Path,
	target_dir: &Path,
	config: &ProjectConfig,
	script_key: impl Fn(&str) -> String,
) -> Vec<(String, PathBuf)> {
	// How the game is exported and signed is not for its players.
	let shipped = ProjectConfig { export: Default::default(), ..config.clone() };
	mpak.push("mochi.ron".to_string(), shipped.to_ron_string().unwrap_or_else(|e| exit_panic!("{e}")).into_bytes());

	let mut roots = vec![cooked_path(&config.scene.start_scene)];
	roots.extend(config.rendering.default_surface_shader.as_deref().map(|s| cooked_path(split_label(s).0)));
	for root in &roots {
		if !target_dir.join(root).is_file() {
			exit_panic!("`{root}` is not compiled");
		}
	}
	let named = project_script_strings(project_dir).into_iter().filter(|s| AssetKind::of(s).is_some());
	roots.extend(named.map(|s| split_label(&cooked_path(&s)).0.to_string()).filter(|c| {
		let dir = if c.ends_with(".qw") { project_dir } else { target_dir };
		dir.join(c).is_file()
	}));

	let registry = mochi::asset::engine_components();
	let mut scripts = Vec::new();
	for cooked in mochi::asset::cooked_files(&registry, roots, |p| fs::read(target_dir.join(p)).ok()) {
		if is_raw(&cooked) {
			continue;
		}
		let key = if cooked.ends_with(".qw") { script_key(&cooked) } else { cooked.clone() };
		let file = target_dir.join(&key);
		if !file.is_file() {
			eprintln!("{:>12} `{}` is not compiled, left out", "Warning".yellow().bold(), file.display());
			continue;
		}
		push_file(mpak, target_dir, Path::new(&key), is_large(&key));
		if cooked.ends_with(".qw") {
			scripts.push((cooked, file));
		} else if cooked.ends_with(".mscene") {
			let nav = navmesh_path_for_scene(&cooked);
			if target_dir.join(&nav).is_file() {
				push_file(mpak, target_dir, Path::new(&nav), false);
			}
		}
	}

	// Loaded by path and as they are, so every one of them is shipped.
	let mut raw = Vec::new();
	collect_raw_files(project_dir, project_dir, &mut raw);
	raw.sort();
	for rel in &raw {
		push_file(mpak, project_dir, rel, true);
	}
	scripts
}

/// Never compiled: [`collect_raw_files`] takes them from the project.
fn is_raw(path: &str) -> bool {
	matches!(AssetKind::of(path), Some(AssetKind::Audio | AssetKind::Font))
}

fn collect_raw_files(project_dir: &Path, dir: &Path, out: &mut Vec<PathBuf>) {
	let Ok(entries) = fs::read_dir(dir) else {
		return;
	};
	for entry in entries.flatten() {
		let path = entry.path();
		let name = entry.file_name();
		let name = name.to_string_lossy();
		if path.is_dir() {
			if (dir == project_dir && name == "target") || name.starts_with('.') {
				continue;
			}
			collect_raw_files(project_dir, &path, out);
		} else if is_raw(&name)
			&& let Ok(rel) = path.strip_prefix(project_dir)
		{
			out.push(rel.to_path_buf());
		}
	}
}


/// Games never compile shaders: the engine shaders they need travel in the pak.
pub(crate) fn push_engine_shaders(mpak: &mut MPakWriter, formats: &[ShaderFormat]) {
	let entries = mochi::core::engine_shader_pak_entries(formats).unwrap_or_else(|e| exit_panic!("could not prepare the engine shaders: {e}"));
	for (path, code) in entries {
		mpak.push(path, code);
	}
}

/// Meshes and textures are stored apart from the small files of a package.
fn is_large(cooked: &str) -> bool {
	cooked.ends_with(".mmesh") || cooked.ends_with(".mtexture")
}

fn push_file(mpak: &mut MPakWriter, base_dir: &Path, rel_path: &Path, huge: bool) {
	let full = base_dir.join(rel_path);
	let content = fs::read(&full).unwrap_or_else(|e| exit_panic!("could not read file (`{}`): {e}", full.display()));

	let key = rel_path.to_string_lossy().replace('\\', "/");
	if huge {
		mpak.push_huge(key, content);
	} else {
		mpak.push(key, content);
	}
}
