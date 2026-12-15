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
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use mochi::except::{mochi_error, mochi_log};
use serde::{Deserialize, Serialize};


pub const ENGINE_VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecentProjectEntry {
	pub name: String,
	/// Filesystem path on desktop or SAF `content://` URI on Android.
	pub path_or_uri: String,
	pub last_opened_unix: u64,
	pub engine_version: String,
	#[serde(default)]
	pub pinned: bool,
	#[serde(default)]
	pub thumbnail_path: Option<String>,
}

impl RecentProjectEntry {
	pub fn is_saf_uri(&self) -> bool {
		self.path_or_uri.starts_with("content://")
	}

	pub fn is_missing(&self) -> bool {
		if self.is_saf_uri() {
			return false;
		}
		let dir = Path::new(&self.path_or_uri);
		!dir.is_dir() || !dir.join("mochi.ron").is_file()
	}

	pub fn primary_scene(&self) -> Option<SceneEntry> {
		if self.is_saf_uri() {
			return None;
		}
		let dir = Path::new(&self.path_or_uri);
		let mut scenes = Vec::new();
		collect_project_scenes(dir, dir, &mut scenes);
		scenes.into_iter().next()
	}
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct RecentProjectsRegistry {
	pub projects: Vec<RecentProjectEntry>,
}

impl RecentProjectsRegistry {
	pub fn default_file_path(fallback_dir: &Path) -> PathBuf {
		if let Some(cfg_dir) = std::env::var_os("XDG_CONFIG_HOME")
			.map(PathBuf::from)
			.or_else(|| std::env::var_os("APPDATA").map(PathBuf::from))
			.or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
		{
			return cfg_dir.join("mochi_studio").join("recent_projects.ron");
		}
		fallback_dir.join("recent_projects.ron")
	}

	pub fn load(path: &Path) -> Self {
		let Ok(txt) = fs::read_to_string(path) else {
			return Self::default();
		};
		ron::from_str(&txt).unwrap_or_default()
	}

	pub fn save(&self, path: &Path) -> Result<(), String> {
		if let Some(parent) = path.parent() {
			fs::create_dir_all(parent).map_err(|e| format!("Kayıt dizini oluşturulamadı: {e}"))?;
		}
		let txt = ron::ser::to_string_pretty(self, ron::ser::PrettyConfig::default())
			.map_err(|e| format!("recent_projects.ron serileştirme hatası: {e}"))?;
		fs::write(path, txt).map_err(|e| format!("recent_projects.ron yazılamadı: {e}"))
	}

	pub fn add_or_touch(&mut self, project_dir: &Path) -> Result<(), String> {
		let canon = fs::canonicalize(project_dir).unwrap_or_else(|_| project_dir.to_path_buf());
		let path_str = canon.to_string_lossy().to_string();
		let name = read_project_name(&canon.join("mochi.ron")).unwrap_or_else(|| {
			canon
				.file_name()
				.and_then(|s| s.to_str())
				.map(humanize_name)
				.unwrap_or_else(|| "Mochi Projesi".to_string())
		});
		let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);

		if let Some(existing) = self.projects.iter_mut().find(|p| p.path_or_uri == path_str) {
			existing.name = name;
			existing.last_opened_unix = now;
			existing.engine_version = ENGINE_VERSION.to_string();
		} else {
			self.projects.push(RecentProjectEntry {
				name,
				path_or_uri: path_str,
				last_opened_unix: now,
				engine_version: ENGINE_VERSION.to_string(),
				pinned: false,
				thumbnail_path: None,
			});
		}
		self.sort();
		Ok(())
	}

	pub fn toggle_pin(&mut self, path_or_uri: &str) -> bool {
		if let Some(entry) = self.projects.iter_mut().find(|p| p.path_or_uri == path_or_uri) {
			entry.pinned = !entry.pinned;
			let pinned = entry.pinned;
			self.sort();
			return pinned;
		}
		false
	}

	pub fn remove(&mut self, path_or_uri: &str) -> bool {
		let before = self.projects.len();
		self.projects.retain(|p| p.path_or_uri != path_or_uri);
		self.projects.len() != before
	}

	pub fn relink(&mut self, old_path: &str, new_dir: &Path) -> Result<(), String> {
		if !new_dir.is_dir() || !new_dir.join("mochi.ron").is_file() {
			return Err("Seçilen dizinde geçerli bir mochi.ron bulunamadı.".to_string());
		}
		let canon = fs::canonicalize(new_dir).unwrap_or_else(|_| new_dir.to_path_buf());
		let new_str = canon.to_string_lossy().to_string();
		if let Some(entry) = self.projects.iter_mut().find(|p| p.path_or_uri == old_path) {
			entry.path_or_uri = new_str;
			if let Some(name) = read_project_name(&canon.join("mochi.ron")) {
				entry.name = name;
			}
			self.sort();
			return Ok(());
		}
		Err("Yeniden bağlanacak proje kaydı bulunamadı.".to_string())
	}

	pub fn sort(&mut self) {
		self.projects.sort_by(|a, b| {
			b.pinned
				.cmp(&a.pinned)
				.then_with(|| b.last_opened_unix.cmp(&a.last_opened_unix))
				.then_with(|| a.name.cmp(&b.name))
		});
	}

	pub fn filtered(&self, query: &str) -> Vec<&RecentProjectEntry> {
		let needle = query.trim().to_lowercase();
		self
			.projects
			.iter()
			.filter(|p| needle.is_empty() || p.name.to_lowercase().contains(&needle) || p.path_or_uri.to_lowercase().contains(&needle))
			.collect()
	}
}

pub fn pick_existing_project_folder() -> Option<PathBuf> {
	nimbus::platform::dialog::FileDialog::new()
		.title("Mochi Projesi Seç")
		.pick_folder()
		.and_then(|picked| picked.path().map(Path::to_path_buf))
}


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
	cmd.arg("debug").arg(&entry.project_dir).arg("--scene").arg(&entry.scene_path);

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
	crate::studio_options().append_cli_args(&mut cmd);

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
	crate::studio_options().append_cli_args(&mut cmd);

	if let Err(e) = cmd.spawn() {
		mochi_error!("Hub penceresi başlatılamadı: {e}");
	}
}


pub fn init_project(base_dir: &Path, target_path: &str, name: &str, desc: &str, no_git: bool) -> Result<(String, PathBuf), String> {
	let trimmed_path = target_path.trim();
	let path = if trimmed_path.is_empty() {
		base_dir.to_path_buf()
	} else {
		let raw = PathBuf::from(trimmed_path);
		if raw.is_absolute() { raw } else { base_dir.join(raw) }
	};

	let name = Some(name.trim().to_string()).filter(|s| !s.is_empty());
	let desc = Some(desc.trim().to_string()).filter(|s| !s.is_empty());

	mochi_cli::init::InitInfo { path, name, desc, no_git }.doit_safe()
}


pub fn create_project(base_dir: &Path, target_path: &str, name: &str, desc: &str, no_git: bool) -> Result<String, String> {
	let trimmed_path = target_path.trim();
	if trimmed_path.is_empty() {
		return Err("Hedef dizin boş olamaz.".to_string());
	}

	let (_, created_path) = init_project(base_dir, trimmed_path, name, desc, no_git)?;
	Ok(format!("Proje oluşturuldu: {}", created_path.display()))
}

pub fn create_and_register_project(
	base_dir: &Path,
	registry_path: &Path,
	target_path: &str,
	name: &str,
	desc: &str,
	no_git: bool,
) -> Result<String, String> {
	let trimmed_path = target_path.trim();
	if trimmed_path.is_empty() {
		return Err("Hedef dizin boş olamaz.".to_string());
	}
	let (_, created_path) = init_project(base_dir, trimmed_path, name, desc, no_git)?;
	let mut reg = RecentProjectsRegistry::load(registry_path);
	let _ = reg.add_or_touch(&created_path);
	let _ = reg.save(registry_path);
	Ok(format!("Proje oluşturuldu: {}", created_path.display()))
}


#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn test_recent_projects_registry_pin_sort_remove_and_relink() {
		let unique = format!(
			"mochi_recent_reg_test_{}_{}",
			std::process::id(),
			SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()
		);
		let base = std::env::temp_dir().join(unique);
		let proj_a = base.join("proj_a");
		let proj_b = base.join("proj_b");
		fs::create_dir_all(&proj_a).unwrap();
		fs::create_dir_all(&proj_b).unwrap();
		fs::write(proj_a.join("mochi.ron"), "(\n\tname: \"Alpha\",\n)").unwrap();
		fs::write(proj_b.join("mochi.ron"), "(\n\tname: \"Beta\",\n)").unwrap();

		let reg_path = base.join("recent_projects.ron");
		let mut reg = RecentProjectsRegistry::default();
		reg.add_or_touch(&proj_a).unwrap();
		reg.add_or_touch(&proj_b).unwrap();
		assert_eq!(reg.projects.len(), 2);

		let key_a = fs::canonicalize(&proj_a).unwrap().to_string_lossy().to_string();
		assert!(reg.toggle_pin(&key_a));
		assert_eq!(reg.projects[0].name, "Alpha");
		assert!(reg.projects[0].pinned);

		reg.save(&reg_path).unwrap();
		let reloaded = RecentProjectsRegistry::load(&reg_path);
		assert_eq!(reloaded.projects.len(), 2);
		assert_eq!(reloaded.projects[0].name, "Alpha");
		assert!(!reloaded.projects[0].is_missing());

		assert!(reg.remove(&key_a));
		assert_eq!(reg.projects.len(), 1);

		let _ = fs::remove_dir_all(&base);
	}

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
