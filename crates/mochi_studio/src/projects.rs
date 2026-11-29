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

use mochi_except::{mochi_error, mochi_log};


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


pub fn launch_scene(entry: &SceneEntry, options: &LaunchOptions) {
	let exe = match std::env::current_exe() {
		Ok(path) => path,
		Err(e) => {
			mochi_error!("Çalıştırılabilir dosya bulunamadı: {e}");
			return;
		}
	};

	mochi_log!("Başlatılıyor: {} ({})", entry.title, entry.display_path);

	let mut cmd = Command::new(exe);
	cmd.arg("run").arg(&entry.project_dir).arg("--scene").arg(&entry.scene_path);

	if options.vsync {
		cmd.arg("--vsync");
	} else {
		cmd.arg("--no-vsync");
	}
	if options.validation {
		cmd.arg("--validation");
	}
	if options.mute {
		cmd.arg("--mute");
	}
	if options.frame_gen {
		cmd.arg("--fg");
	}

	if let Err(e) = cmd.spawn() {
		mochi_error!("Sahne başlatılamadı: {e}");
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
	cmd.arg("studio").arg("--scene").arg(scene_path);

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
	cmd.arg("studio");

	if let Err(e) = cmd.spawn() {
		mochi_error!("Hub penceresi başlatılamadı: {e}");
	}
}


pub fn init_project(
	base_dir: &Path,
	target_path: &str,
	name: &str,
	_desc: &str,
	no_git: bool,
	force: bool,
) -> Result<(String, PathBuf), String> {
	let trimmed_path = target_path.trim();
	let path = if trimmed_path.is_empty() {
		base_dir.to_path_buf()
	} else {
		let raw = PathBuf::from(trimmed_path);
		if raw.is_absolute() { raw } else { base_dir.join(raw) }
	};

	if !path.exists() {
		fs::create_dir_all(&path).map_err(|e| format!("Hedef dizin oluşturulamadı ({}): {e}", path.display()))?;
	}
	if !path.is_dir() {
		return Err(format!("Hedef yol bir dizin değil: {}", path.display()));
	}

	let is_not_empty = fs::read_dir(&path)
		.map_err(|e| format!("Hedef dizin okunamadı: {e}"))?
		.next()
		.is_some();
	if is_not_empty && !force {
		return Err("Hedef dizin boş değil.".to_string());
	}

	let trimmed_name = name.trim();
	let proj_name = if trimmed_name.is_empty() {
		path
			.canonicalize()
			.ok()
			.and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string()))
			.unwrap_or_else(|| "MyGame".to_string())
	} else {
		trimmed_name.to_string()
	};

	// 1. Write mochi.ron
	let mochi_conf = format!(
		r#"ProjectConfig(
	name: "{proj_name}",
	version: "0.1.0",
	window: WindowConfig(
		title: "{proj_name}",
		width: 1280,
		height: 720,
		vsync: true,
	),
	rendering: RenderingConfig(
		clear_color: (0.1, 0.15, 0.25, 1.0),
	),
	scene: SceneConfig(
		start_scene: "scenes/main.mscene.ron",
	),
)
"#
	);
	fs::write(path.join("mochi.ron"), mochi_conf).map_err(|e| format!("mochi.ron yazılamadı: {e}"))?;

	// 2. Create scenes/ directory with minimal template scene
	let scenes_dir = path.join("scenes");
	fs::create_dir_all(&scenes_dir).map_err(|e| format!("scenes dizini oluşturulamadı: {e}"))?;

	let main_scene = r#"SceneAsset(
	name: "MainScene",
	entities: [
		EntityDesc(
			name: Some("MainCamera"),
			transform: Some(TransformDesc(
				translation: (0.0, 1.5, 4.0),
			)),
			camera: Some(CameraDesc(
				fov_deg: 60.0,
				near: 0.1,
				far: 1000.0,
				is_active: true,
				clear_color: (0.04, 0.05, 0.08, 1.0),
			)),
			script: Some(ScriptDesc(
				path: "scripts/main.qw",
				is_active: true,
			)),
		),
		EntityDesc(
			name: Some("DirectionalLight"),
			transform: Some(TransformDesc(
				translation: (0.0, 10.0, 0.0),
			)),
			directional_light: Some(DirectionalLightDesc(
				color: (1.0, 0.95, 0.9),
				intensity: 1.0,
				direction: (0.5, -1.0, 0.3),
				cast_shadows: true,
			)),
		),
	],
)
"#;
	fs::write(scenes_dir.join("main.mscene.ron"), main_scene).map_err(|e| format!("main.mscene.ron yazılamadı: {e}"))?;

	// 3. Create scripts/ directory with main.qw
	let scripts_dir = path.join("scripts");
	fs::create_dir_all(&scripts_dir).map_err(|e| format!("scripts dizini oluşturulamadı: {e}"))?;

	let main_qw = r#"use mochi::*;

![C, export]
pub fun on_start(entity: u64) {
	// Called once when entity is initialized
}

![C, export]
pub fun on_update(entity: u64, dt: f32) {
	// Called every frame
}
"#;
	fs::write(scripts_dir.join("main.qw"), main_qw).map_err(|e| format!("main.qw yazılamadı: {e}"))?;

	// 4. Git init (silently skipped if git is not installed)
	if !no_git {
		let _ = fs::write(path.join(".gitignore"), "/target\n*.so\n");
		match Command::new("git").arg("-C").arg(&path).args(["init", "-q"]).status() {
			Ok(status) if !status.success() => {
				return Err("git deposu başlatılamadı.".to_string());
			}
			Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
			Err(e) => return Err(format!("git başlatılamadı: {e}")),
			Ok(_) => {}
		}
	}

	Ok((proj_name, path))
}


pub fn create_project(base_dir: &Path, target_path: &str, name: &str, desc: &str, no_git: bool) -> Result<String, String> {
	let trimmed_path = target_path.trim();
	if trimmed_path.is_empty() {
		return Err("Hedef dizin boş olamaz.".to_string());
	}

	let (_, created_path) = init_project(base_dir, trimmed_path, name, desc, no_git, false)?;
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
