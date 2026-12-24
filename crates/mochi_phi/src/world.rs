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
use crate::traits::{PhiBackend, PhiWorld};


#[derive(Clone, Debug, PartialEq)]
pub struct PhysicsConfig {
	pub gravity: Vec3<f32>,
	pub fixed_timestep: f32,
	pub max_substeps: u32,
	pub velocity_iterations: u32,
	pub position_iterations: u32,
	pub allow_sleep: bool,
}

impl Default for PhysicsConfig {
	fn default() -> Self {
		Self {
			gravity: Vec3::new(0.0, -9.81, 0.0),
			fixed_timestep: 1.0 / 60.0,
			max_substeps: 4,
			velocity_iterations: 8,
			position_iterations: 3,
			allow_sleep: true,
		}
	}
}


pub struct PhysicsWorld {
	inner: Box<dyn PhiWorld>,
	config: PhysicsConfig,
	accumulator: f32,
}

impl PhysicsWorld {
	pub fn new(backend: &dyn PhiBackend, config: PhysicsConfig) -> PhiResult<Self> {
		let inner = backend.create_world(&config)?;
		Ok(Self {
			inner,
			config,
			accumulator: 0.0,
		})
	}

	pub fn from_world(inner: Box<dyn PhiWorld>, config: PhysicsConfig) -> Self {
		Self {
			inner,
			config,
			accumulator: 0.0,
		}
	}

	pub fn config(&self) -> &PhysicsConfig {
		&self.config
	}

	pub fn interpolation_alpha(&self) -> f32 {
		if self.config.fixed_timestep > 0.0 {
			(self.accumulator / self.config.fixed_timestep).clamp(0.0, 1.0)
		} else {
			0.0
		}
	}

	pub fn inner(&self) -> &dyn PhiWorld {
		self.inner.as_ref()
	}

	pub fn inner_mut(&mut self) -> &mut dyn PhiWorld {
		self.inner.as_mut()
	}

	pub fn step_direct(&mut self, dt: f32) {
		self.inner.step(dt);
	}

	#[inline]
	pub fn step(&mut self, dt: f32) {
		self.step_interpolated(dt);
	}

	pub fn step_interpolated(&mut self, delta_time: f32) {
		let clamped_dt = delta_time.min(0.1);
		self.accumulator += clamped_dt;

		let dt = self.config.fixed_timestep;
		let mut steps = 0;

		while self.accumulator >= dt && steps < self.config.max_substeps {
			self.inner.step(dt);
			self.accumulator -= dt;
			steps += 1;
		}

		if steps >= self.config.max_substeps {
			self.accumulator = 0.0;
		}
	}

	pub fn clear_contacts(&mut self) {
		self.accumulator = 0.0;
		self.inner.clear_contacts();
	}

	pub fn gravity(&self) -> Vec3<f32> {
		self.inner.gravity()
	}

	pub fn set_gravity(&mut self, gravity: Vec3<f32>) {
		self.inner.set_gravity(gravity);
	}

	pub fn create_body(&mut self, def: &BodyDef) -> PhiResult<BodyHandle> {
		self.inner.create_body(def)
	}

	pub fn destroy_body(&mut self, handle: BodyHandle) -> PhiResult<()> {
		self.inner.destroy_body(handle)
	}

	pub fn is_body_valid(&self, handle: BodyHandle) -> bool {
		self.inner.is_body_valid(handle)
	}

	pub fn wake_body(&mut self, handle: BodyHandle) -> PhiResult<()> {
		self.inner.wake_body(handle)
	}

	pub fn is_body_sleeping(&self, handle: BodyHandle) -> PhiResult<bool> {
		self.inner.is_body_sleeping(handle)
	}

	pub fn body_transform(&self, handle: BodyHandle) -> PhiResult<(Vec3<f32>, Quat<f32>)> {
		self.inner.body_transform(handle)
	}

	pub fn set_body_transform(&mut self, handle: BodyHandle, pos: Vec3<f32>, rot: Quat<f32>) -> PhiResult<()> {
		self.inner.set_body_transform(handle, pos, rot)
	}

	pub fn body_velocity(&self, handle: BodyHandle) -> PhiResult<(Vec3<f32>, Vec3<f32>)> {
		self.inner.body_velocity(handle)
	}

	pub fn set_body_velocity(&mut self, handle: BodyHandle, linear: Vec3<f32>, angular: Vec3<f32>) -> PhiResult<()> {
		self.inner.set_body_velocity(handle, linear, angular)
	}

	pub fn apply_force(&mut self, handle: BodyHandle, force: Vec3<f32>) -> PhiResult<()> {
		self.inner.apply_force(handle, force)
	}

	pub fn apply_impulse(&mut self, handle: BodyHandle, impulse: Vec3<f32>) -> PhiResult<()> {
		self.inner.apply_impulse(handle, impulse)
	}

	pub fn apply_torque(&mut self, handle: BodyHandle, torque: Vec3<f32>) -> PhiResult<()> {
		self.inner.apply_torque(handle, torque)
	}

	pub fn apply_force_at_point(&mut self, handle: BodyHandle, force: Vec3<f32>, point: Vec3<f32>) -> PhiResult<()> {
		self.inner.apply_force_at_point(handle, force, point)
	}

	pub fn apply_impulse_at_point(&mut self, handle: BodyHandle, impulse: Vec3<f32>, point: Vec3<f32>) -> PhiResult<()> {
		self.inner.apply_impulse_at_point(handle, impulse, point)
	}

	pub fn add_collider(&mut self, body: BodyHandle, def: &ColliderDef) -> PhiResult<ColliderHandle> {
		self.inner.add_collider(body, def)
	}

	pub fn remove_collider(&mut self, collider: ColliderHandle) -> PhiResult<()> {
		self.inner.remove_collider(collider)
	}

	pub fn add_distance_joint(&mut self, def: &DistanceJointDef) -> PhiResult<JointHandle> {
		self.inner.add_distance_joint(def)
	}

	pub fn add_revolute_joint(&mut self, def: &RevoluteJointDef) -> PhiResult<JointHandle> {
		self.inner.add_revolute_joint(def)
	}

	pub fn add_fixed_joint(&mut self, def: &FixedJointDef) -> PhiResult<JointHandle> {
		self.inner.add_fixed_joint(def)
	}

	pub fn add_spring_joint(&mut self, def: &SpringJointDef) -> PhiResult<JointHandle> {
		self.inner.add_spring_joint(def)
	}

	pub fn remove_joint(&mut self, joint: JointHandle) -> PhiResult<()> {
		self.inner.remove_joint(joint)
	}

	pub fn raycast(&self, ray: &Ray) -> Option<RaycastHit> {
		self.inner.raycast(ray)
	}

	pub fn raycast_all(&self, ray: &Ray) -> Vec<RaycastHit> {
		self.inner.raycast_all(ray)
	}

	pub fn raycast_filtered(&self, ray: &Ray, ignore_body: Option<BodyHandle>) -> Option<RaycastHit> {
		self.inner.raycast_filtered(ray, ignore_body)
	}

	pub fn sweep_sphere(&self, origin: Vec3<f32>, radius: f32, direction: Vec3<f32>, max_distance: f32, mask: u32) -> Option<SweepHit> {
		self.inner.sweep_sphere(origin, radius, direction, max_distance, mask)
	}

	pub fn sweep_sphere_filtered(
		&self,
		origin: Vec3<f32>,
		radius: f32,
		direction: Vec3<f32>,
		max_distance: f32,
		mask: u32,
		ignore_body: Option<BodyHandle>,
	) -> Option<SweepHit> {
		self
			.inner
			.sweep_sphere_filtered(origin, radius, direction, max_distance, mask, ignore_body)
	}

	#[allow(clippy::too_many_arguments)]
	pub fn sweep_capsule(
		&self,
		origin: Vec3<f32>,
		radius: f32,
		height: f32,
		rotation: Quat<f32>,
		direction: Vec3<f32>,
		max_distance: f32,
		mask: u32,
	) -> Option<SweepHit> {
		self
			.inner
			.sweep_capsule(origin, radius, height, rotation, direction, max_distance, mask)
	}

	#[allow(clippy::too_many_arguments)]
	pub fn sweep_capsule_filtered(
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
		self
			.inner
			.sweep_capsule_filtered(origin, radius, height, rotation, direction, max_distance, mask, ignore_body)
	}

	/// The way out of the bodies that a capsule is in; zero when it is free or the backend can not tell.
	pub fn push_out_capsule(
		&self,
		origin: Vec3<f32>,
		radius: f32,
		height: f32,
		rotation: Quat<f32>,
		mask: u32,
		ignore_body: Option<BodyHandle>,
	) -> Vec3<f32> {
		self.inner.push_out_capsule(origin, radius, height, rotation, mask, ignore_body)
	}

	pub fn overlap_sphere(&self, center: Vec3<f32>, radius: f32, mask: u32) -> Vec<BodyHandle> {
		self.inner.overlap_sphere(center, radius, mask)
	}

	pub fn contact_manifolds(&self) -> Vec<ContactManifold> {
		self.inner.contact_manifolds()
	}

	pub fn contacts_for_body(&self, body: BodyHandle) -> Vec<ContactManifold> {
		self.inner.contacts_for_body(body)
	}

	pub fn events(&self) -> Vec<PhysicsEvent> {
		self.inner.events()
	}
}
