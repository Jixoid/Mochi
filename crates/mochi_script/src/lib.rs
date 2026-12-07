// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with QW. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


pub mod api;
pub mod qw;

use std::collections::{HashMap, HashSet};
use std::path::Path;
use serde::{Deserialize, Serialize};
use mochi_input::Input;
use mochi_phi::{BodyHandle, PhysicsEvent, PhysicsWorld};
use mochi_scene::{RigidBodyComponent, Scene};
use hecs::Entity;
use mochi_except::*;
use qw::LoadedQwScript;
use api::ContextGuard;


#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScriptComponent {
	pub path: String,
	pub is_active: bool,
}

impl ScriptComponent {
	pub fn new(path: impl Into<String>) -> Self {
		Self {
			path: path.into(),
			is_active: true,
		}
	}
}

pub struct ScriptSystem {
	loaded_scripts: HashMap<String, LoadedQwScript>,
	started_entities: HashSet<Entity>,
	missing_reported: HashSet<String>,
}

impl ScriptSystem {
	pub fn new() -> Self {
		Self {
			loaded_scripts: HashMap::new(),
			started_entities: HashSet::new(),
			missing_reported: HashSet::new(),
		}
	}

	fn ensure_script_loaded(
		&mut self,
		path_str: &str,
		read_asset: &impl Fn(&str) -> Option<Vec<u8>>,
	) -> bool {
		let compiled_rel = Self::compiled_script_key(path_str);

		if !self.loaded_scripts.contains_key(path_str) {
			let path = Path::new(path_str);
			#[cfg(target_os = "android")]
			let loaded = {
				let native_lib = Self::android_script_lib_name(path_str);
				LoadedQwScript::load_compiled_file(Path::new(&native_lib)).or_else(|_| {
					if let Some(bytes) = read_asset(&compiled_rel) {
						LoadedQwScript::load_compiled_bytes(&compiled_rel, &bytes)
					} else {
						Err(format!("Android native script '{native_lib}' not found"))
					}
				})
			};
			#[cfg(not(target_os = "android"))]
			let loaded = if let Some(bytes) = read_asset(&compiled_rel) {
				LoadedQwScript::load_compiled_bytes(&compiled_rel, &bytes)
			} else if Path::new(&compiled_rel).is_file() {
				LoadedQwScript::load_compiled_file(Path::new(&compiled_rel))
			} else if path.is_file() && path.extension().and_then(|e| e.to_str()) == Some("qw") {
				LoadedQwScript::load(path)
			} else {
				if self.missing_reported.insert(path_str.to_string()) {
					mochi_error!("Script file not found: '{}' (also checked '{}')", path_str, compiled_rel);
				}
				return false;
			};

			let script = match loaded {
				Ok(s) => s,
				Err(err) => {
					mochi_error!("Failed to load script '{}': {err}", path_str);
					LoadedQwScript::empty(Path::new(path_str))
				}
			};
			self.loaded_scripts.insert(path_str.to_string(), script);
		}

		true
	}

	pub fn fixed_update(
		&mut self,
		scene: &mut Scene,
		physics: &mut PhysicsWorld,
		input: &Input,
		fixed_dt: f32,
		time: f32,
		read_asset: impl Fn(&str) -> Option<Vec<u8>>,
	) {
		self.started_entities.retain(|e| scene.world().contains(*e));

		let mut script_entities = Vec::new();
		for (entity, script) in scene.world().query::<&ScriptComponent>().iter() {
			if script.is_active {
				script_entities.push((entity, script.path.clone()));
			}
		}

		if script_entities.is_empty() {
			return;
		}

		let _guard = ContextGuard::new(scene.world_mut(), physics, input, time);

		for (entity, path_str) in script_entities {
			if !self.ensure_script_loaded(&path_str, &read_asset) {
				continue;
			}
			let Some(script) = self.loaded_scripts.get_mut(&path_str) else {
				continue;
			};

			let entity_bits = entity.to_bits().get();
			if !self.started_entities.contains(&entity) {
				script.call_start(entity_bits);
				self.started_entities.insert(entity);
			}

			script.call_fixed_update(entity_bits, fixed_dt);
		}
	}

	pub fn update(
		&mut self,
		scene: &mut Scene,
		physics: &mut PhysicsWorld,
		input: &Input,
		dt: f32,
		time: f32,
		read_asset: impl Fn(&str) -> Option<Vec<u8>>,
	) {
		self.started_entities.retain(|e| scene.world().contains(*e));

		// Collect entities with scripts to avoid borrow conflicts
		let mut script_entities = Vec::new();
		for (entity, script) in scene.world().query::<&ScriptComponent>().iter() {
			if script.is_active {
				script_entities.push((entity, script.path.clone()));
			}
		}

		if script_entities.is_empty() {
			return;
		}

		// Activate C-ABI context guard so QW functions can access the world, physics, and input
		let _guard = ContextGuard::new(scene.world_mut(), physics, input, time);

		for (entity, path_str) in script_entities {
			if !self.ensure_script_loaded(&path_str, &read_asset) {
				continue;
			}

			let Some(script) = self.loaded_scripts.get_mut(&path_str) else {
				continue;
			};

			if let Ok(true) = script.reload_if_changed() {
				mochi_log!("Hot-reloaded script '{}'", path_str);
			}

			let entity_bits = entity.to_bits().get();
			if !self.started_entities.contains(&entity) {
				script.call_start(entity_bits);
				self.started_entities.insert(entity);
			}

			script.call_update(entity_bits, dt);
		}
	}

	pub fn dispatch_physics_events(
		&mut self,
		scene: &mut Scene,
		physics: &mut PhysicsWorld,
		input: &Input,
		time: f32,
	) {
		let events = physics.events();
		if events.is_empty() {
			return;
		}

		// Map BodyHandle -> (Entity, Option<script_path>)
		let mut body_to_entity: HashMap<BodyHandle, (Entity, Option<String>)> = HashMap::new();
		for (entity, rb) in scene.world().query::<&RigidBodyComponent>().iter() {
			if rb.handle.is_valid() {
				let script_path = scene
					.world()
					.get::<&ScriptComponent>(entity)
					.ok()
					.filter(|s| s.is_active)
					.map(|s| s.path.clone());
				body_to_entity.insert(rb.handle, (entity, script_path));
			}
		}

		let _guard = ContextGuard::new(scene.world_mut(), physics, input, time);

		for ev in events {
			let (is_trigger, body_a, body_b) = match ev {
				PhysicsEvent::CollisionEnter { body_a, body_b } => (false, body_a, body_b),
				PhysicsEvent::TriggerEnter { body_a, body_b } => (true, body_a, body_b),
				PhysicsEvent::CollisionExit { .. } | PhysicsEvent::TriggerExit { .. } => continue,
			};

			let (Some((ent_a, path_a)), Some((ent_b, path_b))) = (body_to_entity.get(&body_a), body_to_entity.get(&body_b)) else {
				continue;
			};

			let bits_a = ent_a.to_bits().get();
			let bits_b = ent_b.to_bits().get();

			if let Some(p) = path_a
				&& let Some(script) = self.loaded_scripts.get(p)
			{
				if is_trigger {
					script.call_trigger_enter(bits_a, bits_b);
				} else {
					script.call_collision(bits_a, bits_b);
				}
			}

			if let Some(p) = path_b
				&& let Some(script) = self.loaded_scripts.get(p)
			{
				if is_trigger {
					script.call_trigger_enter(bits_b, bits_a);
				} else {
					script.call_collision(bits_b, bits_a);
				}
			}
		}
	}

	pub fn has_active_loaded_script(&self, scene: &Scene, entity: Entity) -> bool {
		let Ok(comp) = scene.world().get::<&ScriptComponent>(entity) else {
			return false;
		};
		if !comp.is_active {
			return false;
		}
		self
			.loaded_scripts
			.get(&comp.path)
			.is_some_and(|s| s.has_update() || s.has_fixed_update())
	}

	pub fn compiled_script_key(script_path: &str) -> String {
		let normalized = script_path.replace('\\', "/");
		let ext = std::env::consts::DLL_EXTENSION;
		if let Some(stem) = normalized.strip_suffix(".qw") {
			format!("{stem}.{ext}")
		} else {
			normalized
		}
	}

	/// Deterministic `lib/<abi>/libmochi_script_<slug>.so` filename for Android APK native-lib loading.
	pub fn android_script_lib_name(script_path: &str) -> String {
		let normalized = script_path.replace('\\', "/");
		let base = normalized
			.strip_suffix(".qw")
			.or_else(|| normalized.strip_suffix(".so"))
			.unwrap_or(&normalized);
		let mut slug = String::with_capacity(base.len());
		for ch in base.chars() {
			if ch.is_ascii_alphanumeric() {
				slug.push(ch.to_ascii_lowercase());
			} else if !slug.ends_with('_') && !slug.is_empty() {
				slug.push('_');
			}
		}
		let slug = slug.trim_matches('_');
		let slug = if slug.is_empty() { "script" } else { slug };
		format!("libmochi_script_{slug}.so")
	}
}

impl Default for ScriptSystem {
	fn default() -> Self {
		Self::new()
	}
}
