// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with QW. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use mochi_math::{Quat, Vec3};
use mochi_phi::{BodyDef, BodyType, ColliderDef, ColliderShape, PhiBackend, PhysicsConfig, Ray};
use mochi_phi_baryon::BaryonBackend;


#[test]
fn dynamic_body_falls_under_gravity_and_lands_on_static_floor() {
	let backend = BaryonBackend {};
	let mut world = backend.create_world(&PhysicsConfig::default()).expect("world creation");

	// Static floor box centered at y = -0.5, half-extents (10, 0.5, 10) -> top surface at y = 0.0
	let floor = world
		.create_body(&BodyDef {
			body_type: BodyType::Static,
			position: Vec3::new(0.0, -0.5, 0.0),
			rotation: Quat::IDENTITY,
			..Default::default()
		})
		.expect("floor body");
	world
		.add_collider(
			floor,
			&ColliderDef {
				shape: ColliderShape::Box {
					half_extents: Vec3::new(10.0, 0.5, 10.0),
				},
				..Default::default()
			},
		)
		.expect("floor collider");

	// Dynamic sphere dropped from y = 3.0 with radius 0.5
	let ball = world
		.create_body(&BodyDef {
			body_type: BodyType::Dynamic,
			position: Vec3::new(0.0, 3.0, 0.0),
			rotation: Quat::IDENTITY,
			..Default::default()
		})
		.expect("ball body");
	world
		.add_collider(
			ball,
			&ColliderDef {
				shape: ColliderShape::Sphere { radius: 0.5 },
				..Default::default()
			},
		)
		.expect("ball collider");

	for _ in 0..120 {
		world.step(1.0 / 60.0);
	}

	let (pos, _) = world.body_transform(ball).expect("ball transform");
	assert!(pos.y < 1.5, "ball should have fallen under gravity, y={}", pos.y);
	assert!(pos.y > 0.2, "ball should not tunnel through floor, y={}", pos.y);

	// Raycast downward from above should hit the floor or ball
	let hit = world.raycast(&Ray {
		origin: Vec3::new(0.0, 5.0, 0.0),
		direction: Vec3::new(0.0, -1.0, 0.0),
		max_distance: 20.0,
		mask: u32::MAX,
	});
	assert!(hit.is_some(), "downward raycast should hit scene geometry");

	// Raycast upward into empty sky should miss
	let miss = world.raycast(&Ray {
		origin: Vec3::new(0.0, 5.0, 0.0),
		direction: Vec3::new(0.0, 1.0, 0.0),
		max_distance: 20.0,
		mask: u32::MAX,
	});
	assert!(miss.is_none(), "upward raycast should miss");
}
