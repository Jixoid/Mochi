// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::path::{Path, PathBuf};
use std::process::Command;

use mochi_input::Input;
use mochi_math::Vec3;
use mochi_phi::{PhysicsConfig, PhysicsWorld};
use mochi_phi_baryon::BaryonBackend;
use mochi_ecs::{Name, Scene, LocalTransform};
use mochi_script::{ScriptComponent, ScriptSlot, ScriptSystem};


const COUNTER: &str = r#"use mochi::*;

struct Counter {
	updates: f32 = 0.0;
	starts: f32 = 0.0;
	marker: f32 = 42.0;
}

![C, export]
pub fun mochi_script(slot: &uniq Slot) { slot.fill(Counter {}); }

impl Counter: Script {
	fun start(&uniq self, me: Entity) { self.starts += 1.0; }

	fun update(&uniq self, me: Entity, dt: f32) {
		self.updates += 1.0;
		me.set_pos(Vec3::new(self.updates, self.starts, self.marker));
	}
}
"#;

const DESPAWNER: &str = r#"use mochi::*;

struct Despawner { ticks: i32 = 0; }

![C, export]
pub fun mochi_script(slot: &uniq Slot) { slot.fill(Despawner {}); }

impl Despawner: Script {
	fun update(&uniq self, me: Entity, dt: f32) {
		self.ticks += 1;
		if self.ticks == 2 { me.despawn(); }
	}

	fun destroy(&uniq self, me: Entity) { Entity::find("probe").set_pos(Vec3::new(99.0, 0.0, 0.0)); }
}
"#;

/// Every kind of value that crosses the engine trait; `x` counts what came back right.
const API: &str = r#"use mochi::*;

struct Api { ok: f32 = 0.0; }

![C, export]
pub fun mochi_script(slot: &uniq Slot) { slot.fill(Api {}); }

impl Api {
	fun check(&uniq self, right: bool) { if right { self.ok += 1.0; } }
}

impl Api: Script {
	fun start(&uniq self, me: Entity) {
		me.set_rotation(Vec3::new(10.0, 20.0, 30.0));
		self.check(me.rotation().dist(Vec3::new(10.0, 20.0, 30.0)) < 0.01);

		me.set_pos(Vec3::ZERO);
		me.look_at(Vec3::new(3.0, 3.0, 0.0));
		self.check(me.forward().dist(Vec3::new(1.0, 1.0, 0.0).normalized()) < 0.001);

		let child = Entity::find("child");
		self.check(child.parent() == me && me.child(0) == child && me.child(1) == Entity::NULL);
		me.set_active(false);
		self.check(!me.is_active() && !child.is_active());
		me.set_active(true);
		self.check(child.is_active());

		me.set_rotation(Vec3::ZERO);
		me.set_pos(Vec3::new(1.0, 2.0, 3.0));
		self.check(child.world_pos().dist(Vec3::new(1.0, 3.0, 3.0)) < 0.001);

		me.set_f32("hp", 7.0);
		self.check(me.get("var:hp")[0] == 7.0 && !me.set("light_color", [1.0; 4]));
		let r = random();
		self.check(r >= 0.0 && r < 1.0 && r != random());
		self.check(raycast(Vec3::ZERO, Vec3::UP, 10.0, ALL_LAYERS).is_none());
		self.check(!Entity::find("nobody").is_valid() && !Entity::NULL.exists() && me.exists());
	}

	fun update(&uniq self, me: Entity, dt: f32) { me.set_pos(Vec3::new(self.ok, dt, 0.0)); }
}
"#;

fn qw_available() -> bool {
	Command::new("qw").arg("--version").output().is_ok_and(|o| o.status.success())
}

fn write_script(dir: &Path, name: &str, src: &str) -> String {
	let path = dir.join(name);
	std::fs::write(&path, src).unwrap();
	path.to_string_lossy().into_owned()
}

fn pos(scene: &Scene, e: hecs::Entity) -> Vec3<f32> {
	scene.world().get::<&LocalTransform>(e).unwrap().0.translation
}

#[test]
fn script_instances_have_per_entity_state_and_lifecycle() {
	if !qw_available() {
		eprintln!("skipped: `qw` not found in PATH");
		return;
	}

	// The engine unit (`mochi.qw`) is located relative to the workspace root.
	let workspace = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap();
	std::env::set_current_dir(&workspace).unwrap();

	let dir = workspace
		.join("target/test_scripts")
		.join(format!("instances_{}", std::process::id()));
	std::fs::create_dir_all(&dir).unwrap();
	let counter = write_script(&dir, "counter.qw", COUNTER);
	let despawner = write_script(&dir, "despawner.qw", DESPAWNER);

	let mut scene = Scene::new();
	let mut physics = mochi_physics::Physics::new(PhysicsWorld::new(&BaryonBackend, PhysicsConfig::default()).unwrap());
	let input = Input::new();
	let mut scripts = ScriptSystem::new();

	let a = scene
		.world_mut()
		.spawn((LocalTransform::default(), ScriptComponent::new(counter.clone())));
	let b = scene
		.world_mut()
		.spawn((LocalTransform::default(), ScriptComponent::new(counter.clone())));
	let probe = scene
		.world_mut()
		.spawn((LocalTransform::default(), Name::new("probe")));
	let doomed = scene.world_mut().spawn((
		LocalTransform::default(),
		ScriptComponent {
			slots: vec![ScriptSlot::new(counter.clone()), ScriptSlot::new(despawner.clone())],
		},
	));
	let api = write_script(&dir, "api.qw", API);
	let caller = scene.world_mut().spawn((LocalTransform::default(), ScriptComponent::new(api)));
	let above = LocalTransform(mochi_math::Transform::from_translation(Vec3::new(0.0, 1.0, 0.0)));
	let child = scene.world_mut().spawn((above, Name::new("child")));
	assert!(mochi_ecs::set_parent(scene.world_mut(), child, caller));
	let inactive = scene.world_mut().spawn((
		LocalTransform::default(),
		ScriptComponent {
			slots: vec![ScriptSlot {
				path: counter.clone(),
				is_active: false,
			}],
		},
	));

	for _ in 0..3 {
		scripts.update(&mut scene, &mut physics, &input, 0.016, 0.0, |_| None);
	}

	// Each entity owns its state: with shared (global) state the counters would add up across entities.
	for e in [a, b] {
		let p = pos(&scene, e);
		assert_eq!((p.x, p.y, p.z), (3.0, 1.0, 42.0), "per-entity counter state");
	}

	// Second slot despawned the entity on its 2nd update; on_destroy ran before removal.
	assert!(!scene.world().contains(doomed), "self-despawn executed after the callback batch");
	assert_eq!(pos(&scene, probe).x, 99.0, "on_destroy called");

	assert_eq!(pos(&scene, caller).x, 10.0, "calls from a script to the engine");

	// Inactive slots are never instantiated.
	assert_eq!(pos(&scene, inactive).x, 0.0);

	scripts.shutdown_scene(&mut scene, &mut physics, &input, 0.0);
	let _ = std::fs::remove_dir_all(&dir);
}
