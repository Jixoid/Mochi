// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use clap::ValueEnum;
use mochi::core::ProjectConfig;
use mochi_files::masset_raw::{RawAsset, TextureCompression};
use mochi_files::mprefab_raw::RawPrefab;
use mochi_files::mscene_raw::RawScene;
use owo_colors::OwoColorize;

use crate::exit_panic;


#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, ValueEnum)]
pub enum TextureFormatArg {
	#[default]
	Bc7,
	Astc,
	None,
}

impl From<TextureFormatArg> for TextureCompression {
	fn from(arg: TextureFormatArg) -> Self {
		match arg {
			TextureFormatArg::Bc7 => TextureCompression::Bc7,
			TextureFormatArg::Astc => TextureCompression::Astc4x4,
			TextureFormatArg::None => TextureCompression::None,
		}
	}
}


#[derive(Clone, Copy, Debug)]
pub enum ScriptTarget<'a> {
	Host,
	Android {
		target: &'a str,
		ld_lld: &'a Path,
		runtime_so: &'a Path,
	},
}

pub struct CompileInfo {
	pub path: PathBuf,
	pub force: bool,
	pub texture_format: TextureFormatArg,
}

pub struct CompileStats {
	pub compiled_assets: usize,
	pub compiled_scenes: usize,
	pub compiled_prefabs: usize,
	pub copied_scripts: usize,
	pub skipped: usize,
}

impl CompileInfo {
	pub fn doit(self) {
		let proj_path = self
			.path
			.canonicalize()
			.unwrap_or_else(|e| exit_panic!("path could not resolved (`{}`): {e}", self.path.display()));

		let project_dir = ProjectConfig::find_project_root(proj_path.clone())
			.unwrap_or_else(|| exit_panic!("cannot find `mochi.ron` in `{}`", proj_path.display()));

		let stats = Self::compile_project_into(&project_dir, &project_dir.join("target"), self.force, self.texture_format.into());

		eprintln!(
			"{:>12} {} asset(s), {} scene(s), {} prefab(s), {} script(s) ({} up-to-date)",
			"Finished".green().bold(),
			stats.compiled_assets,
			stats.compiled_scenes,
			stats.compiled_prefabs,
			stats.copied_scripts,
			stats.skipped
		);
	}


	pub fn compile_project(project_dir: &Path, force: bool) -> CompileStats {
		Self::compile_project_into(project_dir, &project_dir.join("target"), force, TextureCompression::Bc7)
	}

	pub fn compile_project_into(project_dir: &Path, target_dir: &Path, force: bool, compression: TextureCompression) -> CompileStats {
		Self::compile_project_for_target(project_dir, target_dir, force, compression, ScriptTarget::Host)
	}

	pub fn compile_project_for_target(
		project_dir: &Path,
		target_dir: &Path,
		force: bool,
		compression: TextureCompression,
		script_target: ScriptTarget<'_>,
	) -> CompileStats {
		fs::create_dir_all(target_dir).unwrap_or_else(|e| exit_panic!("could not create target directory (`{}`): {e}", target_dir.display()));

		let mut massets = Vec::new();
		let mut mscenes = Vec::new();
		let mut mprefabs = Vec::new();
		let mut scripts = Vec::new();

		collect_sources(project_dir, project_dir, &mut massets, &mut mscenes, &mut mprefabs, &mut scripts);
		massets.sort();
		mscenes.sort();
		mprefabs.sort();
		scripts.sort();

		let mut stats = CompileStats {
			compiled_assets: 0,
			compiled_scenes: 0,
			compiled_prefabs: 0,
			copied_scripts: 0,
			skipped: 0,
		};

		// Assets (.masset.ron -> target/<rel>.masset)
		for src in &massets {
			let rel = src.strip_prefix(project_dir).unwrap_or(src);
			let out_rel = strip_ron_suffix(rel);
			let out_path = target_dir.join(&out_rel);

			if !force && is_up_to_date(src, &out_path) {
				stats.skipped += 1;
				continue;
			}

			eprintln!("{:>12} {}", "Compiling".cyan().bold(), out_rel.display());
			let bytes = RawAsset::compile_file_with_compression(project_dir, src, compression)
				.unwrap_or_else(|e| exit_panic!("failed to compile asset `{}`: {e}", rel.display()));
			write_output(&out_path, &bytes);
			stats.compiled_assets += 1;
		}

		// Scenes (.mscene.ron -> target/<rel>.mscene)
		for src in &mscenes {
			let rel = src.strip_prefix(project_dir).unwrap_or(src);
			let out_rel = strip_ron_suffix(rel);
			let out_path = target_dir.join(&out_rel);

			if !force && is_up_to_date(src, &out_path) && cooked_scene_is_current(&out_path) {
				stats.skipped += 1;
				continue;
			}

			eprintln!("{:>12} {}", "Compiling".cyan().bold(), out_rel.display());
			let bytes =
				RawScene::compile_file(project_dir, src).unwrap_or_else(|e| exit_panic!("failed to compile scene `{}`: {e}", rel.display()));
			write_output(&out_path, &bytes);
			stats.compiled_scenes += 1;
		}

		// Prefabs (.mprefab.ron -> target/<rel>.mprefab)
		for src in &mprefabs {
			let rel = src.strip_prefix(project_dir).unwrap_or(src);
			let out_rel = strip_ron_suffix(rel);
			let out_path = target_dir.join(&out_rel);

			if !force && is_up_to_date(src, &out_path) {
				stats.skipped += 1;
				continue;
			}

			eprintln!("{:>12} {}", "Compiling".cyan().bold(), out_rel.display());
			let bytes = RawPrefab::compile_file(project_dir, src)
				.unwrap_or_else(|e| exit_panic!("failed to compile prefab `{}`: {e}", rel.display()));
			write_output(&out_path, &bytes);
			stats.compiled_prefabs += 1;
		}

		// Scripts (.qw -> target/<rel>.so / .dll)
		let script_ext = match script_target {
			ScriptTarget::Android { .. } => "so",
			ScriptTarget::Host => std::env::consts::DLL_EXTENSION,
		};
		for src in &scripts {
			let rel = src.strip_prefix(project_dir).unwrap_or(src);
			let out_rel = rel.with_extension(script_ext);
			let out_path = target_dir.join(&out_rel);

			let up_to_date = match script_target {
				ScriptTarget::Android { runtime_so, .. } => is_up_to_date(src, &out_path) && is_up_to_date(runtime_so, &out_path),
				ScriptTarget::Host => is_up_to_date(src, &out_path),
			};
			if !force && up_to_date {
				stats.skipped += 1;
				continue;
			}

			if let Some(parent) = out_path.parent() {
				fs::create_dir_all(parent).unwrap_or_else(|e| exit_panic!("could not create directory `{}`: {e}", parent.display()));
			}

			eprintln!("{:>12} {}", "Compiling".cyan().bold(), out_rel.display());
			match script_target {
				ScriptTarget::Host => {
					mochi::script::qw::compile_qw_script(src, &out_path)
						.unwrap_or_else(|e| exit_panic!("failed to compile script `{}`: {e}", rel.display()));
				}
				ScriptTarget::Android {
					target,
					ld_lld,
					runtime_so,
				} => {
					let soname = mochi::script::ScriptSystem::android_script_lib_name(&rel.to_string_lossy());
					mochi::script::qw::compile_qw_script_for_android(src, &out_path, target, ld_lld, runtime_so, &soname)
						.unwrap_or_else(|e| exit_panic!("failed to compile Android script `{}`: {e}", rel.display()));
				}
			}
			stats.copied_scripts += 1;
		}

		stats
	}
}


fn collect_sources(
	project_dir: &Path,
	dir: &Path,
	massets: &mut Vec<PathBuf>,
	mscenes: &mut Vec<PathBuf>,
	mprefabs: &mut Vec<PathBuf>,
	scripts: &mut Vec<PathBuf>,
) {
	let entries = match fs::read_dir(dir) {
		Ok(e) => e,
		Err(err) => exit_panic!("could not read directory `{}`: {err}", dir.display()),
	};

	for entry in entries.flatten() {
		let path = entry.path();
		let file_name = entry.file_name();
		let name = file_name.to_string_lossy();

		if path.is_dir() {
			// target/ ve gizli dizinleri (.git vb.) atla
			if (dir == project_dir && name == "target") || name.starts_with('.') {
				continue;
			}
			collect_sources(project_dir, &path, massets, mscenes, mprefabs, scripts);
		} else if name.ends_with(".masset.ron") {
			massets.push(path);
		} else if name.ends_with(".mscene.ron") {
			mscenes.push(path);
		} else if name.ends_with(".mprefab.ron") {
			mprefabs.push(path);
		} else if name.ends_with(".qw") {
			scripts.push(path);
		}
	}
}

fn strip_ron_suffix(rel: &Path) -> PathBuf {
	let s = rel.to_string_lossy();
	if let Some(stripped) = s.strip_suffix(".ron") {
		PathBuf::from(stripped)
	} else {
		rel.to_path_buf()
	}
}

fn is_up_to_date(src: &Path, out: &Path) -> bool {
	let Ok(src_meta) = fs::metadata(src) else { return false };
	let Ok(out_meta) = fs::metadata(out) else { return false };
	let Ok(src_mtime) = src_meta.modified() else { return false };
	let Ok(out_mtime) = out_meta.modified() else { return false };
	out_mtime >= src_mtime && out_mtime <= SystemTime::now()
}

fn cooked_scene_is_current(out: &Path) -> bool {
	use std::io::Read;
	let mut header = [0u8; 34];
	fs::File::open(out).and_then(|mut f| f.read_exact(&mut header)).is_ok() && mochi_files::mscene::is_current_format(&header)
}

fn write_output(out_path: &Path, bytes: &[u8]) {
	if let Some(parent) = out_path.parent() {
		fs::create_dir_all(parent).unwrap_or_else(|e| exit_panic!("could not create directory `{}`: {e}", parent.display()));
	}
	fs::write(out_path, bytes).unwrap_or_else(|e| exit_panic!("could not write `{}`: {e}", out_path.display()));
}
