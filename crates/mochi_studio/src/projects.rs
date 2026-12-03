/*
	This file is part of QAOS

	This file is licensed under the GNU General Public License version 3 (GPL3).

	You should have received a copy of the GNU General Public License
	along with QAOS. If not, see <https://www.gnu.org/licenses/>.

	Copyright (c) 2025-2026 by Kadir Aydın.
*/


use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use mochi::except::{mochi_error, mochi_log};


#[derive(Clone, Debug)]
pub struct LaunchOptions {
	pub vsync: bool,
	pub validation: bool,
	pub mute: bool,
	pub frame_gen: bool,
}

impl Default for LaunchOptions {
	fn default() -> Self {
		Self {
			vsync: true,
			validation: false,
			mute: false,
			frame_gen: false,
		}
	}
}

#[derive(Clone, Debug)]
pub struct SceneEntry {
	pub title: String,
	pub project_dir: PathBuf,
	pub scene_path: PathBuf,
	pub display_path: String,
}


pub fn discover_scenes(workspace_root: &Path) -> Vec<SceneEntry> {
	let mut entries = Vec::new();

	// Scan current directory if it's a Mochi project
	if workspace_root.join("mochi.ron").is_file() {
		collect_project_scenes(workspace_root, workspace_root, &mut entries);
	}

	// Scan standard project folders
	for folder in ["projects", "test", "examples", "external_scenes"] {
		let dir = workspace_root.join(folder);
		if let Ok(read_dir) = fs::read_dir(&dir) {
			for item in read_dir.flatten() {
				let path = item.path();
				if path.is_dir() {
					collect_project_scenes(workspace_root, &path, &mut entries);
				}
			}
		}
	}

	entries.sort_by(|a, b| a.display_path.cmp(&b.display_path));
	entries
}


fn collect_project_scenes(workspace_root: &Path, project_dir: &Path, out: &mut Vec<SceneEntry>) {
	let project_name = read_project_name(&project_dir.join("mochi.ron")).unwrap_or_else(|| {
		project_dir
			.file_name()
			.and_then(|s| s.to_str())
			.map(humanize_name)
			.unwrap_or_else(|| "Mochi Projesi".to_string())
	});

	let mut scene_files = Vec::new();

	// Check scenes/ subdirectory
	let scenes_dir = project_dir.join("scenes");
	if let Ok(read_dir) = fs::read_dir(&scenes_dir) {
		for item in read_dir.flatten() {
			let path = item.path();
			if is_mscene(&path) {
				scene_files.push(path);
			}
		}
	}

	// Also check root of project_dir if no scenes found in scenes/
	if scene_files.is_empty()
		&& let Ok(read_dir) = fs::read_dir(project_dir)
	{
		for item in read_dir.flatten() {
			let path = item.path();
			if is_mscene(&path) {
				scene_files.push(path);
			}
		}
	}

	let multiple = scene_files.len() > 1;
	for scene_path in scene_files {
		let scene_stem = scene_path
			.file_name()
			.and_then(|s| s.to_str())
			.and_then(|s| s.strip_suffix(".mscene.ron"))
			.map(humanize_name)
			.unwrap_or_else(|| "Sahne".to_string());

		let title = if multiple {
			format!("{project_name} — {scene_stem}")
		} else {
			project_name.clone()
		};

		let display_path = scene_path
			.strip_prefix(workspace_root)
			.unwrap_or(&scene_path)
			.to_string_lossy()
			.replace('\\', "/");

		out.push(SceneEntry {
			title,
			project_dir: project_dir.to_path_buf(),
			scene_path,
			display_path,
		});
	}
}


fn is_mscene(path: &Path) -> bool {
	path.is_file()
		&& path
			.file_name()
			.and_then(|s| s.to_str())
			.is_some_and(|name| name.ends_with(".mscene.ron"))
}


fn read_project_name(mochi_ron: &Path) -> Option<String> {
	let content = fs::read_to_string(mochi_ron).ok()?;
	for line in content.lines() {
		let trimmed = line.trim();
		if let Some(rest) = trimmed.strip_prefix("name:") {
			let val = rest.trim().trim_end_matches(',').trim();
			if let Some(unquoted) = val.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
				return Some(unquoted.to_string());
			}
		}
	}
	None
}


fn humanize_name(raw: &str) -> String {
	raw
		.split(['_', '-'])
		.filter(|part| !part.is_empty())
		.map(|part| {
			let mut chars = part.chars();
			match chars.next() {
				Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
				None => String::new(),
			}
		})
		.collect::<Vec<_>>()
		.join(" ")
}


fn find_mochi_cli_binary() -> Option<PathBuf> {
	#[cfg(debug_assertions)]
	const CANDIDATES: &[&str] = &["mochi.debug", "mochi"];
	#[cfg(not(debug_assertions))]
	const CANDIDATES: &[&str] = &["mochi"];

	let suffix = std::env::consts::EXE_SUFFIX;

	if let Ok(exe) = std::env::current_exe()
		&& let Some(dir) = exe.parent()
	{
		for name in CANDIDATES {
			let candidate = dir.join(format!("{name}{suffix}"));
			if candidate.is_file() {
				return Some(candidate);
			}
		}
	}

	Some(PathBuf::from(CANDIDATES[0]))
}


pub fn launch_scene(entry: &SceneEntry, options: &LaunchOptions) {
	let Some(cli_bin) = find_mochi_cli_binary() else {
		mochi_error!("Mochi CLI çalıştırılabilir dosyası bulunamadı.");
		return;
	};

	mochi_log!("Başlatılıyor: {} ({})", entry.title, entry.display_path);

	let mut cmd = Command::new(cli_bin);
	cmd
		.arg("debug")
		.arg(&entry.project_dir)
		.arg("--scene")
		.arg(&entry.scene_path);

	if options.validation {
		cmd.arg("--validation");
	}

	if let Err(e) = cmd.spawn() {
		mochi_error!("Sahne başlatılamadı: {e}");
	}
}


#[cfg(not(target_os = "android"))]
pub fn export_android_apk(project_dir: &Path, project_name: &str) -> Result<PathBuf, String> {
	let cli_bin = find_mochi_cli_binary().ok_or_else(|| "Mochi CLI çalıştırılabilir dosyası bulunamadı.".to_string())?;

	let slug: String = project_name
		.chars()
		.map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '_' })
		.collect();
	let slug = slug.trim_matches('_');
	let apk_name = if slug.is_empty() { "mochi_game" } else { slug };
	let out_apk = project_dir.join("target").join(format!("{apk_name}.apk"));

	let output = Command::new(&cli_bin)
		.arg("export")
		.arg(project_dir)
		.arg("--target")
		.arg("android")
		.arg("-o")
		.arg(&out_apk)
		.output()
		.map_err(|e| format!("Mochi CLI çalıştırılamadı ({}): {e}", cli_bin.display()))?;

	if output.status.success() {
		Ok(out_apk)
	} else {
		let stderr = String::from_utf8_lossy(&output.stderr);
		let stdout = String::from_utf8_lossy(&output.stdout);
		let detail = if !stderr.trim().is_empty() {
			stderr.trim().to_string()
		} else {
			stdout.trim().to_string()
		};
		Err(format!("Android APK dışa aktarma başarısız: {detail}"))
	}
}


pub fn launch_editor(scene_path: &Path) {
	let exe = match std::env::current_exe() {
		Ok(path) => path,
		Err(e) => {
			mochi_error!("Çalıştırılabilir dosya bulunamadı: {e}");
			return;
		}
	};

	let mut cmd = Command::new(exe);
	cmd.arg("--scene").arg(scene_path);

	if let Err(e) = cmd.spawn() {
		mochi_error!("Editör penceresi başlatılamadı: {e}");
	}
}


pub fn launch_hub() {
	let exe = match std::env::current_exe() {
		Ok(path) => path,
		Err(e) => {
			mochi_error!("Çalıştırılabilir dosya bulunamadı: {e}");
			return;
		}
	};

	let mut cmd = Command::new(exe);

	if let Err(e) = cmd.spawn() {
		mochi_error!("Hub penceresi başlatılamadı: {e}");
	}
}


#[cfg(not(target_os = "android"))]
pub fn launch_project_settings(project_dir: &Path) -> Result<std::process::Child, String> {
	let exe = std::env::current_exe().map_err(|e| format!("Çalıştırılabilir dosya bulunamadı: {e}"))?;
	Command::new(exe)
		.arg("--project-settings")
		.arg(project_dir)
		.spawn()
		.map_err(|e| format!("Proje Ayarları penceresi başlatılamadı: {e}"))
}


pub fn init_project(
	base_dir: &Path,
	target_path: &str,
	name: &str,
	desc: &str,
	no_git: bool,
) -> Result<(String, PathBuf), String> {
	let trimmed_path = target_path.trim();
	let path = if trimmed_path.is_empty() {
		base_dir.to_path_buf()
	} else {
		let raw = PathBuf::from(trimmed_path);
		if raw.is_absolute() { raw } else { base_dir.join(raw) }
	};

	let name = Some(name.trim().to_string()).filter(|s| !s.is_empty());
	let desc = Some(desc.trim().to_string()).filter(|s| !s.is_empty());

	mochi_cli::init::InitInfo {
		path,
		name,
		desc,
		no_git,
	}
	.doit_safe()
}


pub fn create_project(base_dir: &Path, target_path: &str, name: &str, desc: &str, no_git: bool) -> Result<String, String> {
	let trimmed_path = target_path.trim();
	if trimmed_path.is_empty() {
		return Err("Hedef dizin boş olamaz.".to_string());
	}

	let (_, created_path) = init_project(base_dir, trimmed_path, name, desc, no_git)?;
	Ok(format!("Proje oluşturuldu: {}", created_path.display()))
}


#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn test_discover_workspace_scenes() {
		let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
		let workspace_root = manifest_dir.parent().unwrap().parent().unwrap();
		let scenes = discover_scenes(workspace_root);
		assert!(
			scenes.iter().any(|s| s.display_path.ends_with("physics_cubes.mscene.ron")),
			"Expected to discover physics_cubes.mscene.ron, found: {scenes:?}"
		);
	}

	#[test]
	fn test_create_project_in_process() {
		let unique = format!(
			"mochi_studio_proj_test_{}_{}",
			std::process::id(),
			std::time::SystemTime::now()
				.duration_since(std::time::UNIX_EPOCH)
				.unwrap()
				.as_nanos()
		);
		let base = std::env::temp_dir().join(unique);
		fs::create_dir_all(&base).unwrap();

		let res = create_project(&base, "my_game", "MyGame", "", true);
		assert!(res.is_ok(), "Expected create_project to succeed, got: {res:?}");
		assert!(base.join("my_game/mochi.ron").is_file());
		assert!(base.join("my_game/scenes/main.mscene.ron").is_file());
		assert!(base.join("my_game/scripts/main.qw").is_file());

		let _ = fs::remove_dir_all(&base);
	}
}
