// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


pub mod api;
mod engine_vmt;
mod instance;
mod link;
pub mod qw;
mod tween;
mod vars;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;
use serde::{Deserialize, Serialize};
use mochi_input::Input;
use mochi_phi::PhysicsEvent;
use mochi_ecs::{InactiveInHierarchy, Parent, Scene};
use mochi_physics::Physics;
use hecs::Entity;
use mochi_except::*;
use qw::{ContactKind, ScriptModule};
use instance::ScriptInstance;
use api::ContextGuard;

pub use link::{EngineCommand, EngineLink, EngineStatus};
pub use tween::*;
pub use vars::ScriptVars;


/// One script attached to an entity.
#[derive(mochi_reflect::Reflect, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScriptSlot {
	#[reflect(asset = "script")]
	pub path: String,
	pub is_active: bool,
}

impl Default for ScriptSlot {
	fn default() -> Self {
		Self::new("")
	}
}

impl ScriptSlot {
	pub fn new(path: impl Into<String>) -> Self {
		Self {
			path: path.into(),
			is_active: true,
		}
	}
}

/// The QW scripts of an entity, run in order.
#[derive(mochi_ecs::Component, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[component(name = "Scripts", category = "Scripting")]
pub struct ScriptComponent {
	pub slots: Vec<ScriptSlot>,
}

impl ScriptComponent {
	pub fn new(path: impl Into<String>) -> Self {
		Self {
			slots: vec![ScriptSlot::new(path)],
		}
	}

	pub fn push(&mut self, slot: ScriptSlot) {
		self.slots.push(slot);
	}
}


struct ModuleEntry {
	module: Option<Arc<ScriptModule>>,
	watch: Option<(PathBuf, SystemTime)>,
}

const MAX_DESPAWN_ROUNDS: usize = 16;


/// Registers the components defined in this crate.
pub fn register(registry: &mut mochi_ecs::ComponentRegistry) {
	registry.register::<ScriptComponent>();
}


pub struct ScriptSystem {
	modules: HashMap<String, ModuleEntry>,
	instances: HashMap<Entity, Vec<Option<ScriptInstance>>>,
	link: EngineLink,
}

impl ScriptSystem {
	pub fn new() -> Self {
		Self {
			modules: HashMap::new(),
			instances: HashMap::new(),
			link: EngineLink::default(),
		}
	}

	/// The requests the scripts made and the engine status they read.
	pub fn link(&self) -> &EngineLink {
		&self.link
	}

	pub fn link_mut(&mut self) -> &mut EngineLink {
		&mut self.link
	}

	fn load_module(path_str: &str, read_asset: &impl Fn(&str) -> Option<Vec<u8>>) -> ModuleEntry {
		let compiled_rel = Self::compiled_script_key(path_str);
		#[cfg(not(target_os = "android"))]
		let path = Path::new(path_str);
		let mut watch = None;

		#[cfg(target_os = "android")]
		let loaded = {
			let native_lib = Self::android_script_lib_name(path_str);
			ScriptModule::load_compiled_file(Path::new(&native_lib)).or_else(|_| {
				if let Some(bytes) = read_asset(&compiled_rel) {
					ScriptModule::load_compiled_bytes(&compiled_rel, &bytes)
				} else {
					Err(format!("Android native script '{native_lib}' not found"))
				}
			})
		};
		#[cfg(not(target_os = "android"))]
		let loaded = if let Some(bytes) = read_asset(&compiled_rel) {
			ScriptModule::load_compiled_bytes(&compiled_rel, &bytes)
		} else if Path::new(&compiled_rel).is_file() {
			ScriptModule::load_compiled_file(Path::new(&compiled_rel))
		} else if path.is_file() && path.extension().and_then(|e| e.to_str()) == Some("qw") {
			let mtime = std::fs::metadata(path).and_then(|m| m.modified()).unwrap_or(SystemTime::UNIX_EPOCH);
			watch = Some((path.to_path_buf(), mtime));
			ScriptModule::compile_and_load(path)
		} else {
			Err(format!("script file not found: '{path_str}' (also checked '{compiled_rel}')"))
		};

		let module = match loaded {
			Ok(m) => Some(Arc::new(m)),
			Err(err) => {
				mochi_error!("Failed to load script '{path_str}': {err}");
				None
			}
		};
		ModuleEntry { module, watch }
	}

	fn ensure_modules<'a>(&mut self, paths: impl IntoIterator<Item = &'a str>, read_asset: &impl Fn(&str) -> Option<Vec<u8>>) {
		for path in paths {
			if !self.modules.contains_key(path) {
				let entry = Self::load_module(path, read_asset);
				self.modules.insert(path.to_string(), entry);
			}
		}
	}

	fn reload_changed_modules(&mut self) {
		for (path_str, entry) in &mut self.modules {
			let Some((src, last_mtime)) = &mut entry.watch else {
				continue;
			};
			let Ok(mtime) = std::fs::metadata(&*src).and_then(|m| m.modified()) else {
				continue;
			};
			if mtime <= *last_mtime {
				continue;
			}
			*last_mtime = mtime;

			mochi_log!("Detected change in '{path_str}', recompiling...");
			match ScriptModule::compile_and_load(src) {
				Ok(m) => {
					entry.module = Some(Arc::new(m));
					mochi_log!("Hot-reloaded script '{path_str}' (instances are re-initialized)");
				}
				Err(err) => mochi_error!("Hot reload of '{path_str}' failed, keeping previous version: {err}"),
			}
		}
	}

	fn collect_script_entities(scene: &Scene) -> Vec<(Entity, Vec<ScriptSlot>)> {
		scene
			.world()
			.query::<(&ScriptComponent, Option<&InactiveInHierarchy>)>()
			.iter()
			.map(|(e, (sc, inactive))| {
				let mut slots = sc.slots.clone();
				if inactive.is_some() {
					slots.iter_mut().for_each(|slot| slot.is_active = false);
				}
				(e, slots)
			})
			.collect()
	}

	fn sync_instances(&mut self, entities: &[(Entity, Vec<ScriptSlot>)]) {
		let alive: HashSet<Entity> = entities.iter().map(|(e, _)| *e).collect();
		self.instances.retain(|e, _| alive.contains(e));

		for (entity, slots) in entities {
			let list = self.instances.entry(*entity).or_default();
			list.truncate(slots.len());
			list.resize_with(slots.len(), || None);

			for (slot, inst) in slots.iter().zip(list.iter_mut()) {
				let current = self.modules.get(&slot.path).and_then(|m| m.module.as_ref());

				let stale = match (inst.as_ref(), current) {
					(Some(i), Some(m)) => !Arc::ptr_eq(i.module(), m),
					(Some(_), None) => true,
					(None, _) => false,
				};
				if stale {
					*inst = None;
				}

				if inst.is_none()
					&& slot.is_active
					&& let Some(m) = current
				{
					*inst = ScriptInstance::new(Arc::clone(m), entity.to_bits().get());
				}
			}
		}
	}

	fn active_instances<'a>(
		instances: &'a mut HashMap<Entity, Vec<Option<ScriptInstance>>>,
		entity: Entity,
		slots: &'a [ScriptSlot],
	) -> impl Iterator<Item = &'a mut ScriptInstance> {
		instances
			.get_mut(&entity)
			.into_iter()
			.flat_map(|list| list.iter_mut())
			.zip(slots)
			.filter(|(_, slot)| slot.is_active)
			.filter_map(|(inst, _)| inst.as_mut())
	}

	pub fn fixed_update(
		&mut self,
		scene: &mut Scene,
		physics: &mut Physics,
		input: &Input,
		fixed_dt: f32,
		time: f32,
		read_asset: impl Fn(&str) -> Option<Vec<u8>>,
	) {
		self.tick(scene, physics, input, time, &read_asset, |inst| inst.fixed_update(fixed_dt));
	}

	pub fn update(
		&mut self,
		scene: &mut Scene,
		physics: &mut Physics,
		input: &Input,
		dt: f32,
		time: f32,
		read_asset: impl Fn(&str) -> Option<Vec<u8>>,
	) {
		self.reload_changed_modules();
		self.tick(scene, physics, input, time, &read_asset, |inst| inst.update(dt));
	}

	fn tick(
		&mut self,
		scene: &mut Scene,
		physics: &mut Physics,
		input: &Input,
		time: f32,
		read_asset: &impl Fn(&str) -> Option<Vec<u8>>,
		mut call: impl FnMut(&mut ScriptInstance),
	) {
		let entities = Self::collect_script_entities(scene);
		self.ensure_modules(
			entities.iter().flat_map(|(_, slots)| slots.iter().map(|s| s.path.as_str())),
			read_asset,
		);

		if !entities.is_empty() || !self.instances.is_empty() {
			let _guard = ContextGuard::with_scene(scene, physics, input, time).with_link(&mut self.link);
			self.sync_instances(&entities);
			for (entity, slots) in &entities {
				for inst in Self::active_instances(&mut self.instances, *entity, slots) {
					call(inst);
				}
			}
		}

		self.flush_despawns(scene, physics, input, time);
	}

	pub fn dispatch_physics_events(&mut self, scene: &mut Scene, physics: &mut Physics, input: &Input, time: f32) {
		let events = physics.events();
		if events.is_empty() || self.instances.is_empty() {
			return;
		}

		let slots_of: HashMap<Entity, Vec<ScriptSlot>> = Self::collect_script_entities(scene).into_iter().collect();

		{
			let _guard = ContextGuard::with_scene(scene, physics, input, time).with_link(&mut self.link);

			for ev in events {
				let (kind, body_a, body_b) = match ev {
					PhysicsEvent::CollisionEnter { body_a, body_b } => (ContactKind::CollisionEnter, body_a, body_b),
					PhysicsEvent::CollisionExit { body_a, body_b } => (ContactKind::CollisionExit, body_a, body_b),
					PhysicsEvent::TriggerEnter { body_a, body_b } => (ContactKind::TriggerEnter, body_a, body_b),
					PhysicsEvent::TriggerExit { body_a, body_b } => (ContactKind::TriggerExit, body_a, body_b),
				};
				let (Some(ent_a), Some(ent_b)) = (physics.entity_of_body(body_a), physics.entity_of_body(body_b)) else {
					continue;
				};

				for (me, other) in [(ent_a, ent_b), (ent_b, ent_a)] {
					let Some(slots) = slots_of.get(&me) else {
						continue;
					};
					for inst in Self::active_instances(&mut self.instances, me, slots) {
						inst.contact(other.to_bits().get(), kind);
					}
				}
			}
		}

		self.flush_despawns(scene, physics, input, time);
	}

	fn flush_despawns(&mut self, scene: &mut Scene, physics: &mut Physics, input: &Input, time: f32) {
		for _ in 0..MAX_DESPAWN_ROUNDS {
			let requested = api::take_pending_despawns();
			if requested.is_empty() {
				return;
			}

			let mut doomed = Vec::new();
			for root in requested {
				collect_subtree(scene.world(), root, &mut doomed);
			}
			doomed.sort_unstable_by_key(|e| e.to_bits());
			doomed.dedup();

			{
				let _guard = ContextGuard::with_scene(scene, physics, input, time).with_link(&mut self.link);
				for entity in &doomed {
					if let Some(mut list) = self.instances.remove(entity) {
						for inst in list.iter_mut().flatten() {
							inst.destroy();
						}
					}
				}
			}

			for entity in doomed {
				physics.remove_entity(entity);
				let _ = scene.world_mut().despawn(entity);
			}
		}

		let dropped = api::take_pending_despawns().len();
		if dropped > 0 {
			mochi_warn!("Dropped {dropped} despawn request(s): more than {MAX_DESPAWN_ROUNDS} cascading rounds from on_destroy");
		}
	}

	pub fn shutdown_scene(&mut self, scene: &mut Scene, physics: &mut Physics, input: &Input, time: f32) {
		let _ = api::take_pending_despawns();
		if self.instances.is_empty() {
			return;
		}
		let _guard = ContextGuard::with_scene(scene, physics, input, time).with_link(&mut self.link);
		for list in self.instances.values_mut() {
			for inst in list.iter_mut().flatten() {
				inst.destroy();
			}
		}
		self.instances.clear();
		let _ = api::take_pending_despawns();
	}

	pub fn has_active_loaded_script(&self, scene: &Scene, entity: Entity) -> bool {
		let Ok(comp) = scene.world().get::<&ScriptComponent>(entity) else {
			return false;
		};
		comp
			.slots
			.iter()
			.any(|slot| slot.is_active && self.modules.get(&slot.path).is_some_and(|m| m.module.is_some()))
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


fn collect_subtree(world: &hecs::World, root: Entity, out: &mut Vec<Entity>) {
	if !world.contains(root) {
		return;
	}
	let mut stack = vec![root];
	while let Some(e) = stack.pop() {
		out.push(e);
		stack.extend(
			world
				.query::<&Parent>()
				.iter()
				.filter_map(|(child, p)| (p.get() == e).then_some(child)),
		);
	}
}
