// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use mochi_ecs::reflect::Value;
use mochi_ecs::{
	Component, ComponentError, ComponentRegistry, EntityId, Environment, LocalTransform, Name, Order, Parent, Schedule, Stage, World,
	WorldTransform, despawn_recursive, environment, environment_mut, propagate_transforms, set_parent,
};
use mochi_math::{Quat, Rad, Transform, Vec3};


#[derive(Component, Clone, Debug, Default, PartialEq)]
#[component(name = "Health")]
struct Health {
	current: f32,
	max: f32,
}

#[derive(Component, Clone, Debug, Default, PartialEq)]
#[component(scene_setting)]
struct Gravity(f32);


fn registry() -> ComponentRegistry {
	let mut reg = ComponentRegistry::new();
	mochi_ecs::register(&mut reg);
	reg.register::<Health>();
	reg
}

#[test]
fn registry_reads_writes_and_removes_by_name() {
	let reg = registry();
	let mut world = World::new();
	let e = world.spawn((Name::new("hero"),));

	let health = reg.get("Health").unwrap();
	health
		.insert(&mut world, e, &Value::Struct(vec![("max".into(), Value::Float(100.0))]))
		.unwrap();
	health
		.apply(&world, e, &Value::Struct(vec![("current".into(), Value::Float(40.0))]))
		.unwrap();
	assert_eq!(*world.get::<&Health>(e).unwrap(), Health { current: 40.0, max: 100.0 });

	let names: Vec<_> = reg.of_entity(&world, e).map(|c| c.name()).collect();
	assert_eq!(names, ["Name", "Health"]);
	assert_eq!(reg.get("Name").unwrap().get(&world, e), Some(Value::String("hero".into())));

	assert!(health.remove(&mut world, e));
	assert_eq!(
		health.apply(&world, e, &Value::Struct(vec![])),
		Err(ComponentError::Missing("Health"))
	);
	assert_eq!(reg.get_type::<LocalTransform>().unwrap().name(), "Transform");
}

#[test]
fn transform_is_edited_by_field() {
	let reg = registry();
	let mut world = World::new();
	let e = world.spawn((LocalTransform::default(),));
	let tf = reg.get("Transform").unwrap();
	tf.apply(&world, e, &Value::at_path("translation", Value::Vec3([1.0, 2.0, 3.0])))
		.unwrap();
	let local = *world.get::<&LocalTransform>(e).unwrap();
	assert_eq!(local.translation, Vec3::new(1.0, 2.0, 3.0));
	assert_eq!(local.scale, Vec3::new(1.0, 1.0, 1.0));
}

#[test]
fn propagation_composes_ancestors_and_rejects_cycles() {
	let mut world = World::new();
	let root = world.spawn((LocalTransform(Transform::new(
		Vec3::new(10.0, 0.0, 0.0),
		Quat::from_axis_angle(Vec3::new(0.0, 1.0, 0.0), Rad::new(std::f32::consts::FRAC_PI_2)),
		Vec3::new(1.0, 1.0, 1.0),
	)),));
	let child = world.spawn((LocalTransform::new(Vec3::new(0.0, 0.0, -5.0)),));
	let grandchild = world.spawn((LocalTransform::new(Vec3::new(0.0, 2.0, 0.0)),));
	assert!(set_parent(&mut world, child, root));
	assert!(set_parent(&mut world, grandchild, child));
	assert!(!set_parent(&mut world, root, grandchild));

	propagate_transforms(&mut world);
	let p = world.get::<&WorldTransform>(grandchild).unwrap().translation();
	assert!((p - Vec3::new(5.0, 2.0, 0.0)).length() < 1e-4, "{p:?}");

	despawn_recursive(&mut world, child);
	assert!(!world.contains(grandchild));
	assert!(world.contains(root));
	assert!(world.get::<&Parent>(root).is_err());
}

#[test]
fn entity_ids_are_unique_and_findable() {
	let mut world = World::new();
	let a = EntityId::new();
	let b = EntityId::new();
	assert_ne!(a, b);
	let e = world.spawn((a,));
	assert_eq!(a.find(&world), Some(e));
	assert_eq!(b.find(&world), None);
}

#[test]
fn scene_settings_are_read_only_from_the_environment_entity() {
	let mut reg = registry();
	reg.register::<Gravity>();
	assert!(reg.get_type::<Gravity>().unwrap().is_scene_setting());
	assert!(!reg.get_type::<Health>().unwrap().is_scene_setting());

	let mut world = World::new();
	world.spawn((Gravity(3.0),));
	assert_eq!(environment::<Gravity>(&world), Gravity(0.0), "a copy outside the Environment entity is ignored");

	environment_mut::<Gravity>(&mut world).0 = 9.8;
	assert_eq!(environment::<Gravity>(&world), Gravity(9.8));
	assert_eq!(world.query::<&Environment>().iter().count(), 1, "environment_mut spawns the Environment entity once");
	environment_mut::<Gravity>(&mut world).0 = 1.6;
	assert_eq!(world.query::<&Environment>().iter().count(), 1);
	assert_eq!(environment::<Gravity>(&world), Gravity(1.6));
}

#[test]
fn schedule_runs_enabled_systems_by_stage_in_order() {
	type Sys = dyn FnMut(&mut Vec<&'static str>);
	let mut schedule: Schedule<Sys> = Schedule::new();
	schedule
		.add(Stage::Update, "b", Box::new(|log| log.push("b")))
		.add(Stage::First, "first", Box::new(|log| log.push("first")))
		.add(Stage::Update, "d", Box::new(|log| log.push("d")));
	schedule.insert(Stage::Update, Order::Before("b"), "a", Box::new(|log| log.push("a")));
	schedule.insert(Stage::Update, Order::After("b"), "c", Box::new(|log| log.push("c")));
	assert_eq!(schedule.names(Stage::Update).collect::<Vec<_>>(), ["a", "b", "c", "d"]);

	let mut log = Vec::new();
	assert!(schedule.set_enabled("c", false));
	assert!(!schedule.set_enabled("missing", false));
	for stage in Stage::ALL {
		schedule.run(stage, |_, system| system(&mut log));
	}
	assert_eq!(log, ["first", "a", "b", "d"]);

	assert!(schedule.remove("a").is_some());
	assert_eq!(schedule.names(Stage::Update).collect::<Vec<_>>(), ["b", "c", "d"]);
}
