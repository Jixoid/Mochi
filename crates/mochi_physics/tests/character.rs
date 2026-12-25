// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın

use mochi_ecs::{LocalTransform, World};
use mochi_math::{Deg, Euler, Vec3};
use mochi_phi_baryon::BaryonBackend;
use mochi_physics::{BoxCollider, CharacterController, Physics, PhysicsConfig, PhysicsWorld};


const ROOMS: u32 = 64;

struct Random(u32);

impl Random {
	fn next(&mut self, from: f32, to: f32) -> f32 {
		self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
		from + (to - from) * ((self.0 >> 8) as f32 / 16_777_216.0)
	}
}

fn place(world: &mut World, at: Vec3<f32>, size: Vec3<f32>, turn: Vec3<f32>) {
	let mut transform = LocalTransform::new(at);
	transform.rotation = Euler::from_deg(Deg::new(turn.x), Deg::new(turn.y), Deg::new(turn.z)).to_quat();
	world.spawn((transform, BoxCollider { half_extents: size * 0.5, ..Default::default() }));
}

/// The most that a character at `p` gets away in a tenth of a second after a jump, whatever way it tries.
fn freedom(cc: &CharacterController, physics: &Physics, p: Vec3<f32>) -> f32 {
	(0..16)
		.map(|i| {
			let turn = i as f32 * std::f32::consts::TAU / 16.0;
			let (mut cc, mut at) = (cc.clone(), p);
			for _ in 0..12 {
				at = cc.move_and_slide(physics, at, Vec3::new(0.0, 0.1, 0.0), None);
			}
			for _ in 0..6 {
				at = cc.move_and_slide(physics, at, Vec3::new(turn.sin() * 0.05, -0.05, turn.cos() * 0.05), None);
			}
			Vec3::new(at.x - p.x, 0.0, at.z - p.z).length()
		})
		.fold(0.0, f32::max)
}

/// Rooms full of furniture that is turned and leaning, with characters that push into everything.
#[test]
fn a_character_never_gets_stuck() {
	let stuck: Vec<_> = std::thread::scope(|scope| {
		let rooms: Vec<_> = (0..ROOMS).map(|seed| scope.spawn(move || walk(seed))).collect();
		rooms.into_iter().filter_map(|room| room.join().unwrap()).collect()
	});
	assert!(stuck.is_empty(), "{} of {ROOMS} stuck: {:?}", stuck.len(), &stuck[..stuck.len().min(6)]);
}

/// Where the character of room `seed` gets stuck.
fn walk(seed: u32) -> Option<(u32, usize, Vec3<f32>)> {
	let mut random = Random(seed * 7919 + 1);
	let mut world = World::new();
	let none = Vec3::ZERO;
	place(&mut world, Vec3::new(0.0, -0.25, 0.0), Vec3::new(75.4, 0.5, 59.8), none);
	for side in [-1.0, 1.0] {
		place(&mut world, Vec3::new(side * 6.0, 1.5, 0.0), Vec3::new(0.3, 3.0, 12.3), none);
		place(&mut world, Vec3::new(0.0, 1.5, side * 6.0), Vec3::new(12.3, 3.0, 0.3), none);
	}
	for i in 0..14 {
		let lean = if i % 3 == 0 { random.next(-25.0, 25.0) } else { 0.0 };
		let size = Vec3::new(random.next(0.3, 2.0), random.next(0.1, 2.5), random.next(0.3, 2.0));
		let at = Vec3::new(random.next(-5.0, 5.0), size.y * 0.5, random.next(-5.0, 5.0));
		place(&mut world, at, size, Vec3::new(lean, random.next(0.0, 360.0), lean * 0.7));
	}
	let mut physics = Physics::new(PhysicsWorld::new(&BaryonBackend, PhysicsConfig::default()).unwrap());
	physics.sync(&world);

	let mut cc = CharacterController::new(1.7, 0.32, 45.0, 0.3, 0.02);
	let mut p = Vec3::new(0.0, 4.0, 0.0);
	let (mut turn, mut still) = (0.0f32, 0);
	for frame in 0..3000 {
		if frame % 40 == 0 {
			turn = random.next(0.0, std::f32::consts::TAU);
		}
		let step = random.next(0.02, 0.09);
		let next = cc.move_and_slide(&physics, p, Vec3::new(turn.sin() * step, -0.08, turn.cos() * step), None);
		still = if (next - p).length() < 1e-4 { still + 1 } else { 0 };
		p = next;
		assert!(p.x.abs() < 6.0 && p.z.abs() < 6.0 && p.y > 0.8, "room {seed} was left at {p:?}");
		if still == 5 && freedom(&cc, &physics, p) < 0.02 {
			return Some((seed, frame, p));
		}
	}
	None
}

fn hall() -> World {
	let mut world = World::new();
	place(&mut world, Vec3::new(0.0, -0.25, 0.0), Vec3::new(20.0, 0.5, 20.0), Vec3::ZERO);
	world
}

fn walk_forward(physics: &Physics, mut p: Vec3<f32>) -> Vec3<f32> {
	let mut cc = CharacterController::new(1.7, 0.32, 45.0, 0.3, 0.02);
	for _ in 0..60 {
		p = cc.move_and_slide(physics, p, Vec3::new(0.05, -0.05, 0.0), None);
	}
	p
}

#[test]
fn a_character_walks_through_triggers() {
	let mut world = hall();
	world.spawn((LocalTransform::new(Vec3::new(1.5, 1.0, 0.0)), BoxCollider { is_trigger: true, ..Default::default() }));
	let mut physics = Physics::new(PhysicsWorld::new(&BaryonBackend, PhysicsConfig::default()).unwrap());
	physics.sync(&world);
	let p = walk_forward(&physics, Vec3::new(0.0, 0.9, 0.0));
	assert!((p.x - 3.0).abs() < 0.01, "{p:?}");
}

#[test]
fn a_character_gets_out_of_what_moved_into_it() {
	let mut world = hall();
	place(&mut world, Vec3::new(-0.3, 1.5, 0.0), Vec3::new(0.4, 3.0, 4.0), Vec3::ZERO);
	let mut physics = Physics::new(PhysicsWorld::new(&BaryonBackend, PhysicsConfig::default()).unwrap());
	physics.sync(&world);
	let p = walk_forward(&physics, Vec3::new(0.0, 0.9, 0.0));
	assert!(p.x > 2.9, "{p:?}");
}

#[test]
fn a_one_way_platform_holds_a_character_only_from_above() {
	let mut world = hall();
	let platform = BoxCollider { half_extents: Vec3::new(2.0, 0.15, 1.0), one_way: true, ..Default::default() };
	world.spawn((LocalTransform::new(Vec3::new(0.0, 2.5, 0.0)), platform));
	let mut physics = Physics::new(PhysicsWorld::new(&BaryonBackend, PhysicsConfig::default()).unwrap());
	physics.sync(&world);
	let mut cc = CharacterController::new(1.6, 0.3, 45.0, 0.3, 0.02);
	cc.lock_z = true;
	let mut p = Vec3::new(0.0, 0.85, 0.0);
	let fall = |cc: &mut CharacterController, p: &mut Vec3<f32>| {
		for _ in 0..90 {
			*p = cc.move_and_slide(&physics, *p, Vec3::new(0.0, -0.06, 0.0), None);
		}
	};
	fall(&mut cc, &mut p);
	assert!(cc.is_grounded() && p.y < 0.9, "on the floor: {p:?}");
	// Not high enough: it falls back through the platform it is halfway in.
	for _ in 0..20 {
		p = cc.move_and_slide(&physics, p, Vec3::new(0.0, 0.1, 0.0), None);
	}
	assert!((p.y - 2.82).abs() < 0.1, "nothing stops it on the way up: {p:?}");
	fall(&mut cc, &mut p);
	assert!(p.y < 0.9, "back on the floor: {p:?}");
	for _ in 0..30 {
		p = cc.move_and_slide(&physics, p, Vec3::new(0.0, 0.1, 0.0), None);
	}
	fall(&mut cc, &mut p);
	assert!(cc.is_grounded() && (p.y - 3.45).abs() < 0.05, "on the platform: {p:?}");
	for _ in 0..20 {
		p = cc.move_and_slide(&physics, p, Vec3::new(0.05, -0.02, 0.0), None);
	}
	assert!(cc.is_grounded() && (p.x - 1.0).abs() < 0.01 && p.y > 3.4, "it walks on it: {p:?}");
	cc.drop_down(p);
	fall(&mut cc, &mut p);
	assert!(cc.is_grounded() && p.y < 0.9 && p.z == 0.0, "through it: {p:?}");
}
