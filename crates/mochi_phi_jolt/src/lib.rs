// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::collections::HashMap;

use mochi_math::{Quat as MQuat, Vec3 as MVec3};
use mochi_phi::{
	BodyDef, BodyHandle, BodyType, ColliderDef, ColliderHandle, ColliderShape, ContactManifold, ContactPoint, DistanceJointDef,
	FixedJointDef, JointHandle, LockAxis, PhiBackend, PhiError, PhiResult, PhiWorld, PhysicsConfig, PhysicsEvent, Ray, RaycastHit, RevoluteJointDef,
	SpringJointDef, SweepHit,
};
use oxijolt::{
	Activation, AllowedDofs, AnyConstraintId, BodyId, BodySettings, CollideShape, CompoundChild, ContactEvent, DistanceConstraintSettings, DistanceRange,
	EventSettings, FixedConstraintSettings, HingeConstraintSettings, MotionQuality, ObjectLayer, PhysicsWorld as JoltPhysicsWorld,
	Quat as JQuat, QueryFilter, RVec3 as JRVec3, RayCast, Shape, ShapeCast, SpringSettings, Vec3 as JVec3, WorldSettings,
};


#[inline]
fn to_jvec3(v: MVec3<f32>) -> JVec3 {
	JVec3::new(v.x, v.y, v.z)
}

#[inline]
fn to_jrvec3(v: MVec3<f32>) -> JRVec3 {
	JRVec3::new(v.x as _, v.y as _, v.z as _)
}

#[inline]
fn from_jvec3(v: JVec3) -> MVec3<f32> {
	MVec3::new(v.x, v.y, v.z)
}

#[inline]
fn from_jrvec3(v: JRVec3) -> MVec3<f32> {
	MVec3::new(v.x, v.y, v.z)
}

#[inline]
fn to_jquat(q: MQuat<f32>) -> JQuat {
	let n = q.normalize();
	JQuat::from_xyzw(n.x, n.y, n.z, n.w)
}

#[inline]
fn from_jquat(q: JQuat) -> MQuat<f32> {
	MQuat::new(q.x, q.y, q.z, q.w)
}

/// `None` when no translation is left.
fn allowed_dofs(lock: LockAxis) -> Option<AllowedDofs> {
	let axes = [
		(LockAxis::TranslationX, AllowedDofs::TRANSLATION_X),
		(LockAxis::TranslationY, AllowedDofs::TRANSLATION_Y),
		(LockAxis::TranslationZ, AllowedDofs::TRANSLATION_Z),
		(LockAxis::RotationX, AllowedDofs::ROTATION_X),
		(LockAxis::RotationY, AllowedDofs::ROTATION_Y),
		(LockAxis::RotationZ, AllowedDofs::ROTATION_Z),
	];
	let mut free = axes.iter().filter(|(axis, _)| !lock.contains(*axis)).map(|(_, dof)| *dof);
	let first = free.next().filter(|_| !lock.contains(LockAxis::TranslationX | LockAxis::TranslationY | LockAxis::TranslationZ))?;
	Some(free.fold(first, |all, dof| all | dof))
}

fn ortho_normal(axis: MVec3<f32>) -> MVec3<f32> {
	let a = axis.normalize();
	let ref_v = if a.x.abs() < 0.9 {
		MVec3::new(1.0, 0.0, 0.0)
	} else {
		MVec3::new(0.0, 1.0, 0.0)
	};
	a.cross(&ref_v).normalize()
}


#[derive(Default)]
pub struct JoltBackend;

impl JoltBackend {
	pub fn create_world_with_threads(&self, config: &PhysicsConfig, threads: usize) -> PhiResult<Box<dyn PhiWorld>> {
		let world = JoltWorld::new_with_threads(config, Some(threads))?;
		Ok(Box::new(world))
	}
}

impl PhiBackend for JoltBackend {
	fn name(&self) -> &'static str {
		"jolt"
	}

	fn create_world(&self, config: &PhysicsConfig) -> PhiResult<Box<dyn PhiWorld>> {
		let world = JoltWorld::new_with_threads(config, None)?;
		Ok(Box::new(world))
	}
}


struct BodyRecord {
	jolt_id: BodyId,
	body_type: BodyType,
	mass: f32,
	colliders: Vec<(ColliderHandle, ColliderDef)>,
	layer_bits: u32,
	is_trigger: bool,
}

pub struct JoltWorld {
	world: JoltPhysicsWorld,
	gravity: MVec3<f32>,
	next_body_id: u32,
	next_collider_id: u32,
	next_joint_id: u32,
	bodies: HashMap<BodyHandle, BodyRecord>,
	jolt_to_body: HashMap<BodyId, BodyHandle>,
	collider_to_body: HashMap<ColliderHandle, BodyHandle>,
	joints: HashMap<JointHandle, AnyConstraintId>,
	manifolds: Vec<ContactManifold>,
	events: Vec<PhysicsEvent>,
}

impl JoltWorld {
	pub fn new(config: &PhysicsConfig) -> PhiResult<Self> {
		Self::new_with_threads(config, None)
	}

	pub fn new_with_threads(config: &PhysicsConfig, threads: Option<usize>) -> PhiResult<Self> {
		let mut settings = WorldSettings::default()
			.max_bodies(65_536)
			.max_body_pairs(131_072)
			.max_contact_constraints(65_536)
			.temp_allocator_size(32 * 1024 * 1024);
		if let Some(t) = threads {
			if t <= 1 {
				settings = settings.single_threaded();
			} else {
				settings = settings.worker_threads((t - 1).min(64) as u32);
			}
		}
		let mut world = JoltPhysicsWorld::new(settings).map_err(|e| PhiError::SimulationError(format!("Jolt init failed: {e}")))?;
		let g = config.gravity;
		world
			.set_gravity(to_jvec3(g))
			.map_err(|e| PhiError::SimulationError(format!("Jolt set_gravity failed: {e}")))?;
		world.set_event_settings(EventSettings::default().contacts(true).persisted_contacts(true));

		Ok(Self {
			world,
			gravity: g,
			next_body_id: 1,
			next_collider_id: 1,
			next_joint_id: 1,
			bodies: HashMap::new(),
			jolt_to_body: HashMap::new(),
			collider_to_body: HashMap::new(),
			joints: HashMap::new(),
			manifolds: Vec::new(),
			events: Vec::new(),
		})
	}

	fn get_jolt_id(&self, handle: BodyHandle) -> PhiResult<BodyId> {
		self.bodies.get(&handle).map(|r| r.jolt_id).ok_or(PhiError::BodyNotFound(handle))
	}

	fn first_collider_for_body(&self, body: BodyHandle) -> ColliderHandle {
		self
			.bodies
			.get(&body)
			.and_then(|r| r.colliders.first().map(|(h, _)| *h))
			.unwrap_or(ColliderHandle::INVALID)
	}

	fn build_shape(shape: &ColliderShape) -> PhiResult<Shape> {
		match shape {
			ColliderShape::Sphere { radius } => Shape::new_sphere(radius.max(0.01)).map_err(|e| PhiError::InvalidShape(format!("{e}"))),
			ColliderShape::Box { half_extents } => Shape::new_box(JVec3::new(
				half_extents.x.max(0.01),
				half_extents.y.max(0.01),
				half_extents.z.max(0.01),
			))
			.map_err(|e| PhiError::InvalidShape(format!("{e}"))),
			ColliderShape::Capsule { radius, height } => {
				Shape::new_capsule((height * 0.5).max(0.01), radius.max(0.01)).map_err(|e| PhiError::InvalidShape(format!("{e}")))
			}
			ColliderShape::Cylinder { radius, height } => {
				Shape::new_cylinder((height * 0.5).max(0.01), radius.max(0.01)).map_err(|e| PhiError::InvalidShape(format!("{e}")))
			}
			ColliderShape::ConvexHull { vertices } => {
				let pts: Vec<JVec3> = vertices.iter().copied().map(to_jvec3).collect();
				Shape::new_convex_hull(&pts).map_err(|e| PhiError::InvalidShape(format!("{e}")))
			}
			ColliderShape::TriMesh { vertices, indices } => {
				let verts: Vec<JVec3> = vertices.iter().copied().map(to_jvec3).collect();
				let tris: Vec<[u32; 3]> = indices.as_chunks::<3>().0.iter().map(|c| [c[0], c[1], c[2]]).collect();
				let (mesh_shape, _dropped) = Shape::new_mesh(&verts, &tris).map_err(|e| PhiError::InvalidShape(format!("{e}")))?;
				Ok(mesh_shape)
			}
		}
	}

	fn rebuild_body_shape(&mut self, handle: BodyHandle) -> PhiResult<()> {
		let Some(rec) = self.bodies.get_mut(&handle) else {
			return Err(PhiError::BodyNotFound(handle));
		};

		let mut built_shapes: Vec<(Shape, &ColliderDef)> = Vec::with_capacity(rec.colliders.len());
		let mut layer_bits = 0u32;
		let mut is_trigger = false;
		let mut friction = 0.4f32;
		let mut restitution = 0.0f32;

		for (_ch, def) in &rec.colliders {
			let sh = Self::build_shape(&def.shape)?;
			layer_bits |= def.filter.layer;
			is_trigger |= def.is_trigger;
			friction = def.material.friction;
			restitution = def.material.restitution;
			built_shapes.push((sh, def));
		}

		if layer_bits == 0 {
			layer_bits = 1;
		}
		rec.layer_bits = layer_bits;
		rec.is_trigger = is_trigger;

		let final_shape = if built_shapes.is_empty() {
			Shape::new_sphere(0.05).map_err(|e| PhiError::InvalidShape(format!("{e}")))?
		} else if built_shapes.len() == 1
			&& built_shapes[0].1.offset_position.dot(&built_shapes[0].1.offset_position) < 1e-8
			&& (built_shapes[0].1.offset_rotation.w.abs() - 1.0).abs() < 1e-5
		{
			built_shapes.remove(0).0
		} else {
			let children: Vec<CompoundChild<'_>> = built_shapes
				.iter()
				.enumerate()
				.map(|(idx, (sh, def))| CompoundChild {
					shape: sh,
					position: to_jvec3(def.offset_position),
					rotation: to_jquat(def.offset_rotation),
					user_data: idx as u32,
				})
				.collect();
			Shape::new_compound(&children).map_err(|e| PhiError::InvalidShape(format!("{e}")))?
		};

		let jolt_id = rec.jolt_id;
		let mass_override = if rec.body_type == BodyType::Dynamic && rec.mass > 0.0 {
			Some(rec.mass)
		} else {
			None
		};
		let act = if rec.body_type == BodyType::Static {
			Activation::DontActivate
		} else {
			Activation::Activate
		};

		let mut body = self.world.body_mut(jolt_id).map_err(|_| PhiError::BodyNotFound(handle))?;
		body
			.set_shape(&final_shape, mass_override, act)
			.map_err(|e| PhiError::SimulationError(format!("Jolt set_shape failed: {e}")))?;
		let _ = body.set_friction(friction.clamp(0.0, 10.0));
		let _ = body.set_restitution(restitution.clamp(0.0, 1.0));
		let _ = body.set_is_sensor(is_trigger, Activation::DontActivate);

		Ok(())
	}

	/// What rays and sweeps hit.
	fn is_solid(&self, jolt_id: BodyId, mask: u32) -> bool {
		let body = self.jolt_to_body.get(&jolt_id).and_then(|bh| self.bodies.get(bh));
		body.is_none_or(|r| !r.is_trigger) && self.body_matches_mask(jolt_id, mask)
	}

	fn body_matches_mask(&self, jolt_id: BodyId, mask: u32) -> bool {
		if mask == u32::MAX {
			return true;
		}
		self
			.jolt_to_body
			.get(&jolt_id)
			.and_then(|bh| self.bodies.get(bh))
			.is_some_and(|r| (r.layer_bits & mask) != 0)
	}
}

impl PhiWorld for JoltWorld {
	fn step(&mut self, dt: f32) {
		self.manifolds.clear();
		self.events.clear();

		if dt <= 0.0 {
			return;
		}

		let _ = self.world.step(dt);

		let drained = self.world.take_events();
		for ev in drained.contacts {
			match ev {
				ContactEvent::Added { manifold, .. } => {
					let Some(&body_a) = self.jolt_to_body.get(&manifold.pair.body1) else {
						continue;
					};
					let Some(&body_b) = self.jolt_to_body.get(&manifold.pair.body2) else {
						continue;
					};
					let is_trigger = self.bodies.get(&body_a).is_some_and(|r| r.is_trigger) || self.bodies.get(&body_b).is_some_and(|r| r.is_trigger);
					if is_trigger {
						self.events.push(PhysicsEvent::TriggerEnter { body_a, body_b });
					} else {
						self.events.push(PhysicsEvent::CollisionEnter { body_a, body_b });
					}
					let normal = from_jvec3(manifold.normal);
					let depth = manifold.penetration_depth;
					let points = manifold
						.points
						.iter()
						.map(|p| ContactPoint {
							position: from_jrvec3(p.point_on1),
							normal,
							penetration_depth: depth,
							normal_impulse: 0.0,
							tangent_impulse: 0.0,
						})
						.collect();
					self.manifolds.push(ContactManifold { body_a, body_b, points });
				}
				ContactEvent::Persisted { manifold, .. } => {
					let Some(&body_a) = self.jolt_to_body.get(&manifold.pair.body1) else {
						continue;
					};
					let Some(&body_b) = self.jolt_to_body.get(&manifold.pair.body2) else {
						continue;
					};
					let normal = from_jvec3(manifold.normal);
					let depth = manifold.penetration_depth;
					let points = manifold
						.points
						.iter()
						.map(|p| ContactPoint {
							position: from_jrvec3(p.point_on1),
							normal,
							penetration_depth: depth,
							normal_impulse: 0.0,
							tangent_impulse: 0.0,
						})
						.collect();
					self.manifolds.push(ContactManifold { body_a, body_b, points });
				}
				ContactEvent::Removed(pair) => {
					let Some(&body_a) = self.jolt_to_body.get(&pair.body1) else {
						continue;
					};
					let Some(&body_b) = self.jolt_to_body.get(&pair.body2) else {
						continue;
					};
					let is_trigger = self.bodies.get(&body_a).is_some_and(|r| r.is_trigger) || self.bodies.get(&body_b).is_some_and(|r| r.is_trigger);
					if is_trigger {
						self.events.push(PhysicsEvent::TriggerExit { body_a, body_b });
					} else {
						self.events.push(PhysicsEvent::CollisionExit { body_a, body_b });
					}
				}
			}
		}
	}

	fn gravity(&self) -> MVec3<f32> {
		self.gravity
	}

	fn set_gravity(&mut self, gravity: MVec3<f32>) {
		self.gravity = gravity;
		let _ = self.world.set_gravity(to_jvec3(gravity));
	}

	fn create_body(&mut self, def: &BodyDef) -> PhiResult<BodyHandle> {
		let handle = BodyHandle(self.next_body_id);
		self.next_body_id += 1;

		let placeholder = Shape::new_sphere(0.05).map_err(|e| PhiError::InvalidShape(format!("{e}")))?;

		let mut settings = match def.body_type {
			BodyType::Static => BodySettings::new_static().object_layer(ObjectLayer::NON_MOVING),
			BodyType::Kinematic => BodySettings::new_kinematic()
				.object_layer(ObjectLayer::MOVING)
				.activation(Activation::Activate),
			BodyType::Dynamic => {
				let mut s = BodySettings::new_dynamic()
					.object_layer(ObjectLayer::MOVING)
					.linear_velocity(to_jvec3(def.linear_velocity))
					.angular_velocity(to_jvec3(def.angular_velocity))
					.linear_damping(def.linear_damping.max(0.0))
					.angular_damping(def.angular_damping.max(0.0))
					.gravity_factor(def.gravity_scale)
					.allow_sleeping(def.can_sleep)
					.motion_quality(if def.use_ccd {
						MotionQuality::LinearCast
					} else {
						MotionQuality::Discrete
					})
					.activation(Activation::Activate);
				if def.mass > 0.0 {
					s = s.mass(def.mass);
				}
				s
			}
		};

		if def.body_type == BodyType::Dynamic && !def.lock_axes.is_empty() {
			let free = allowed_dofs(def.lock_axes);
			match free {
				Some(free) => settings = settings.allowed_dofs(free),
				// Jolt has no body that only turns.
				None => return Err(PhiError::SimulationError("Jolt cannot lock every translation axis; use a kinematic body".into())),
			}
		}

		settings = settings
			.position(to_jrvec3(def.position))
			.rotation(to_jquat(def.rotation))
			.user_data(handle.0 as u64);

		let jolt_id = self
			.world
			.create_body(&placeholder, &settings)
			.map_err(|e| PhiError::SimulationError(format!("Jolt create_body failed: {e}")))?;

		self.jolt_to_body.insert(jolt_id, handle);
		self.bodies.insert(
			handle,
			BodyRecord {
				jolt_id,
				body_type: def.body_type,
				mass: def.mass,
				colliders: Vec::new(),
				layer_bits: 1,
				is_trigger: false,
			},
		);

		Ok(handle)
	}

	fn destroy_body(&mut self, handle: BodyHandle) -> PhiResult<()> {
		let rec = self.bodies.remove(&handle).ok_or(PhiError::BodyNotFound(handle))?;
		self.jolt_to_body.remove(&rec.jolt_id);
		for (ch, _) in &rec.colliders {
			self.collider_to_body.remove(ch);
		}
		self
			.world
			.remove_body(rec.jolt_id)
			.map_err(|e| PhiError::SimulationError(format!("Jolt remove_body failed: {e}")))
	}

	fn is_body_valid(&self, handle: BodyHandle) -> bool {
		self.bodies.get(&handle).is_some_and(|r| self.world.contains_body(r.jolt_id))
	}

	fn wake_body(&mut self, handle: BodyHandle) -> PhiResult<()> {
		let jid = self.get_jolt_id(handle)?;
		let mut b = self.world.body_mut(jid).map_err(|_| PhiError::BodyNotFound(handle))?;
		b.activate();
		Ok(())
	}

	fn is_body_sleeping(&self, handle: BodyHandle) -> PhiResult<bool> {
		let jid = self.get_jolt_id(handle)?;
		let b = self.world.body(jid).map_err(|_| PhiError::BodyNotFound(handle))?;
		Ok(b.is_sleeping())
	}

	fn body_transform(&self, handle: BodyHandle) -> PhiResult<(MVec3<f32>, MQuat<f32>)> {
		let jid = self.get_jolt_id(handle)?;
		let b = self.world.body(jid).map_err(|_| PhiError::BodyNotFound(handle))?;
		Ok((from_jrvec3(b.position()), from_jquat(b.rotation())))
	}

	fn set_body_transform(&mut self, handle: BodyHandle, pos: MVec3<f32>, rot: MQuat<f32>) -> PhiResult<()> {
		let jid = self.get_jolt_id(handle)?;
		let mut b = self.world.body_mut(jid).map_err(|_| PhiError::BodyNotFound(handle))?;
		b.set_position_and_rotation(to_jrvec3(pos), to_jquat(rot), Activation::Activate)
			.map_err(|e| PhiError::SimulationError(format!("Jolt set_position_and_rotation failed: {e}")))
	}

	fn body_velocity(&self, handle: BodyHandle) -> PhiResult<(MVec3<f32>, MVec3<f32>)> {
		let jid = self.get_jolt_id(handle)?;
		let b = self.world.body(jid).map_err(|_| PhiError::BodyNotFound(handle))?;
		Ok((from_jvec3(b.linear_velocity()), from_jvec3(b.angular_velocity())))
	}

	fn set_body_velocity(&mut self, handle: BodyHandle, linear: MVec3<f32>, angular: MVec3<f32>) -> PhiResult<()> {
		let jid = self.get_jolt_id(handle)?;
		let mut b = self.world.body_mut(jid).map_err(|_| PhiError::BodyNotFound(handle))?;
		b.set_linear_velocity(to_jvec3(linear))
			.map_err(|e| PhiError::SimulationError(format!("Jolt set_linear_velocity failed: {e}")))?;
		b.set_angular_velocity(to_jvec3(angular))
			.map_err(|e| PhiError::SimulationError(format!("Jolt set_angular_velocity failed: {e}")))?;
		Ok(())
	}

	fn apply_force(&mut self, handle: BodyHandle, force: MVec3<f32>) -> PhiResult<()> {
		let jid = self.get_jolt_id(handle)?;
		let mut b = self.world.body_mut(jid).map_err(|_| PhiError::BodyNotFound(handle))?;
		b.add_force(to_jvec3(force))
			.map_err(|e| PhiError::SimulationError(format!("Jolt add_force failed: {e}")))
	}

	fn apply_impulse(&mut self, handle: BodyHandle, impulse: MVec3<f32>) -> PhiResult<()> {
		let jid = self.get_jolt_id(handle)?;
		let mut b = self.world.body_mut(jid).map_err(|_| PhiError::BodyNotFound(handle))?;
		b.add_impulse(to_jvec3(impulse))
			.map_err(|e| PhiError::SimulationError(format!("Jolt add_impulse failed: {e}")))
	}

	fn apply_torque(&mut self, handle: BodyHandle, torque: MVec3<f32>) -> PhiResult<()> {
		let jid = self.get_jolt_id(handle)?;
		let mut b = self.world.body_mut(jid).map_err(|_| PhiError::BodyNotFound(handle))?;
		b.add_torque(to_jvec3(torque))
			.map_err(|e| PhiError::SimulationError(format!("Jolt add_torque failed: {e}")))
	}

	fn apply_force_at_point(&mut self, handle: BodyHandle, force: MVec3<f32>, point: MVec3<f32>) -> PhiResult<()> {
		let jid = self.get_jolt_id(handle)?;
		let mut b = self.world.body_mut(jid).map_err(|_| PhiError::BodyNotFound(handle))?;
		b.add_force_at_point(to_jvec3(force), to_jrvec3(point))
			.map_err(|e| PhiError::SimulationError(format!("Jolt add_force_at_point failed: {e}")))
	}

	fn apply_impulse_at_point(&mut self, handle: BodyHandle, impulse: MVec3<f32>, point: MVec3<f32>) -> PhiResult<()> {
		let jid = self.get_jolt_id(handle)?;
		let mut b = self.world.body_mut(jid).map_err(|_| PhiError::BodyNotFound(handle))?;
		b.add_impulse_at_point(to_jvec3(impulse), to_jrvec3(point))
			.map_err(|e| PhiError::SimulationError(format!("Jolt add_impulse_at_point failed: {e}")))
	}

	fn add_collider(&mut self, body: BodyHandle, def: &ColliderDef) -> PhiResult<ColliderHandle> {
		if !self.bodies.contains_key(&body) {
			return Err(PhiError::BodyNotFound(body));
		}
		let ch = ColliderHandle(self.next_collider_id);
		self.next_collider_id += 1;

		self.bodies.get_mut(&body).unwrap().colliders.push((ch, def.clone()));
		self.collider_to_body.insert(ch, body);
		self.rebuild_body_shape(body)?;
		Ok(ch)
	}

	fn remove_collider(&mut self, collider: ColliderHandle) -> PhiResult<()> {
		let body = self
			.collider_to_body
			.remove(&collider)
			.ok_or(PhiError::ColliderNotFound(collider))?;
		if let Some(rec) = self.bodies.get_mut(&body) {
			rec.colliders.retain(|(ch, _)| *ch != collider);
			self.rebuild_body_shape(body)?;
		}
		Ok(())
	}

	fn add_distance_joint(&mut self, def: &DistanceJointDef) -> PhiResult<JointHandle> {
		let jid_a = self.get_jolt_id(def.body_a)?;
		let jid_b = self.get_jolt_id(def.body_b)?;
		let (pos_a, rot_a) = self.body_transform(def.body_a)?;
		let (pos_b, rot_b) = self.body_transform(def.body_b)?;
		let p1 = pos_a + rot_a * def.local_anchor_a;
		let p2 = pos_b + rot_b * def.local_anchor_b;
		let dist = def.target_distance.max(0.0);

		let settings = DistanceConstraintSettings::new(to_jrvec3(p1), to_jrvec3(p2)).range(DistanceRange::Range { min: dist, max: dist });
		let cid = self
			.world
			.create_constraint(jid_a, jid_b, &settings)
			.map_err(|e| PhiError::SimulationError(format!("Jolt distance constraint failed: {e}")))?;

		let jh = JointHandle(self.next_joint_id);
		self.next_joint_id += 1;
		self.joints.insert(jh, cid.into());
		Ok(jh)
	}

	fn add_revolute_joint(&mut self, def: &RevoluteJointDef) -> PhiResult<JointHandle> {
		let jid_a = self.get_jolt_id(def.body_a)?;
		let jid_b = self.get_jolt_id(def.body_b)?;
		let (pos_a, rot_a) = self.body_transform(def.body_a)?;
		let anchor = pos_a + rot_a * def.local_anchor_a;
		let axis = (rot_a * def.local_axis_a).normalize();
		let normal = ortho_normal(axis);

		let mut settings = HingeConstraintSettings::new(to_jrvec3(anchor), to_jvec3(axis), to_jvec3(normal));
		if def.enable_limits {
			settings = settings.limits(def.lower_angle_rad, def.upper_angle_rad);
		}
		let cid = self
			.world
			.create_constraint(jid_a, jid_b, &settings)
			.map_err(|e| PhiError::SimulationError(format!("Jolt hinge constraint failed: {e}")))?;

		let jh = JointHandle(self.next_joint_id);
		self.next_joint_id += 1;
		self.joints.insert(jh, cid.into());
		Ok(jh)
	}

	fn add_fixed_joint(&mut self, def: &FixedJointDef) -> PhiResult<JointHandle> {
		let jid_a = self.get_jolt_id(def.body_a)?;
		let jid_b = self.get_jolt_id(def.body_b)?;
		let (pos_a, rot_a) = self.body_transform(def.body_a)?;
		let anchor = pos_a + rot_a * def.local_anchor_a;

		let settings = FixedConstraintSettings::new(to_jrvec3(anchor), JVec3::new(1.0, 0.0, 0.0), JVec3::new(0.0, 1.0, 0.0));
		let cid = self
			.world
			.create_constraint(jid_a, jid_b, &settings)
			.map_err(|e| PhiError::SimulationError(format!("Jolt fixed constraint failed: {e}")))?;

		let jh = JointHandle(self.next_joint_id);
		self.next_joint_id += 1;
		self.joints.insert(jh, cid.into());
		Ok(jh)
	}

	fn add_spring_joint(&mut self, def: &SpringJointDef) -> PhiResult<JointHandle> {
		let jid_a = self.get_jolt_id(def.body_a)?;
		let jid_b = self.get_jolt_id(def.body_b)?;
		let (pos_a, rot_a) = self.body_transform(def.body_a)?;
		let (pos_b, rot_b) = self.body_transform(def.body_b)?;
		let p1 = pos_a + rot_a * def.local_anchor_a;
		let p2 = pos_b + rot_b * def.local_anchor_b;
		let rest = def.rest_length.max(0.0);

		let settings = DistanceConstraintSettings::new(to_jrvec3(p1), to_jrvec3(p2))
			.range(DistanceRange::Range { min: rest, max: rest })
			.limits_spring(SpringSettings::StiffnessAndDamping {
				stiffness: def.stiffness.max(0.0),
				damping: def.damping.max(0.0),
			});
		let cid = self
			.world
			.create_constraint(jid_a, jid_b, &settings)
			.map_err(|e| PhiError::SimulationError(format!("Jolt spring constraint failed: {e}")))?;

		let jh = JointHandle(self.next_joint_id);
		self.next_joint_id += 1;
		self.joints.insert(jh, cid.into());
		Ok(jh)
	}

	fn remove_joint(&mut self, joint: JointHandle) -> PhiResult<()> {
		let cid = self.joints.remove(&joint).ok_or(PhiError::JointNotFound(joint))?;
		self
			.world
			.remove_constraint(cid)
			.map_err(|e| PhiError::SimulationError(format!("Jolt remove_constraint failed: {e}")))
	}

	fn raycast(&self, ray: &Ray) -> Option<RaycastHit> {
		self.raycast_filtered(ray, None)
	}

	fn raycast_all(&self, ray: &Ray) -> Vec<RaycastHit> {
		let dir = ray.direction.normalize() * ray.max_distance.max(0.0);
		let jray = RayCast::new(to_jrvec3(ray.origin), to_jvec3(dir));
		let mask = ray.mask;
		let keep = |bid: BodyId| self.is_solid(bid, mask);
		let filter = QueryFilter::new().body_filter(&keep);

		let Ok(hits) = self.world.cast_ray_all(&jray, &filter) else {
			return Vec::new();
		};
		let mut out: Vec<RaycastHit> = hits
			.into_iter()
			.filter_map(|h| {
				let body = *self.jolt_to_body.get(&h.body)?;
				Some(RaycastHit {
					body,
					collider: self.first_collider_for_body(body),
					point: from_jrvec3(jray.point_at(h.fraction)),
					normal: from_jvec3(h.normal),
					distance: h.distance,
				})
			})
			.collect();
		out.sort_by(|a, b| a.distance.partial_cmp(&b.distance).unwrap_or(std::cmp::Ordering::Equal));
		out
	}

	fn raycast_filtered(&self, ray: &Ray, ignore_body: Option<BodyHandle>) -> Option<RaycastHit> {
		let dir = ray.direction.normalize() * ray.max_distance.max(0.0);
		let jray = RayCast::new(to_jrvec3(ray.origin), to_jvec3(dir));
		let mask = ray.mask;
		let keep = |bid: BodyId| self.is_solid(bid, mask);
		let mut filter = QueryFilter::new().body_filter(&keep);
		if let Some(ig) = ignore_body
			&& ig.is_valid()
			&& let Some(rec) = self.bodies.get(&ig)
		{
			filter = filter.exclude_body(rec.jolt_id);
		}

		let hit = self.world.cast_ray(&jray, &filter).ok()??;
		let body = *self.jolt_to_body.get(&hit.body)?;
		Some(RaycastHit {
			body,
			collider: self.first_collider_for_body(body),
			point: from_jrvec3(jray.point_at(hit.fraction)),
			normal: from_jvec3(hit.normal),
			distance: hit.distance,
		})
	}

	fn sweep_sphere(&self, origin: MVec3<f32>, radius: f32, direction: MVec3<f32>, max_distance: f32, mask: u32) -> Option<SweepHit> {
		self.sweep_sphere_filtered(origin, radius, direction, max_distance, mask, None)
	}

	fn sweep_sphere_filtered(
		&self,
		origin: MVec3<f32>,
		radius: f32,
		direction: MVec3<f32>,
		max_distance: f32,
		mask: u32,
		ignore_body: Option<BodyHandle>,
	) -> Option<SweepHit> {
		let shape = Shape::new_sphere(radius.max(0.01)).ok()?;
		let dir = direction.normalize() * max_distance.max(0.0);
		let cast = ShapeCast::new(&shape, to_jrvec3(origin), JQuat::IDENTITY, to_jvec3(dir));
		let keep = |bid: BodyId| self.is_solid(bid, mask);
		let mut filter = QueryFilter::new().body_filter(&keep);
		if let Some(ig) = ignore_body
			&& ig.is_valid()
			&& let Some(rec) = self.bodies.get(&ig)
		{
			filter = filter.exclude_body(rec.jolt_id);
		}

		let hit = self.world.cast_shape(&cast, &filter).ok()??;
		let body = *self.jolt_to_body.get(&hit.body)?;
		Some(SweepHit {
			body,
			collider: self.first_collider_for_body(body),
			point: from_jrvec3(hit.point),
			normal: from_jvec3(hit.normal),
			distance: hit.distance,
		})
	}

	fn sweep_capsule(
		&self,
		origin: MVec3<f32>,
		radius: f32,
		height: f32,
		rotation: MQuat<f32>,
		direction: MVec3<f32>,
		max_distance: f32,
		mask: u32,
	) -> Option<SweepHit> {
		self.sweep_capsule_filtered(origin, radius, height, rotation, direction, max_distance, mask, None)
	}

	fn sweep_capsule_filtered(
		&self,
		origin: MVec3<f32>,
		radius: f32,
		height: f32,
		rotation: MQuat<f32>,
		direction: MVec3<f32>,
		max_distance: f32,
		mask: u32,
		ignore_body: Option<BodyHandle>,
	) -> Option<SweepHit> {
		let shape = Shape::new_capsule((height * 0.5).max(0.01), radius.max(0.01)).ok()?;
		let dir = direction.normalize() * max_distance.max(0.0);
		let cast = ShapeCast::new(&shape, to_jrvec3(origin), to_jquat(rotation), to_jvec3(dir));
		let keep = |bid: BodyId| self.is_solid(bid, mask);
		let mut filter = QueryFilter::new().body_filter(&keep);
		if let Some(ig) = ignore_body
			&& ig.is_valid()
			&& let Some(rec) = self.bodies.get(&ig)
		{
			filter = filter.exclude_body(rec.jolt_id);
		}

		let hit = self.world.cast_shape(&cast, &filter).ok()??;
		let body = *self.jolt_to_body.get(&hit.body)?;
		Some(SweepHit {
			body,
			collider: self.first_collider_for_body(body),
			point: from_jrvec3(hit.point),
			normal: from_jvec3(hit.normal),
			distance: hit.distance,
		})
	}

	fn overlap_sphere(&self, center: MVec3<f32>, radius: f32, mask: u32) -> Vec<BodyHandle> {
		let Ok(shape) = Shape::new_sphere(radius.max(0.01)) else {
			return Vec::new();
		};
		let query = CollideShape::new(&shape, to_jrvec3(center), JQuat::IDENTITY);
		let keep = |bid: BodyId| self.body_matches_mask(bid, mask);
		let filter = QueryFilter::new().body_filter(&keep);
		let Ok(hits) = self.world.collide_shape(&query, &filter) else {
			return Vec::new();
		};
		let mut out = Vec::with_capacity(hits.len());
		for h in hits {
			if let Some(&bh) = self.jolt_to_body.get(&h.body)
				&& !out.contains(&bh)
			{
				out.push(bh);
			}
		}
		out
	}

	fn contact_manifolds(&self) -> Vec<ContactManifold> {
		self.manifolds.clone()
	}

	fn contacts_for_body(&self, body: BodyHandle) -> Vec<ContactManifold> {
		self
			.manifolds
			.iter()
			.filter(|m| m.body_a == body || m.body_b == body)
			.cloned()
			.collect()
	}

	fn events(&self) -> Vec<PhysicsEvent> {
		self.events.clone()
	}

	fn clear_contacts(&mut self) {
		self.manifolds.clear();
		self.events.clear();
	}
}


#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn locked_axes_stay_where_they_are() {
		let mut world = JoltWorld::new_with_threads(&PhysicsConfig::default(), Some(1)).unwrap();
		let lock = LockAxis::TranslationZ | LockAxis::RotationX | LockAxis::RotationY;
		let body = world.create_body(&BodyDef::dynamic().with_lock_axes(lock)).unwrap();
		world.add_collider(body, &ColliderDef::new(ColliderShape::box_shape(0.5, 0.5, 0.5))).unwrap();
		world.apply_impulse_at_point(body, MVec3::new(2.0, 0.0, 3.0), MVec3::new(0.0, 0.5, 0.5)).unwrap();
		for _ in 0..60 {
			world.step(1.0 / 60.0);
		}
		let (p, r) = world.body_transform(body).unwrap();
		assert!(p.x > 1.0 && p.y < -4.0 && p.z.abs() < 1e-4, "{p:?}");
		assert!(r.x.abs() < 1e-4 && r.y.abs() < 1e-4 && r.z.abs() > 0.1, "{r:?}");

		let all = LockAxis::TranslationX | LockAxis::TranslationY | LockAxis::TranslationZ;
		assert!(world.create_body(&BodyDef::dynamic().with_lock_axes(all)).is_err());
	}
}
