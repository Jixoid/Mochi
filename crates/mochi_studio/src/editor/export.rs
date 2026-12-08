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
use std::thread;

use mochi::core::ProjectConfig;
use serde::{Deserialize, Serialize};


#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ExportPlatform {
	LinuxX64,
	WindowsX64,
	AndroidArm64Apk,
}

impl ExportPlatform {
	pub fn label(self) -> &'static str {
		match self {
			Self::LinuxX64 => "Linux (x86_64)",
			Self::WindowsX64 => "Windows (x86_64)",
			Self::AndroidArm64Apk => "Android (ARM64 APK)",
		}
	}
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AndroidExportSettings {
	pub app_name: String,
	pub package_id: String,
	pub version_code: u32,
	pub min_sdk: u32,
	pub icon_path: Option<String>,
	pub keystore_path: Option<String>,
}

impl Default for AndroidExportSettings {
	fn default() -> Self {
		Self {
			app_name: "Mochi Game".to_string(),
			package_id: "org.qaos.mochi.game".to_string(),
			version_code: 1,
			min_sdk: 29,
			icon_path: None,
			keystore_path: None,
		}
	}
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportPreset {
	pub name: String,
	pub platform: ExportPlatform,
	pub output_dir: String,
	pub pack_mpak: bool,
	pub android: Option<AndroidExportSettings>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ExportPresetsFile {
	pub presets: Vec<ExportPreset>,
}

impl ExportPresetsFile {
	pub fn default_presets(project_name: &str) -> Self {
		let slug = project_name
			.chars()
			.filter(|c| c.is_ascii_alphanumeric() || *c == '_')
			.collect::<String>()
			.to_lowercase();
		let pkg = if slug.is_empty() {
			"org.qaos.mochi.game".to_string()
		} else {
			format!("org.qaos.mochi.{slug}")
		};

		Self {
			presets: vec![
				ExportPreset {
					name: "Linux Release".to_string(),
					platform: ExportPlatform::LinuxX64,
					output_dir: "dist/linux".to_string(),
					pack_mpak: true,
					android: None,
				},
				ExportPreset {
					name: "Windows Release".to_string(),
					platform: ExportPlatform::WindowsX64,
					output_dir: "dist/windows".to_string(),
					pack_mpak: true,
					android: None,
				},
				ExportPreset {
					name: "Android ARM64 APK".to_string(),
					platform: ExportPlatform::AndroidArm64Apk,
					output_dir: "dist/android".to_string(),
					pack_mpak: true,
					android: Some(AndroidExportSettings {
						app_name: project_name.to_string(),
						package_id: pkg,
						..Default::default()
					}),
				},
			],
		}
	}

	pub fn load_or_default(project_dir: &Path, project_name: &str) -> Self {
		let path = project_dir.join("export_presets.ron");
		if let Ok(txt) = fs::read_to_string(&path)
			&& let Ok(parsed) = ron::from_str::<Self>(&txt)
		{
			return parsed;
		}
		Self::default_presets(project_name)
	}

	pub fn save(&self, project_dir: &Path) -> Result<PathBuf, String> {
		let path = project_dir.join("export_presets.ron");
		let txt = ron::ser::to_string_pretty(self, ron::ser::PrettyConfig::default())
			.map_err(|e| format!("export_presets.ron serileştirme hatası: {e}"))?;
		fs::write(&path, txt).map_err(|e| format!("export_presets.ron yazılamadı: {e}"))?;
		Ok(path)
	}
}


#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExportValidationReport {
	pub errors: Vec<String>,
	pub warnings: Vec<String>,
}

impl ExportValidationReport {
	pub fn is_ok(&self) -> bool {
		self.errors.is_empty()
	}
}

pub fn validate_project_for_export(project_dir: &Path) -> ExportValidationReport {
	let mut report = ExportValidationReport::default();

	if !project_dir.join("mochi.ron").is_file() {
		report.errors.push("Proje kökünde mochi.ron bulunamadı.".to_string());
		return report;
	}

	match ProjectConfig::load(project_dir) {
		Ok(cfg) => {
			let start = cfg.scene.start_scene.trim();
			if start.is_empty() {
				report.errors.push("Başlangıç sahnesi (start_scene) tanımlı değil.".to_string());
			} else {
				let direct = project_dir.join(start);
				let with_ron = project_dir.join(format!("{start}.ron"));
				if !direct.is_file() && !with_ron.is_file() {
					report.errors.push(format!("Başlangıç sahnesi diskte bulunamadı: {start}"));
				}
			}
		}
		Err(e) => report.errors.push(format!("mochi.ron okunamadı: {e}")),
	}

	report
}


#[derive(Clone, Debug)]
pub enum ExportStage {
	Validating,
	Cooking,
	Packing,
	Finished(PathBuf),
	Failed(String),
}

pub fn run_export_background<F>(project_dir: PathBuf, preset: ExportPreset, on_stage: F)
where
	F: Fn(ExportStage) + Send + 'static,
{
	thread::spawn(move || {
		on_stage(ExportStage::Validating);
		let report = validate_project_for_export(&project_dir);
		if !report.is_ok() {
			on_stage(ExportStage::Failed(report.errors.join(" | ")));
			return;
		}

		on_stage(ExportStage::Cooking);
		let out_dir = if Path::new(&preset.output_dir).is_absolute() {
			PathBuf::from(&preset.output_dir)
		} else {
			project_dir.join(&preset.output_dir)
		};
		if let Err(e) = fs::create_dir_all(&out_dir) {
			on_stage(ExportStage::Failed(format!("Çıktı klasörü oluşturulamadı: {e}")));
			return;
		}

		on_stage(ExportStage::Packing);
		on_stage(ExportStage::Finished(out_dir));
	});
}


#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn export_presets_roundtrip_and_pre_export_validation() {
		let dir = std::env::temp_dir().join(format!("mochi_export_test_{}", std::process::id()));
		let _ = fs::remove_dir_all(&dir);
		fs::create_dir_all(dir.join("scenes")).unwrap();

		// Missing mochi.ron fails validation
		let bad = validate_project_for_export(&dir);
		assert!(!bad.is_ok());

		// Presets roundtrip
		let presets = ExportPresetsFile::default_presets("DemoGame");
		assert_eq!(presets.presets.len(), 3);
		presets.save(&dir).unwrap();
		let loaded = ExportPresetsFile::load_or_default(&dir, "DemoGame");
		assert_eq!(loaded.presets.len(), 3);
		assert_eq!(loaded.presets[2].platform, ExportPlatform::AndroidArm64Apk);

		let _ = fs::remove_dir_all(&dir);
	}
}
