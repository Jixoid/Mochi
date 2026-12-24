// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use mochi_math::{Quat, Vec3};
use crate::body::{BodyDef, BodyHandle};
use crate::collider::{ColliderDef, ColliderHandle, ContactManifold, PhysicsEvent};
use crate::error::PhiResult;
use crate::joint::{DistanceJointDef, FixedJointDef, JointHandle, RevoluteJointDef, SpringJointDef};
use crate::ray::{Ray, RaycastHit, SweepHit};
use crate::world::PhysicsConfig;


pub trait AsAny: std::any::Any {
	fn as_any(&self) -> &dyn std::any::Any;
	fn as_any_mut(&mut self) -> &mut dyn std::any::Any;
}

impl<T: std::any::Any> AsAny for T {
	fn as_any(&self) -> &dyn std::any::Any {
		self
	}

	fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
		self
	}
}


pub trait PhiBackend: AsAny + Send + Sync {
	fn name(&self) -> &'static str;
	fn create_world(&self, config: &PhysicsConfig) -> PhiResult<Box<dyn PhiWorld>>;
}


pub trait PhiWorld: AsAny + Send + Sync {
	fn step(&mut self, dt: f32);

	fn gravity(&self) -> Vec3<f32>;
	fn set_gravity(&mut self, gravity: Vec3<f32>);

	fn create_body(&mut self, def: &BodyDef) -> PhiResult<BodyHandle>;
	fn destroy_body(&mut self, handle: BodyHandle) -> PhiResult<()>;

	fn is_body_valid(&self, handle: BodyHandle) -> bool;

	fn wake_body(&mut self, _handle: BodyHandle) -> PhiResult<()> {
		Ok(())
	}

	fn is_body_sleeping(&self, _handle: BodyHandle) -> PhiResult<bool> {
		Ok(false)
	}

	fn body_transform(&self, handle: BodyHandle) -> PhiResult<(Vec3<f32>, Quat<f32>)>;

	fn set_body_transform(&mut self, handle: BodyHandle, pos: Vec3<f32>, rot: Quat<f32>) -> PhiResult<()>;

	fn body_velocity(&self, handle: BodyHandle) -> PhiResult<(Vec3<f32>, Vec3<f32>)>;

	fn set_body_velocity(&mut self, handle: BodyHandle, linear: Vec3<f32>, angular: Vec3<f32>) -> PhiResult<()>;

	fn apply_force(&mut self, handle: BodyHandle, force: Vec3<f32>) -> PhiResult<()>;

	fn apply_impulse(&mut self, handle: BodyHandle, impulse: Vec3<f32>) -> PhiResult<()>;

	fn apply_torque(&mut self, handle: BodyHandle, torque: Vec3<f32>) -> PhiResult<()>;

	fn apply_force_at_point(&mut self, handle: BodyHandle, force: Vec3<f32>, point: Vec3<f32>) -> PhiResult<()>;

	fn apply_impulse_at_point(&mut self, handle: BodyHandle, impulse: Vec3<f32>, point: Vec3<f32>) -> PhiResult<()>;

	fn add_collider(&mut self, body: BodyHandle, def: &ColliderDef) -> PhiResult<ColliderHandle>;

	fn remove_collider(&mut self, collider: ColliderHandle) -> PhiResult<()>;

	fn add_distance_joint(&mut self, def: &DistanceJointDef) -> PhiResult<JointHandle>;

	fn add_revolute_joint(&mut self, def: &RevoluteJointDef) -> PhiResult<JointHandle>;

	fn add_fixed_joint(&mut self, _def: &FixedJointDef) -> PhiResult<JointHandle> {
		Err(crate::PhiError::UnsupportedFeature("FixedJoint".into()))
	}

	fn add_spring_joint(&mut self, _def: &SpringJointDef) -> PhiResult<JointHandle> {
		Err(crate::PhiError::UnsupportedFeature("SpringJoint".into()))
	}

	fn remove_joint(&mut self, joint: JointHandle) -> PhiResult<()>;

	fn raycast(&self, ray: &Ray) -> Option<RaycastHit>;

	fn raycast_all(&self, ray: &Ray) -> Vec<RaycastHit>;

	fn raycast_filtered(&self, ray: &Ray, ignore_body: Option<BodyHandle>) -> Option<RaycastHit> {
		match ignore_body {
			Some(ignored) if ignored.is_valid() => self.raycast_all(ray).into_iter().find(|hit| hit.body != ignored),
			_ => self.raycast(ray),
		}
	}

	fn sweep_sphere(&self, _origin: Vec3<f32>, _radius: f32, _direction: Vec3<f32>, _max_distance: f32, _mask: u32) -> Option<SweepHit> {
		None
	}

	fn sweep_sphere_filtered(
		&self,
		origin: Vec3<f32>,
		radius: f32,
		direction: Vec3<f32>,
		max_distance: f32,
		mask: u32,
		ignore_body: Option<BodyHandle>,
	) -> Option<SweepHit> {
		let hit = self.sweep_sphere(origin, radius, direction, max_distance, mask)?;
		if ignore_body.is_some_and(|ignored| ignored.is_valid() && hit.body == ignored) {
			None
		} else {
			Some(hit)
		}
	}

	#[allow(clippy::too_many_arguments)]
	fn sweep_capsule(
		&self,
		_origin: Vec3<f32>,
		_radius: f32,
		_height: f32,
		_rotation: Quat<f32>,
		_direction: Vec3<f32>,
		_max_distance: f32,
		_mask: u32,
	) -> Option<SweepHit> {
		None
	}

	#[allow(clippy::too_many_arguments)]
	fn sweep_capsule_filtered(
		&self,
		origin: Vec3<f32>,
		radius: f32,
		height: f32,
		rotation: Quat<f32>,
		direction: Vec3<f32>,
		max_distance: f32,
		mask: u32,
		ignore_body: Option<BodyHandle>,
	) -> Option<SweepHit> {
		let hit = self.sweep_capsule(origin, radius, height, rotation, direction, max_distance, mask)?;
		if ignore_body.is_some_and(|ignored| ignored.is_valid() && hit.body == ignored) {
			None
		} else {
			Some(hit)
		}
	}

	/// The way out of the bodies that a capsule is in; zero when it is free or the backend can not tell.
	fn push_out_capsule(
		&self,
		_origin: Vec3<f32>,
		_radius: f32,
		_height: f32,
		_rotation: Quat<f32>,
		_mask: u32,
		_ignore_body: Option<BodyHandle>,
	) -> Vec3<f32> {
		Vec3::ZERO
	}

	fn overlap_sphere(&self, _center: Vec3<f32>, _radius: f32, _mask: u32) -> Vec<BodyHandle> {
		Vec::new()
	}

	fn contact_manifolds(&self) -> Vec<ContactManifold>;

	fn contacts_for_body(&self, body: BodyHandle) -> Vec<ContactManifold>;

	fn events(&self) -> Vec<PhysicsEvent> {
		Vec::new()
	}

	fn clear_contacts(&mut self) {}
}
