// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::fs;
use std::path::{Path, PathBuf};

use mochi::project::ProjectConfig;
use mochi::rhi::ShaderFormat;
use mochi_files::mpak::MPakWriter;
use mochi_files::asset_path::navmesh_path_for_scene;
use mochi_files::document::{Document, DocumentKind};
use owo_colors::OwoColorize;

use crate::compile::CompileInfo;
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

		let target_dir = project_dir.join("target");
		let cooked_scene_rel = config
			.scene
			.start_scene
			.strip_suffix(".ron")
			.unwrap_or(&config.scene.start_scene)
			.to_string();

		eprintln!("{:>12} {}", "Packing".cyan().bold(), self.output.display());

		let mut mpak = MPakWriter::default();

		// mochi.ron
		push_file(&mut mpak, &project_dir, Path::new("mochi.ron"), false);

		// Derlenmiş sahne ve referans verdiği tüm binary asset + script'ler
		pack_compiled_scene(&mut mpak, &target_dir, &cooked_scene_rel);
		if let Some(shader) = &config.rendering.default_surface_shader {
			let cooked = mochi_files::asset_path::cooked_path(mochi_files::asset_path::split_label(shader).0);
			if !target_dir.join(&cooked).is_file() {
				exit_panic!("default surface shader `{shader}` is not compiled (`{cooked}`)");
			}
			push_file(&mut mpak, &target_dir, Path::new(&cooked), false);
		}

		let formats: &[ShaderFormat] = if cfg!(windows) { &[ShaderFormat::Spirv, ShaderFormat::Dxil] } else { &[ShaderFormat::Spirv] };
		push_engine_shaders(&mut mpak, formats);

		// Audio is loaded by path (scene components and script one-shots alike), so ship every audio file.
		let mut audio_files = Vec::new();
		collect_audio_files(&project_dir, &project_dir, &mut audio_files);
		audio_files.sort();
		for rel in &audio_files {
			push_file(&mut mpak, &project_dir, rel, true);
		}

		if let Some(parent) = self.output.parent()
			&& !parent.as_os_str().is_empty()
		{
			fs::create_dir_all(parent).unwrap_or_else(|e| exit_panic!("could not create output directory (`{}`): {e}", parent.display()));
		}

		fs::write(&self.output, mpak.save()).unwrap_or_else(|e| exit_panic!("could not write file (`{}`): {e}", self.output.display()));

		eprintln!("{:>12}", "Finished".green().bold());
	}
}


fn pack_compiled_scene(mpak: &mut MPakWriter, target_dir: &Path, scene_rel: &str) {
	let scene_path = target_dir.join(scene_rel);
	let scene_bytes = fs::read(&scene_path).unwrap_or_else(|e| exit_panic!("could not read compiled scene `{}`: {e}", scene_path.display()));

	let doc = Document::from_bytes(DocumentKind::Scene, &scene_bytes)
		.unwrap_or_else(|e| exit_panic!("invalid compiled scene `{}`: {e}", scene_path.display()));

	let registry = mochi::asset::engine_components();
	for cooked in mochi::asset::cooked_files(&registry, &doc, |p| fs::read(target_dir.join(p)).ok()) {
		let cooked = if cooked.ends_with(".qw") { mochi::script::ScriptSystem::compiled_script_key(&cooked) } else { cooked };
		if target_dir.join(&cooked).is_file() {
			push_file(mpak, target_dir, Path::new(&cooked), is_large(&cooked));
		}
	}

	if mochi_nav::scene_nav_settings(&doc).is_some() {
		let nav_rel = navmesh_path_for_scene(scene_rel);
		if target_dir.join(&nav_rel).is_file() {
			push_file(mpak, target_dir, Path::new(&nav_rel), false);
		}
	}

	mpak.push(scene_rel.replace('\\', "/"), scene_bytes);
}


const AUDIO_EXTENSIONS: [&str; 4] = ["wav", "ogg", "flac", "mp3"];

fn collect_audio_files(project_dir: &Path, dir: &Path, out: &mut Vec<std::path::PathBuf>) {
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
			collect_audio_files(project_dir, &path, out);
		} else if path
			.extension()
			.and_then(|e| e.to_str())
			.is_some_and(|e| AUDIO_EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
			&& let Ok(rel) = path.strip_prefix(project_dir)
		{
			out.push(rel.to_path_buf());
		}
	}
}


/// Meshes and textures are stored apart from the small files of a package.
/// Games never compile shaders: the engine shaders they need travel in the pak.
pub(crate) fn push_engine_shaders(mpak: &mut MPakWriter, formats: &[ShaderFormat]) {
	let entries = mochi::core::engine_shader_pak_entries(formats).unwrap_or_else(|e| exit_panic!("could not prepare the engine shaders: {e}"));
	for (path, code) in entries {
		mpak.push(path, code);
	}
}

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
