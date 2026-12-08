// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use std::collections::{HashMap, HashSet};

use mochi_math::{Quat, Vec3};
use mochi_phi::{
	BodyDef, BodyHandle, ColliderDef, ColliderHandle, ContactManifold, DistanceJointDef, FixedJointDef, JointHandle, PhiBackend, PhiError,
	PhiResult, PhiWorld, PhysicsConfig, PhysicsEvent, Ray, RaycastHit, RevoluteJointDef, SpringJointDef, SweepHit,
};


#[derive(Default)]
pub struct DummyBackend;

impl PhiBackend for DummyBackend {
	fn name(&self) -> &'static str {
		"dummy"
	}

	fn create_world(&self, config: &PhysicsConfig) -> PhiResult<Box<dyn PhiWorld>> {
		Ok(Box::new(DummyWorld::new(config)))
	}
}


struct DummyBody {
	position: Vec3<f32>,
	rotation: Quat<f32>,
	linear_velocity: Vec3<f32>,
	angular_velocity: Vec3<f32>,
}

/// No-op physics world that tracks handles and transforms without running simulation.
pub struct DummyWorld {
	gravity: Vec3<f32>,
	next_body_id: u32,
	next_collider_id: u32,
	next_joint_id: u32,
	bodies: HashMap<BodyHandle, DummyBody>,
	colliders: HashSet<ColliderHandle>,
	joints: HashSet<JointHandle>,
}

impl DummyWorld {
	pub fn new(config: &PhysicsConfig) -> Self {
		Self {
			gravity: config.gravity,
			next_body_id: 1,
			next_collider_id: 1,
			next_joint_id: 1,
			bodies: HashMap::new(),
			colliders: HashSet::new(),
			joints: HashSet::new(),
		}
	}
}

impl PhiWorld for DummyWorld {
	fn step(&mut self, _dt: f32) {}

	fn gravity(&self) -> Vec3<f32> {
		self.gravity
	}

	fn set_gravity(&mut self, gravity: Vec3<f32>) {
		self.gravity = gravity;
	}

	fn create_body(&mut self, def: &BodyDef) -> PhiResult<BodyHandle> {
		let handle = BodyHandle(self.next_body_id);
		self.next_body_id += 1;
		self.bodies.insert(
			handle,
			DummyBody {
				position: def.position,
				rotation: def.rotation,
				linear_velocity: def.linear_velocity,
				angular_velocity: def.angular_velocity,
			},
		);
		Ok(handle)
	}

	fn destroy_body(&mut self, handle: BodyHandle) -> PhiResult<()> {
		self.bodies.remove(&handle).ok_or(PhiError::BodyNotFound(handle))?;
		Ok(())
	}

	fn is_body_valid(&self, handle: BodyHandle) -> bool {
		self.bodies.contains_key(&handle)
	}

	fn body_transform(&self, handle: BodyHandle) -> PhiResult<(Vec3<f32>, Quat<f32>)> {
		let b = self.bodies.get(&handle).ok_or(PhiError::BodyNotFound(handle))?;
		Ok((b.position, b.rotation))
	}

	fn set_body_transform(&mut self, handle: BodyHandle, pos: Vec3<f32>, rot: Quat<f32>) -> PhiResult<()> {
		let b = self.bodies.get_mut(&handle).ok_or(PhiError::BodyNotFound(handle))?;
		b.position = pos;
		b.rotation = rot;
		Ok(())
	}

	fn body_velocity(&self, handle: BodyHandle) -> PhiResult<(Vec3<f32>, Vec3<f32>)> {
		let b = self.bodies.get(&handle).ok_or(PhiError::BodyNotFound(handle))?;
		Ok((b.linear_velocity, b.angular_velocity))
	}

	fn set_body_velocity(&mut self, handle: BodyHandle, linear: Vec3<f32>, angular: Vec3<f32>) -> PhiResult<()> {
		let b = self.bodies.get_mut(&handle).ok_or(PhiError::BodyNotFound(handle))?;
		b.linear_velocity = linear;
		b.angular_velocity = angular;
		Ok(())
	}

	fn apply_force(&mut self, handle: BodyHandle, _force: Vec3<f32>) -> PhiResult<()> {
		if !self.bodies.contains_key(&handle) {
			return Err(PhiError::BodyNotFound(handle));
		}
		Ok(())
	}

	fn apply_impulse(&mut self, handle: BodyHandle, _impulse: Vec3<f32>) -> PhiResult<()> {
		if !self.bodies.contains_key(&handle) {
			return Err(PhiError::BodyNotFound(handle));
		}
		Ok(())
	}

	fn apply_torque(&mut self, handle: BodyHandle, _torque: Vec3<f32>) -> PhiResult<()> {
		if !self.bodies.contains_key(&handle) {
			return Err(PhiError::BodyNotFound(handle));
		}
		Ok(())
	}

	fn apply_force_at_point(&mut self, handle: BodyHandle, _force: Vec3<f32>, _point: Vec3<f32>) -> PhiResult<()> {
		if !self.bodies.contains_key(&handle) {
			return Err(PhiError::BodyNotFound(handle));
		}
		Ok(())
	}

	fn apply_impulse_at_point(&mut self, handle: BodyHandle, _impulse: Vec3<f32>, _point: Vec3<f32>) -> PhiResult<()> {
		if !self.bodies.contains_key(&handle) {
			return Err(PhiError::BodyNotFound(handle));
		}
		Ok(())
	}

	fn add_collider(&mut self, body: BodyHandle, _def: &ColliderDef) -> PhiResult<ColliderHandle> {
		if !self.bodies.contains_key(&body) {
			return Err(PhiError::BodyNotFound(body));
		}
		let handle = ColliderHandle(self.next_collider_id);
		self.next_collider_id += 1;
		self.colliders.insert(handle);
		Ok(handle)
	}

	fn remove_collider(&mut self, collider: ColliderHandle) -> PhiResult<()> {
		if self.colliders.remove(&collider) {
			Ok(())
		} else {
			Err(PhiError::ColliderNotFound(collider))
		}
	}

	fn add_distance_joint(&mut self, def: &DistanceJointDef) -> PhiResult<JointHandle> {
		if !self.bodies.contains_key(&def.body_a) {
			return Err(PhiError::BodyNotFound(def.body_a));
		}
		if !self.bodies.contains_key(&def.body_b) {
			return Err(PhiError::BodyNotFound(def.body_b));
		}
		let handle = JointHandle(self.next_joint_id);
		self.next_joint_id += 1;
		self.joints.insert(handle);
		Ok(handle)
	}

	fn add_revolute_joint(&mut self, def: &RevoluteJointDef) -> PhiResult<JointHandle> {
		if !self.bodies.contains_key(&def.body_a) {
			return Err(PhiError::BodyNotFound(def.body_a));
		}
		if !self.bodies.contains_key(&def.body_b) {
			return Err(PhiError::BodyNotFound(def.body_b));
		}
		let handle = JointHandle(self.next_joint_id);
		self.next_joint_id += 1;
		self.joints.insert(handle);
		Ok(handle)
	}

	fn add_fixed_joint(&mut self, def: &FixedJointDef) -> PhiResult<JointHandle> {
		if !self.bodies.contains_key(&def.body_a) {
			return Err(PhiError::BodyNotFound(def.body_a));
		}
		if !self.bodies.contains_key(&def.body_b) {
			return Err(PhiError::BodyNotFound(def.body_b));
		}
		let handle = JointHandle(self.next_joint_id);
		self.next_joint_id += 1;
		self.joints.insert(handle);
		Ok(handle)
	}

	fn add_spring_joint(&mut self, def: &SpringJointDef) -> PhiResult<JointHandle> {
		if !self.bodies.contains_key(&def.body_a) {
			return Err(PhiError::BodyNotFound(def.body_a));
		}
		if !self.bodies.contains_key(&def.body_b) {
			return Err(PhiError::BodyNotFound(def.body_b));
		}
		let handle = JointHandle(self.next_joint_id);
		self.next_joint_id += 1;
		self.joints.insert(handle);
		Ok(handle)
	}

	fn remove_joint(&mut self, joint: JointHandle) -> PhiResult<()> {
		if self.joints.remove(&joint) {
			Ok(())
		} else {
			Err(PhiError::JointNotFound(joint))
		}
	}

	fn raycast(&self, _ray: &Ray) -> Option<RaycastHit> {
		None
	}

	fn raycast_all(&self, _ray: &Ray) -> Vec<RaycastHit> {
		Vec::new()
	}

	fn sweep_sphere(&self, _origin: Vec3<f32>, _radius: f32, _direction: Vec3<f32>, _max_distance: f32, _mask: u32) -> Option<SweepHit> {
		None
	}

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

	fn overlap_sphere(&self, _center: Vec3<f32>, _radius: f32, _mask: u32) -> Vec<BodyHandle> {
		Vec::new()
	}

	fn contact_manifolds(&self) -> Vec<ContactManifold> {
		Vec::new()
	}

	fn contacts_for_body(&self, _body: BodyHandle) -> Vec<ContactManifold> {
		Vec::new()
	}

	fn events(&self) -> Vec<PhysicsEvent> {
		Vec::new()
	}
}


#[cfg(test)]
mod tests {
	use super::*;
	use mochi_phi::ColliderShape;

	#[test]
	fn dummy_world_tracks_handles_and_is_noop() {
		let backend = DummyBackend;
		assert_eq!(backend.name(), "dummy");

		let mut world = backend.create_world(&PhysicsConfig::default()).unwrap();
		let b = world
			.create_body(&BodyDef::dynamic().with_position(Vec3::new(1.0, 2.0, 3.0)))
			.unwrap();
		assert!(world.is_body_valid(b));

		let c = world.add_collider(b, &ColliderDef::new(ColliderShape::sphere(0.5))).unwrap();
		world.step(1.0 / 60.0);

		let (pos, _) = world.body_transform(b).unwrap();
		assert_eq!(pos, Vec3::new(1.0, 2.0, 3.0));
		assert!(world.raycast(&Ray::new(Vec3::ZERO, Vec3::new(0.0, -1.0, 0.0), 10.0)).is_none());

		world.remove_collider(c).unwrap();
		world.destroy_body(b).unwrap();
		assert!(!world.is_body_valid(b));
	}
}
