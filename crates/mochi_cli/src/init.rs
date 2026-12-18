// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::{fs, path::PathBuf, process::Command};
use owo_colors::OwoColorize;

use mochi::project::ProjectConfig;
use mochi::ecs::{Component, EntityId, Environment, LocalTransform, Name};
use mochi::math::Vec3;
use mochi::reflect::Value;
use mochi::rendering::{Camera, DirectionalLight};
use mochi::script::ScriptComponent;
use mochi_files::document::{Document, EntityDocument};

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
			window: mochi::project::WindowConfig {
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

		let main_scene = starter_scene().to_text();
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


fn component<T: Component>(c: T) -> (String, Value) {
	(T::NAME.to_string(), c.to_value().minimal(&T::default().to_value()))
}

fn entity(components: Vec<(String, Value)>) -> EntityDocument {
	EntityDocument {
		id: Some(EntityId::new().raw()),
		components,
		..Default::default()
	}
}

/// The scene of a new project: environment, a camera running `scripts/main.qw`, and a sun.
fn starter_scene() -> Document {
	Document {
		entities: vec![
			entity(vec![component(Name::new("Environment")), component(Environment)]),
			entity(vec![
				component(Name::new("MainCamera")),
				component(LocalTransform::new(Vec3::new(0.0, 1.5, 4.0))),
				component(Camera::default()),
				component(ScriptComponent::new("scripts/main.qw")),
			]),
			entity(vec![
				component(Name::new("Sun")),
				component(LocalTransform::new(Vec3::new(0.0, 10.0, 0.0))),
				component(DirectionalLight {
					color: Vec3::new(1.0, 0.95, 0.9),
					direction: Vec3::new(0.5, -1.0, 0.3),
					..Default::default()
				}),
			]),
		],
	}
}
