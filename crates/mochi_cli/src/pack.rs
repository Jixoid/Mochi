// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with QW. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use std::fs;
use std::path::{Path, PathBuf};

use mochi::core::ProjectConfig;
use mochi_files::mpak::MPakWriter;
use mochi_files::mscene::MSceneReader;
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

		if let Some(parent) = self.output.parent()
			&& !parent.as_os_str().is_empty()
		{
			fs::create_dir_all(parent)
				.unwrap_or_else(|e| exit_panic!("could not create output directory (`{}`): {e}", parent.display()));
		}

		fs::write(&self.output, mpak.save())
			.unwrap_or_else(|e| exit_panic!("could not write file (`{}`): {e}", self.output.display()));

		eprintln!("{:>12}", "Finished".green().bold());
	}
}


fn pack_compiled_scene(mpak: &mut MPakWriter, target_dir: &Path, scene_rel: &str) {
	let scene_path = target_dir.join(scene_rel);
	let scene_bytes = fs::read(&scene_path)
		.unwrap_or_else(|e| exit_panic!("could not read compiled scene `{}`: {e}", scene_path.display()));

	let reader = MSceneReader::load(&scene_bytes)
		.unwrap_or_else(|e| exit_panic!("invalid compiled scene `{}`: {e}", scene_path.display()));

	for asset_rel in &reader.data().assets {
		push_file(mpak, target_dir, Path::new(asset_rel), true);
	}

	for script_rel in &reader.data().scripts {
		let compiled_rel = mochi::script::ScriptSystem::compiled_script_key(script_rel);
		push_file(mpak, target_dir, Path::new(&compiled_rel), false);
	}

	mpak.push(scene_rel.replace('\\', "/"), scene_bytes);
}


fn push_file(mpak: &mut MPakWriter, base_dir: &Path, rel_path: &Path, huge: bool) {
	let full = base_dir.join(rel_path);
	let content = fs::read(&full)
		.unwrap_or_else(|e| exit_panic!("could not read file (`{}`): {e}", full.display()));

	let key = rel_path.to_string_lossy().replace('\\', "/");
	if huge {
		mpak.push_huge(key, content);
	} else {
		mpak.push(key, content);
	}
}
