// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use mochi_ecs::Component;
use mochi_math::{Quat, Vec3};
use mochi_phi::{BodyDef, BodyType, LockAxis};
use mochi_reflect::Reflect;


#[derive(Reflect, Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum BodyKind {
	/// Never moves; other bodies collide with it.
	Static,
	/// Moved by forces, gravity and collisions; the simulation writes its transform.
	#[default]
	Dynamic,
	/// Moved by its transform (scripts, animation); pushes dynamic bodies but is not pushed back.
	Kinematic,
}

#[derive(Reflect, Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct AxisLock {
	pub x: bool,
	pub y: bool,
	pub z: bool,
}

/// Makes the entity a physics body. Colliders on the entity and on descendants without their own body make up its
/// shape.
#[derive(Component, Copy, Clone, Debug, PartialEq)]
#[component(category = "Physics")]
pub struct RigidBody {
	pub kind: BodyKind,
	/// Kilograms; only dynamic bodies use it.
	#[reflect(range(0.0, 100000.0))]
	pub mass: f32,
	#[reflect(range(0.0, 100.0))]
	pub linear_damping: f32,
	#[reflect(range(0.0, 100.0))]
	pub angular_damping: f32,
	pub gravity_scale: f32,
	/// Continuous collision detection, for small fast bodies that would otherwise pass through thin geometry.
	pub ccd: bool,
	pub can_sleep: bool,
	/// World axes along which the body cannot move.
	pub lock_translation: AxisLock,
	/// World axes around which the body cannot turn.
	pub lock_rotation: AxisLock,
}

impl Default for RigidBody {
	fn default() -> Self {
		Self {
			kind: BodyKind::Dynamic,
			mass: 1.0,
			linear_damping: 0.05,
			angular_damping: 0.1,
			gravity_scale: 1.0,
			ccd: false,
			can_sleep: true,
			lock_translation: AxisLock::default(),
			lock_rotation: AxisLock::default(),
		}
	}
}

impl RigidBody {
	pub fn new(kind: BodyKind) -> Self {
		Self { kind, ..Self::default() }
	}

	pub(crate) fn to_def(self, position: Vec3<f32>, rotation: Quat<f32>, user_data: u64) -> BodyDef {
		let mut lock = LockAxis::empty();
		for (on, flag) in [
			(self.lock_translation.x, LockAxis::TranslationX),
			(self.lock_translation.y, LockAxis::TranslationY),
			(self.lock_translation.z, LockAxis::TranslationZ),
			(self.lock_rotation.x, LockAxis::RotationX),
			(self.lock_rotation.y, LockAxis::RotationY),
			(self.lock_rotation.z, LockAxis::RotationZ),
		] {
			lock.set(flag, on);
		}
		BodyDef {
			body_type: match self.kind {
				BodyKind::Static => BodyType::Static,
				BodyKind::Dynamic => BodyType::Dynamic,
				BodyKind::Kinematic => BodyType::Kinematic,
			},
			mass: if self.kind == BodyKind::Dynamic { self.mass } else { 0.0 },
			linear_damping: self.linear_damping,
			angular_damping: self.angular_damping,
			gravity_scale: self.gravity_scale,
			can_sleep: self.can_sleep,
			use_ccd: self.ccd,
			lock_axes: lock,
			position,
			rotation,
			user_data,
			..BodyDef::default()
		}
	}
}


/// Scene-wide physics settings, on the `Environment` entity.
#[derive(Component, Copy, Clone, Debug, PartialEq)]
#[component(name = "Physics", scene_setting)]
pub struct PhysicsSettings {
	/// m/s².
	pub gravity: Vec3<f32>,
}

impl Default for PhysicsSettings {
	fn default() -> Self {
		Self {
			gravity: Vec3::new(0.0, -9.81, 0.0),
		}
	}
}
