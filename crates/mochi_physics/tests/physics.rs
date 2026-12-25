// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın

use mochi_ecs::{EntityId, LocalTransform, World, set_parent};
use mochi_math::{Transform, Vec3};
use mochi_phi_baryon::BaryonBackend;
use mochi_physics::{BodyKind, BoxCollider, CharacterController, FixedJoint, Physics, PhysicsConfig, PhysicsWorld, RigidBody, SphereCollider, ColliderShape, TilemapCollider, TilemapColliderShapes};


fn physics() -> Physics {
	Physics::new(PhysicsWorld::new(&BaryonBackend, PhysicsConfig::default()).unwrap())
}

fn at(x: f32, y: f32, z: f32) -> LocalTransform {
	LocalTransform::new(Vec3::new(x, y, z))
}

fn step(physics: &mut Physics, world: &mut World, frames: usize) {
	for _ in 0..frames {
		physics.sync(world);
		physics.step_direct(1.0 / 60.0);
		physics.write_back(world);
	}
}

#[test]
fn bodies_follow_components_and_fall() {
	let mut world = World::new();
	let mut physics = physics();
	let ball = world.spawn((at(0.0, 10.0, 0.0), RigidBody::default(), SphereCollider::default()));
	let floor = world.spawn((
		at(0.0, 0.0, 0.0),
		BoxCollider {
			half_extents: Vec3::new(50.0, 0.5, 50.0),
			..Default::default()
		},
	));

	physics.sync(&world);
	assert_eq!(physics.body_count(), 2, "the floor collider gets an implicit static body");
	assert_eq!(physics.body_kind(floor), Some(BodyKind::Static));
	assert_eq!(physics.entity_of_body(physics.body_of(ball).unwrap()), Some(ball));

	step(&mut physics, &mut world, 120);
	let y = world.get::<&LocalTransform>(ball).unwrap().translation.y;
	assert!(y < 9.0 && y > 0.5, "ball fell and rests on the floor, y = {y}");

	world.despawn(ball).unwrap();
	physics.sync(&world);
	assert_eq!(physics.body_count(), 1);
	assert_eq!(physics.collider_count(), 1);
}

#[test]
fn child_colliders_join_the_ancestor_body() {
	let mut world = World::new();
	let mut physics = physics();
	let root = world.spawn((at(0.0, 5.0, 0.0), RigidBody::default(), BoxCollider::default()));
	let part = world.spawn((at(2.0, 0.0, 0.0), SphereCollider::default()));
	set_parent(&mut world, part, root);

	physics.sync(&world);
	assert_eq!(physics.body_count(), 1);
	assert_eq!(physics.collider_count(), 2);
	assert_eq!(physics.body_of(part), None);

	physics.sync(&world);
	assert_eq!(physics.collider_count(), 2, "an unchanged collider is kept");

	world.remove_one::<SphereCollider>(part).unwrap();
	physics.sync(&world);
	assert_eq!(physics.collider_count(), 1);
}

#[test]
fn dynamic_children_are_written_back_relative_to_their_parent() {
	let mut world = World::new();
	let mut physics = physics();
	let parent = world.spawn((at(100.0, 0.0, 0.0),));
	let body = world.spawn((
		at(0.0, 10.0, 0.0),
		RigidBody {
			gravity_scale: 0.0,
			..Default::default()
		},
		SphereCollider::default(),
	));
	set_parent(&mut world, body, parent);

	step(&mut physics, &mut world, 5);
	let (pos, _) = physics.body_transform(physics.body_of(body).unwrap()).unwrap();
	assert!(
		(pos - Vec3::new(100.0, 10.0, 0.0)).length() < 1e-3,
		"body starts at the world pose, {pos:?}"
	);
	let local = world.get::<&LocalTransform>(body).unwrap().translation;
	assert!(
		(local - Vec3::new(0.0, 10.0, 0.0)).length() < 1e-3,
		"local stays relative to the parent, {local:?}"
	);

	world.get::<&mut LocalTransform>(parent).unwrap().0 = Transform::from_translation(Vec3::new(-50.0, 0.0, 0.0));
	step(&mut physics, &mut world, 1);
	let (pos, _) = physics.body_transform(physics.body_of(body).unwrap()).unwrap();
	assert!((pos.x + 50.0).abs() < 1e-3, "moving the parent moves the body, {pos:?}");
}

#[test]
fn kind_changes_rebuild_the_body_and_joints_find_targets_by_id() {
	let mut world = World::new();
	let mut physics = physics();
	let anchor_id = EntityId::new();
	let anchor = world.spawn((
		at(0.0, 5.0, 0.0),
		anchor_id,
		RigidBody::new(BodyKind::Static),
		BoxCollider::default(),
	));
	let weight = world.spawn((
		at(0.0, 3.0, 0.0),
		RigidBody::default(),
		SphereCollider::default(),
		FixedJoint {
			target: Some(anchor_id),
			..Default::default()
		},
	));

	physics.sync(&world);
	assert_eq!(physics.joint_count(), 1);

	world.get::<&mut RigidBody>(anchor).unwrap().kind = BodyKind::Kinematic;
	physics.sync(&world);
	assert_eq!(physics.body_kind(anchor), Some(BodyKind::Kinematic));
	assert_eq!(physics.joint_count(), 1, "the joint is rebuilt on the new body");

	world.get::<&mut FixedJoint>(weight).unwrap().target = Some(EntityId::new());
	physics.sync(&world);
	assert_eq!(physics.joint_count(), 0, "a joint whose target is gone is removed");

	physics.clear();
	assert_eq!((physics.body_count(), physics.collider_count()), (0, 0));
}

#[test]
fn components_register_by_name() {
	let mut registry = mochi_ecs::ComponentRegistry::default();
	mochi_physics::register(&mut registry);
	assert!(registry.get("RigidBody").is_some());
	assert!(registry.get("BoxCollider").is_some());
	assert!(registry.get("CharacterController").is_some());
}

#[test]
fn a_character_walks_on_over_a_wide_floor() {
	let mut world = World::new();
	let mut physics = physics();
	world.spawn((
		at(0.0, -0.25, 0.0),
		BoxCollider {
			half_extents: Vec3::new(37.7, 0.25, 29.9),
			..Default::default()
		},
	));
	physics.sync(&world);
	let mut stuck = 0;
	for way in 0..200 {
		let turn = way as f32 * 0.7;
		let mut cc = CharacterController::new(1.7, 0.32, 45.0, 0.3, 0.02);
		let mut p = Vec3::new(20.0 * (turn * 1.3).sin(), 1.0, 14.0 * turn.cos());
		let step = if way % 2 == 0 { 0.055 } else { 0.33 };
		for _ in 0..30 {
			let by = Vec3::new(turn.sin() * step, -0.1, turn.cos() * step);
			let next = cc.move_and_slide(&physics, p, by, None);
			let gone = Vec3::new(next.x - p.x, 0.0, next.z - p.z).length();
			stuck += (gone < step * 0.9) as usize;
			p = next;
		}
	}
	assert_eq!(stuck, 0);
}

#[test]
fn bodies_rest_on_the_tiles_of_a_tilemap() {
	let mut physics = physics();
	let mut world = World::new();
	let ramp = |z: f32| [[2.0, 0.0], [6.0, 4.0], [6.0, 0.0]].map(|[x, y]: [f32; 2]| Vec3::new(x, y, z));
	let ramp = ColliderShape::ConvexHull { vertices: ramp(-1.0).into_iter().chain(ramp(1.0)).collect() };
	let floor = (Vec3::new(0.0, -0.5, 0.0), ColliderShape::box_shape(8.0, 0.5, 1.0));
	let shapes = TilemapColliderShapes { version: 1, shapes: vec![floor], one_way: vec![(Vec3::ZERO, ramp)] };
	let map = world.spawn((at(0.0, 1.0, 0.0), TilemapCollider::default(), shapes));
	let body = || (RigidBody::new(BodyKind::Dynamic), SphereCollider::default());
	let on_floor = world.spawn((at(-4.0, 3.0, 0.0), body().0, body().1));
	let on_ramp = world.spawn((at(5.0, 7.0, 0.0), body().0, body().1));
	step(&mut physics, &mut world, 180);
	assert_eq!((physics.collider_count(), physics.body_kind(map)), (4, Some(BodyKind::Static)));
	let y = |world: &World, e| world.get::<&LocalTransform>(e).unwrap().translation;
	assert!((y(&world, on_floor).y - 1.5).abs() < 0.05, "{:?}", y(&world, on_floor));
	assert!(y(&world, on_ramp).x < 3.0, "it rolls down: {:?}", y(&world, on_ramp));

	*world.get::<&mut TilemapColliderShapes>(map).unwrap() = TilemapColliderShapes { version: 2, shapes: Vec::new(), one_way: Vec::new() };
	step(&mut physics, &mut world, 60);
	assert_eq!(physics.collider_count(), 2);
	assert!(y(&world, on_floor).y < 0.0, "the floor is gone");
	world.despawn(map).unwrap();
	step(&mut physics, &mut world, 1);
	assert!(physics.body_of(map).is_none());
}
