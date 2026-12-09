// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use std::path::{Path, PathBuf};
use std::process::Command;

use mochi_input::Input;
use mochi_math::Vec3;
use mochi_phi::{PhysicsConfig, PhysicsWorld};
use mochi_phi_baryon::BaryonBackend;
use mochi_scene::{NameComponent, Scene, TransformComponent};
use mochi_script::{ScriptComponent, ScriptSlot, ScriptSystem};


fn layout_exports(ty: &str) -> String {
	format!(
		r#"
![C, export]
pub fun mochi_size() -> usize {{ ret core::size_of::<{ty}>(); }}

![C, export]
pub fun mochi_align() -> usize {{ ret core::align_of::<{ty}>(); }}
"#
	)
}


fn counter_script() -> String {
	format!(
		r#"use mochi::*;

pub struct Counter {{
	pub updates: f32;
	pub starts: f32;
	pub marker: f32;
}}
{layout}
![C, export]
pub fun mochi_init(this: &mut Counter, entity: u64) {{
	this.^ = Counter{{ updates: 0.0, starts: 0.0, marker: 42.0 }};
}}

![C, export]
pub fun on_start(this: &mut Counter, entity: u64) {{
	this.starts += 1.0;
}}

![C, export]
pub fun on_update(this: &mut Counter, entity: u64, dt: f32) {{
	this.updates += 1.0;
	Entity::from_id(entity).set_pos(Vec3{{ x: this.updates, y: this.starts, z: this.marker }});
}}
"#,
		layout = layout_exports("Counter")
	)
}

fn despawner_script() -> String {
	format!(
		r#"use mochi::*;

pub struct Despawner {{
	pub ticks: i32;
}}
{layout}
![C, export]
pub fun mochi_init(this: &mut Despawner, entity: u64) {{
	this.^ = Despawner{{ ticks: 0 }};
}}

![C, export]
pub fun on_update(this: &mut Despawner, entity: u64, dt: f32) {{
	this.ticks += 1;
	if this.ticks == 2 {{
		mochi_despawn_entity(entity);
	}}
}}

![C, export]
pub fun on_destroy(this: &mut Despawner, entity: u64) {{
	Entity::find("probe").set_pos(Vec3{{ x: 99.0, y: 0.0, z: 0.0 }});
}}
"#,
		layout = layout_exports("Despawner")
	)
}

fn qw_available() -> bool {
	Command::new("qw.debug").arg("--version").output().is_ok_and(|o| o.status.success())
}

fn write_script(dir: &Path, name: &str, src: &str) -> String {
	let path = dir.join(name);
	std::fs::write(&path, src).unwrap();
	path.to_string_lossy().into_owned()
}

fn pos(scene: &Scene, e: hecs::Entity) -> Vec3<f32> {
	scene.world().get::<&TransformComponent>(e).unwrap().0.translation
}

#[test]
fn script_instances_have_per_entity_state_and_lifecycle() {
	if !qw_available() {
		eprintln!("skipped: `qw.debug` not found in PATH");
		return;
	}

	// The engine unit (`mochi.qw`) is located relative to the workspace root.
	let workspace = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap();
	std::env::set_current_dir(&workspace).unwrap();

	let dir = workspace
		.join("target/test_scripts")
		.join(format!("instances_{}", std::process::id()));
	std::fs::create_dir_all(&dir).unwrap();
	let counter = write_script(&dir, "counter.qw", &counter_script());
	let despawner = write_script(&dir, "despawner.qw", &despawner_script());

	let mut scene = Scene::new();
	let mut physics = PhysicsWorld::new(&BaryonBackend, PhysicsConfig::default()).unwrap();
	let input = Input::new();
	let mut scripts = ScriptSystem::new();

	let a = scene
		.world_mut()
		.spawn((TransformComponent::default(), ScriptComponent::new(counter.clone())));
	let b = scene
		.world_mut()
		.spawn((TransformComponent::default(), ScriptComponent::new(counter.clone())));
	let probe = scene
		.world_mut()
		.spawn((TransformComponent::default(), NameComponent::new("probe")));
	let doomed = scene.world_mut().spawn((
		TransformComponent::default(),
		ScriptComponent {
			slots: vec![ScriptSlot::new(counter.clone()), ScriptSlot::new(despawner.clone())],
		},
	));
	let inactive = scene.world_mut().spawn((
		TransformComponent::default(),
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

	// Inactive slots are never instantiated.
	assert_eq!(pos(&scene, inactive).x, 0.0);

	scripts.shutdown_scene(&mut scene, &mut physics, &input, 0.0);
	let _ = std::fs::remove_dir_all(&dir);
}
