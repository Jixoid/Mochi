// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use std::{fs, path::PathBuf, process::Command};
use owo_colors::OwoColorize;

use mochi::core::ProjectConfig;
use mochi_files::mscene_raw::{RawComponent, RawEntity, RawScene, RawTransform};

use crate::exit_panic;


pub struct InitInfo {
	pub path: PathBuf,
	pub name: Option<String>,
	#[allow(unused)]
	pub desc: Option<String>,

	pub no_git: bool,
}

impl InitInfo {
	pub fn doit_safe(self) -> Result<(String, PathBuf), String> {
		if !self.path.exists() {
			fs::create_dir_all(&self.path).map_err(|e| format!("folder could not be created (\"{}\"): {e}", self.path.display()))?;
		}

		if !self.path.is_dir() {
			return Err(format!("the target path is not a directory: {}", self.path.display()));
		}

		let is_not_empty = fs::read_dir(&self.path)
			.map_err(|e| format!("target directory could not be read (\"{}\"): {e}", self.path.display()))?
			.next()
			.is_some();
		if is_not_empty {
			return Err(format!("the target directory is not empty: {}", self.path.display()));
		}

		let proj_name = self
			.name
			.map(|n| n.trim().to_string())
			.filter(|n| !n.is_empty())
			.unwrap_or_else(|| {
				self
					.path
					.canonicalize()
					.ok()
					.and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string()))
					.unwrap_or_else(|| "MyGame".to_string())
			});


		// Mochi Config
		let mochi_conf = ron::to_string(&ProjectConfig {
			name: proj_name.clone(),
			window: mochi::core::WindowConfig {
				title: proj_name.clone(),
				..Default::default()
			},
			..Default::default()
		})
		.map_err(|e| format!("cannot serialize config for '{}': {e}", self.path.display()))?;

		fs::write(self.path.join("mochi.ron"), mochi_conf).map_err(|e| format!("could not write mochi config: {e}"))?;


		// Scenes
		let scenes_dir = self.path.join("scenes");
		fs::create_dir_all(&scenes_dir).map_err(|e| format!("the 'scenes/' directory could not be created: {e}"))?;

		let main_scene = ron::ser::to_string_pretty(
			&RawScene {
				name: "MainScene".into(),
				entities: vec![
					RawEntity {
						name: "MainCamera".into(),
						transform: RawTransform {
							translation: [0.0, 1.5, 4.0],
							..Default::default()
						},
						components: vec![
							RawComponent::Camera {
								fov_deg: 60.0,
								near: 0.1,
								far: 1000.0,
								is_active: true,
								clear_color: [0.04, 0.05, 0.08, 1.0],
							},
							RawComponent::Script {
								path: "scripts/main.qw".into(),
								is_active: true,
							},
						],
						..Default::default()
					},
					RawEntity {
						name: "DirectionalLight".into(),
						transform: RawTransform {
							translation: [0.0, 10.0, 0.0],
							..Default::default()
						},
						components: vec![RawComponent::DirectionalLight {
							color: [1.0, 0.95, 0.9],
							intensity: 1.0,
							direction: [0.5, -1.0, 0.3],
							cast_shadows: true,
						}],
						..Default::default()
					},
				],
				..Default::default()
			},
			ron::ser::PrettyConfig::default(),
		)
		.map_err(|e| format!("cannot serialize scene for '{}': {e}", self.path.display()))?;

		fs::write(scenes_dir.join("main.mscene.ron"), main_scene)
			.map_err(|e| format!("the 'scenes/main.mscene.ron' file could not be written: {e}"))?;


		// Create scripts/ directory with main.qw
		let scripts_dir = self.path.join("scripts");
		fs::create_dir_all(&scripts_dir).map_err(|e| format!("the 'scripts/' directory could not be created: {e}"))?;

		let main_qw = r#"use mochi::*;


/// State of this script, one instance per entity.
pub struct Main {
	pub elapsed: f32;
}

![C, export]
pub fun mochi_size() -> usize { ret core::size_of::<Main>(); }

![C, export]
pub fun mochi_align() -> usize { ret core::align_of::<Main>(); }

![C, export]
pub fun mochi_init(this: &mut Main, entity: u64) {
	// Called when the instance is created: initialize the state
	this.^ = Main{ elapsed: 0.0 };
}

![C, export]
pub fun on_start(this: &mut Main, entity: u64) {
	// Called once before the first update
}

![C, export]
pub fun on_update(this: &mut Main, entity: u64, dt: f32) {
	// Called every frame
	this.elapsed += dt;
}
"#;

		fs::write(scripts_dir.join("main.qw"), main_qw).map_err(|e| format!("the 'scripts/main.qw' file could not be written: {e}"))?;

		// Git init
		if !self.no_git {
			let _ = fs::write(self.path.join(".gitignore"), "/target\n*.so\n");
			match Command::new("git").arg("-C").arg(&self.path).args(["init", "-q"]).status() {
				Ok(status) if !status.success() => {
					return Err("failed to initialize git repository".to_string());
				}
				Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
				Err(e) => return Err(format!("failed to initialize git repository: {e}")),
				Ok(_) => {}
			}
		}

		Ok((proj_name, self.path))
	}

	pub fn doit(self) {
		if let Err(e) = self.doit_safe() {
			exit_panic!("{e}");
		}

		eprintln!("{:>12}", "Finished".green().bold());
	}
}
