// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use std::collections::HashMap;
use std::sync::Arc;

use baryon::collision::{CollisionEvent, CompoundChild, NarrowPhase, StaticMeshData};
use baryon::handles::{BodyHandle as BaryonBodyHandle, JointHandle as BaryonJointHandle, PhysicsError};
use baryon::math::{Pose as BaryonPose, Quat as BaryonQuat, Vec3 as BaryonVec3};
use baryon::{
	BodyDesc as BaryonBodyDesc, BodyType as BaryonBodyType, CollisionFilter as BaryonFilter, JointDesc, JointKindDesc,
	LockAxis as BaryonLockAxis, PhysicsWorld as BaryonPhysicsWorld, Shape as BaryonShape,
};
use mochi_math::{Quat, Vec3};
use mochi_phi::{
	BodyDef, BodyHandle, BodyType, ColliderDef, ColliderHandle, ColliderShape, CollisionFilter, ContactManifold, ContactPoint,
	DistanceJointDef, FixedJointDef, JointHandle, LockAxis, PhiBackend, PhiError, PhiResult, PhiWorld, PhysicsConfig, PhysicsEvent, Ray,
	RaycastHit, RevoluteJointDef, SpringJointDef, SweepHit,
};


#[inline]
fn to_baryon_vec3(v: Vec3<f32>) -> BaryonVec3 {
	BaryonVec3::new(v.x, v.y, v.z)
}

#[inline]
fn from_baryon_vec3(v: BaryonVec3) -> Vec3<f32> {
	Vec3::new(v.x, v.y, v.z)
}

#[inline]
fn to_baryon_quat(q: Quat<f32>) -> BaryonQuat {
	BaryonQuat::from_xyzw(q.x, q.y, q.z, q.w).normalize()
}

#[inline]
fn from_baryon_quat(q: BaryonQuat) -> Quat<f32> {
	Quat::new(q.x, q.y, q.z, q.w)
}

#[inline]
fn to_baryon_body_type(bt: BodyType) -> BaryonBodyType {
	match bt {
		BodyType::Static => BaryonBodyType::Static,
		BodyType::Kinematic => BaryonBodyType::Kinematic,
		BodyType::Dynamic => BaryonBodyType::Dynamic,
	}
}

#[inline]
fn to_baryon_lock_axis(axes: LockAxis) -> BaryonLockAxis {
	let mut out = BaryonLockAxis::NONE;
	if axes.contains(LockAxis::TranslationX) {
		out |= BaryonLockAxis::LINEAR_X;
	}
	if axes.contains(LockAxis::TranslationY) {
		out |= BaryonLockAxis::LINEAR_Y;
	}
	if axes.contains(LockAxis::TranslationZ) {
		out |= BaryonLockAxis::LINEAR_Z;
	}
	if axes.contains(LockAxis::RotationX) {
		out |= BaryonLockAxis::ANGULAR_X;
	}
	if axes.contains(LockAxis::RotationY) {
		out |= BaryonLockAxis::ANGULAR_Y;
	}
	if axes.contains(LockAxis::RotationZ) {
		out |= BaryonLockAxis::ANGULAR_Z;
	}
	out
}

#[inline]
fn to_baryon_filter(f: CollisionFilter) -> BaryonFilter {
	BaryonFilter {
		layer: f.layer,
		mask: f.mask,
	}
}

fn map_err(err: PhysicsError) -> PhiError {
	match err {
		PhysicsError::BodyNotFound => PhiError::BodyNotFound(BodyHandle::INVALID),
		PhysicsError::JointNotFound => PhiError::JointNotFound(JointHandle::INVALID),
		PhysicsError::DegenerateGeometry => PhiError::InvalidShape("Degenerate geometry".into()),
		other => PhiError::SimulationError(format!("{other}")),
	}
}

fn to_baryon_shape(shape: &ColliderShape) -> PhiResult<BaryonShape> {
	match shape {
		ColliderShape::Sphere { radius } => Ok(BaryonShape::Sphere { radius: *radius }),
		ColliderShape::Box { half_extents } => Ok(BaryonShape::Box {
			half_extents: to_baryon_vec3(*half_extents),
		}),
		ColliderShape::Capsule { radius, height } => Ok(BaryonShape::Capsule {
			radius: *radius,
			height: *height,
		}),
		ColliderShape::Cylinder { radius, height } => Ok(BaryonShape::Cylinder {
			radius: *radius,
			half_height: (*height) * 0.5,
		}),
		ColliderShape::ConvexHull { vertices } => {
			let verts: Vec<BaryonVec3> = vertices.iter().copied().map(to_baryon_vec3).collect();
			Ok(BaryonShape::convex_hull(verts))
		}
		ColliderShape::TriMesh { vertices, indices } => {
			let verts: Vec<BaryonVec3> = vertices.iter().copied().map(to_baryon_vec3).collect();
			let mesh = StaticMeshData::new(&verts, indices).map_err(map_err)?;
			Ok(BaryonShape::StaticMesh(Arc::new(mesh)))
		}
	}
}

fn is_identity_offset(def: &ColliderDef) -> bool {
	def.offset_position == Vec3::ZERO && def.offset_rotation == Quat::IDENTITY
}


struct BodyEntry {
	def: BodyDef,
	baryon: BaryonBodyHandle,
	colliders: Vec<(ColliderHandle, ColliderDef)>,
}


pub struct BaryonBackend;

impl BaryonBackend {
	pub fn create_world_with_threads(&self, config: &PhysicsConfig, threads: usize) -> PhiResult<Box<dyn PhiWorld>> {
		let mut world = BaryonPhysicsWorld::new();
		world.set_acceleration_field(to_baryon_vec3(config.gravity));

		let mut settings = *world.settings();
		settings.fixed_time_step = config.fixed_timestep;
		settings.max_sub_steps = config.max_substeps as usize;
		settings.velocity_iterations = config.velocity_iterations as usize;
		settings.position_iterations = config.position_iterations as usize;
		settings.thread_count = threads.max(1);
		world.set_settings(settings);

		Ok(Box::new(BaryonWorld {
			world,
			gravity: config.gravity,
			next_body_id: 1,
			next_collider_id: 1,
			next_joint_id: 1,
			bodies: HashMap::new(),
			baryon_to_body: HashMap::new(),
			collider_to_body: HashMap::new(),
			joints: HashMap::new(),
		}))
	}
}

impl PhiBackend for BaryonBackend {
	fn name(&self) -> &'static str {
		"baryon"
	}

	fn create_world(&self, config: &PhysicsConfig) -> PhiResult<Box<dyn PhiWorld>> {
		let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4);
		self.create_world_with_threads(config, threads)
	}
}


struct BaryonWorld {
	world: BaryonPhysicsWorld,
	gravity: Vec3<f32>,
	next_body_id: u32,
	next_collider_id: u32,
	next_joint_id: u32,
	bodies: HashMap<BodyHandle, BodyEntry>,
	baryon_to_body: HashMap<BaryonBodyHandle, BodyHandle>,
	collider_to_body: HashMap<ColliderHandle, BodyHandle>,
	joints: HashMap<JointHandle, BaryonJointHandle>,
}

impl BaryonWorld {
	fn build_body_desc(
		def: &BodyDef,
		pose: BaryonPose,
		lin_vel: BaryonVec3,
		ang_vel: BaryonVec3,
		colliders: &[(ColliderHandle, ColliderDef)],
	) -> PhiResult<BaryonBodyDesc> {
		let (shape, material, is_trigger, filter) = if colliders.is_empty() {
			(
				BaryonShape::Sphere { radius: 0.05 },
				Default::default(),
				true,
				BaryonFilter { layer: 0, mask: 0 },
			)
		} else if colliders.len() == 1 && is_identity_offset(&colliders[0].1) {
			let c = &colliders[0].1;
			(to_baryon_shape(&c.shape)?, c.material, c.is_trigger, to_baryon_filter(c.filter))
		} else {
			let mut children = Vec::with_capacity(colliders.len());
			for (_, c) in colliders {
				let s = to_baryon_shape(&c.shape)?;
				let local_pose = BaryonPose::new(to_baryon_vec3(c.offset_position), to_baryon_quat(c.offset_rotation));
				children.push(CompoundChild::new(s, local_pose));
			}
			let first = &colliders[0].1;
			(
				BaryonShape::compound(children),
				first.material,
				first.is_trigger,
				to_baryon_filter(first.filter),
			)
		};

		Ok(BaryonBodyDesc {
			pose,
			shape,
			body_type: to_baryon_body_type(def.body_type),
			mass: def.mass.max(0.001),
			friction: material.friction,
			restitution: material.restitution,
			linear_damping: def.linear_damping,
			angular_damping: def.angular_damping,
			gravity_scale: def.gravity_scale,
			linear_velocity: lin_vel,
			angular_velocity: ang_vel,
			is_trigger,
			use_ccd: def.use_ccd,
			filter,
			locked_axes: to_baryon_lock_axis(def.lock_axes),
			..Default::default()
		})
	}

	fn rebuild_body(&mut self, handle: BodyHandle) -> PhiResult<()> {
		let entry = self.bodies.get(&handle).ok_or(PhiError::BodyNotFound(handle))?;
		let old_baryon = entry.baryon;
		let (pose, lin_vel, ang_vel) = if let Ok(view) = self.world.body(old_baryon) {
			(*view.pose, view.motion.linear_velocity, view.motion.angular_velocity)
		} else {
			(
				BaryonPose::new(to_baryon_vec3(entry.def.position), to_baryon_quat(entry.def.rotation)),
				to_baryon_vec3(entry.def.linear_velocity),
				to_baryon_vec3(entry.def.angular_velocity),
			)
		};

		let desc = Self::build_body_desc(&entry.def, pose, lin_vel, ang_vel, &entry.colliders)?;
		let new_baryon = self.world.create_body(desc).map_err(map_err)?;

		self.baryon_to_body.remove(&old_baryon);
		let _ = self.world.destroy_body(old_baryon);

		self.baryon_to_body.insert(new_baryon, handle);
		if let Some(entry_mut) = self.bodies.get_mut(&handle) {
			entry_mut.baryon = new_baryon;
		}
		Ok(())
	}

	fn get_baryon_body(&self, handle: BodyHandle) -> PhiResult<BaryonBodyHandle> {
		self.bodies.get(&handle).map(|e| e.baryon).ok_or(PhiError::BodyNotFound(handle))
	}

	fn map_manifold(&self, m: &baryon::collision::ContactManifold) -> Option<ContactManifold> {
		let body_a = *self.baryon_to_body.get(&m.body_a)?;
		let body_b = *self.baryon_to_body.get(&m.body_b)?;
		let normal = from_baryon_vec3(m.normal);
		let points = m.contacts[..m.contact_count]
			.iter()
			.map(|cp| ContactPoint {
				position: from_baryon_vec3(cp.world_position),
				normal,
				penetration_depth: cp.penetration,
				normal_impulse: cp.normal_impulse,
				tangent_impulse: cp.tangent_impulse1,
			})
			.collect();
		Some(ContactManifold { body_a, body_b, points })
	}

	fn first_collider_for_baryon(&self, bh: BaryonBodyHandle) -> (BodyHandle, ColliderHandle) {
		if let Some(&body) = self.baryon_to_body.get(&bh) {
			let collider = self
				.bodies
				.get(&body)
				.and_then(|e| e.colliders.first())
				.map(|(ch, _)| *ch)
				.unwrap_or(ColliderHandle::INVALID);
			(body, collider)
		} else {
			(BodyHandle::INVALID, ColliderHandle::INVALID)
		}
	}
	fn sweep_shape_filtered_internal(
		&self,
		shape: &BaryonShape,
		start_pose: &BaryonPose,
		direction: Vec3<f32>,
		max_distance: f32,
		mask: u32,
		ignore_body: Option<BodyHandle>,
	) -> Option<SweepHit> {
		if !max_distance.is_finite() || max_distance <= 0.0 || mask == 0 {
			return None;
		}
		let dir_len = direction.length();
		if !dir_len.is_finite() || dir_len <= 1e-6 {
			return None;
		}
		let dir = to_baryon_vec3(direction / dir_len);

		let ignored_baryon = ignore_body
			.filter(|b| b.is_valid())
			.and_then(|b| self.bodies.get(&b).map(|e| e.baryon));

		let Some(ignored_bh) = ignored_baryon else {
			let hit = self.world.sweep_shape(shape, start_pose, dir, max_distance, mask)?;
			let (body, collider) = hit
				.body
				.map(|bh| self.first_collider_for_baryon(bh))
				.unwrap_or((BodyHandle::INVALID, ColliderHandle::INVALID));
			return Some(SweepHit {
				body,
				collider,
				point: from_baryon_vec3(hit.point),
				normal: from_baryon_vec3(hit.normal),
				distance: hit.distance,
			});
		};

		// Fast path: try BVH sweep first; if it doesn't hit the ignored body, return immediately.
		{
			let hit = self.world.sweep_shape(shape, start_pose, dir, max_distance, mask)?;
			if hit.body != Some(ignored_bh) {
				let (body, collider) = hit
					.body
					.map(|bh| self.first_collider_for_baryon(bh))
					.unwrap_or((BodyHandle::INVALID, ColliderHandle::INVALID));
				return Some(SweepHit {
					body,
					collider,
					point: from_baryon_vec3(hit.point),
					normal: from_baryon_vec3(hit.normal),
					distance: hit.distance,
				});
			}
		}

		// Fallback when the closest hit was the ignored body: gather BVH candidates via swept AABB overlap_box.
		let local_aabb = shape.compute_local_aabb();
		let start_aabb = local_aabb.transform_by_pose(start_pose);
		let end_pose = BaryonPose::new(start_pose.position + dir * max_distance, start_pose.orientation);
		let end_aabb = local_aabb.transform_by_pose(&end_pose);
		let swept_aabb = start_aabb.merged(&end_aabb).expanded(BaryonVec3::splat(0.05));
		let box_center = (swept_aabb.min + swept_aabb.max) * 0.5;
		let box_half_extents = (swept_aabb.max - swept_aabb.min) * 0.5;

		let candidates = self.world.overlap_box(box_center, box_half_extents, BaryonQuat::IDENTITY, mask);

		let mut closest_dist = max_distance;
		let mut best: Option<(BaryonBodyHandle, baryon::collision::SweepHit)> = None;

		for bh in candidates {
			if bh == ignored_bh {
				continue;
			}
			let Ok(view) = self.world.body(bh) else {
				continue;
			};
			if let Some(hit) = NarrowPhase::sweep_shape(shape, start_pose, dir, closest_dist, &view.collider.shape, view.pose)
				&& hit.distance < closest_dist
			{
				closest_dist = hit.distance;
				best = Some((bh, hit));
			}
		}

		let (bh, hit) = best?;
		let (body, collider) = self.first_collider_for_baryon(bh);
		Some(SweepHit {
			body,
			collider,
			point: from_baryon_vec3(hit.point),
			normal: from_baryon_vec3(hit.normal),
			distance: hit.distance,
		})
	}
}

impl PhiWorld for BaryonWorld {
	fn step(&mut self, dt: f32) {
		self.world.step(dt);
	}

	fn gravity(&self) -> Vec3<f32> {
		self.gravity
	}

	fn set_gravity(&mut self, gravity: Vec3<f32>) {
		self.gravity = gravity;
		self.world.set_acceleration_field(to_baryon_vec3(gravity));
	}

	fn create_body(&mut self, def: &BodyDef) -> PhiResult<BodyHandle> {
		let handle = BodyHandle(self.next_body_id);
		self.next_body_id += 1;

		let pose = BaryonPose::new(to_baryon_vec3(def.position), to_baryon_quat(def.rotation));
		let desc = Self::build_body_desc(
			def,
			pose,
			to_baryon_vec3(def.linear_velocity),
			to_baryon_vec3(def.angular_velocity),
			&[],
		)?;
		let baryon_handle = self.world.create_body(desc).map_err(map_err)?;

		self.baryon_to_body.insert(baryon_handle, handle);
		self.bodies.insert(
			handle,
			BodyEntry {
				def: def.clone(),
				baryon: baryon_handle,
				colliders: Vec::new(),
			},
		);

		Ok(handle)
	}

	fn destroy_body(&mut self, handle: BodyHandle) -> PhiResult<()> {
		let entry = self.bodies.remove(&handle).ok_or(PhiError::BodyNotFound(handle))?;
		self.baryon_to_body.remove(&entry.baryon);
		for (ch, _) in entry.colliders {
			self.collider_to_body.remove(&ch);
		}
		let _ = self.world.destroy_body(entry.baryon);
		Ok(())
	}

	fn is_body_valid(&self, handle: BodyHandle) -> bool {
		self.bodies.get(&handle).is_some_and(|e| self.world.is_body_alive(e.baryon))
	}

	fn wake_body(&mut self, handle: BodyHandle) -> PhiResult<()> {
		let bh = self.get_baryon_body(handle)?;
		let mut bm = self.world.body_mut(bh).map_err(|_| PhiError::BodyNotFound(handle))?;
		bm.wake();
		Ok(())
	}

	fn is_body_sleeping(&self, handle: BodyHandle) -> PhiResult<bool> {
		let bh = self.get_baryon_body(handle)?;
		let bv = self.world.body(bh).map_err(|_| PhiError::BodyNotFound(handle))?;
		Ok(bv.state.is_sleeping())
	}

	fn body_transform(&self, handle: BodyHandle) -> PhiResult<(Vec3<f32>, Quat<f32>)> {
		let bh = self.get_baryon_body(handle)?;
		let bv = self.world.body(bh).map_err(|_| PhiError::BodyNotFound(handle))?;
		let pose = bv.pose;
		Ok((from_baryon_vec3(pose.position), from_baryon_quat(pose.orientation)))
	}

	fn set_body_transform(&mut self, handle: BodyHandle, pos: Vec3<f32>, rot: Quat<f32>) -> PhiResult<()> {
		let bh = self.get_baryon_body(handle)?;
		let mut bm = self.world.body_mut(bh).map_err(|_| PhiError::BodyNotFound(handle))?;
		bm.set_pose(BaryonPose::new(to_baryon_vec3(pos), to_baryon_quat(rot)))
			.map_err(map_err)
	}

	fn body_velocity(&self, handle: BodyHandle) -> PhiResult<(Vec3<f32>, Vec3<f32>)> {
		let bh = self.get_baryon_body(handle)?;
		let bv = self.world.body(bh).map_err(|_| PhiError::BodyNotFound(handle))?;
		Ok((
			from_baryon_vec3(bv.motion.linear_velocity),
			from_baryon_vec3(bv.motion.angular_velocity),
		))
	}

	fn set_body_velocity(&mut self, handle: BodyHandle, linear: Vec3<f32>, angular: Vec3<f32>) -> PhiResult<()> {
		let bh = self.get_baryon_body(handle)?;
		let mut bm = self.world.body_mut(bh).map_err(|_| PhiError::BodyNotFound(handle))?;
		bm.set_linear_velocity(to_baryon_vec3(linear)).map_err(map_err)?;
		bm.set_angular_velocity(to_baryon_vec3(angular)).map_err(map_err)
	}

	fn apply_force(&mut self, handle: BodyHandle, force: Vec3<f32>) -> PhiResult<()> {
		let bh = self.get_baryon_body(handle)?;
		let mut bm = self.world.body_mut(bh).map_err(|_| PhiError::BodyNotFound(handle))?;
		bm.apply_force(to_baryon_vec3(force)).map_err(map_err)
	}

	fn apply_impulse(&mut self, handle: BodyHandle, impulse: Vec3<f32>) -> PhiResult<()> {
		let bh = self.get_baryon_body(handle)?;
		let mut bm = self.world.body_mut(bh).map_err(|_| PhiError::BodyNotFound(handle))?;
		bm.apply_linear_impulse(to_baryon_vec3(impulse)).map_err(map_err)
	}

	fn apply_torque(&mut self, handle: BodyHandle, torque: Vec3<f32>) -> PhiResult<()> {
		let bh = self.get_baryon_body(handle)?;
		let mut bm = self.world.body_mut(bh).map_err(|_| PhiError::BodyNotFound(handle))?;
		bm.apply_torque(to_baryon_vec3(torque)).map_err(map_err)
	}

	fn apply_force_at_point(&mut self, handle: BodyHandle, force: Vec3<f32>, point: Vec3<f32>) -> PhiResult<()> {
		let bh = self.get_baryon_body(handle)?;
		let mut bm = self.world.body_mut(bh).map_err(|_| PhiError::BodyNotFound(handle))?;
		bm.apply_force_at_point(to_baryon_vec3(force), to_baryon_vec3(point))
			.map_err(map_err)
	}

	fn apply_impulse_at_point(&mut self, handle: BodyHandle, impulse: Vec3<f32>, point: Vec3<f32>) -> PhiResult<()> {
		let bh = self.get_baryon_body(handle)?;
		let mut bm = self.world.body_mut(bh).map_err(|_| PhiError::BodyNotFound(handle))?;
		bm.apply_impulse_at_point(to_baryon_vec3(impulse), to_baryon_vec3(point))
			.map_err(map_err)
	}

	fn add_collider(&mut self, body: BodyHandle, def: &ColliderDef) -> PhiResult<ColliderHandle> {
		let ch = ColliderHandle(self.next_collider_id);
		self.next_collider_id += 1;

		let entry = self.bodies.get_mut(&body).ok_or(PhiError::BodyNotFound(body))?;
		entry.colliders.push((ch, def.clone()));
		self.collider_to_body.insert(ch, body);

		self.rebuild_body(body)?;
		Ok(ch)
	}

	fn remove_collider(&mut self, collider: ColliderHandle) -> PhiResult<()> {
		let body = self
			.collider_to_body
			.remove(&collider)
			.ok_or(PhiError::ColliderNotFound(collider))?;
		if let Some(entry) = self.bodies.get_mut(&body) {
			entry.colliders.retain(|(ch, _)| *ch != collider);
			self.rebuild_body(body)?;
		}
		Ok(())
	}

	fn add_distance_joint(&mut self, def: &DistanceJointDef) -> PhiResult<JointHandle> {
		let ba = self.get_baryon_body(def.body_a)?;
		let bb = self.get_baryon_body(def.body_b)?;
		let mut jdesc = JointDesc::distance(ba, bb, def.target_distance);
		jdesc.local_anchor_a = to_baryon_vec3(def.local_anchor_a);
		jdesc.local_anchor_b = to_baryon_vec3(def.local_anchor_b);
		jdesc.kind = JointKindDesc::Distance {
			target_distance: def.target_distance,
			stiffness: def.stiffness,
			damping: def.damping,
		};
		let b_joint = self.world.create_joint(jdesc).map_err(map_err)?;
		let jh = JointHandle(self.next_joint_id);
		self.next_joint_id += 1;
		self.joints.insert(jh, b_joint);
		Ok(jh)
	}

	fn add_revolute_joint(&mut self, def: &RevoluteJointDef) -> PhiResult<JointHandle> {
		let ba = self.get_baryon_body(def.body_a)?;
		let bb = self.get_baryon_body(def.body_b)?;
		let limits = if def.enable_limits {
			Some((def.lower_angle_rad, def.upper_angle_rad))
		} else {
			None
		};
		let mut jdesc = JointDesc::revolute(ba, bb, to_baryon_vec3(def.local_axis_a), to_baryon_vec3(def.local_axis_b));
		jdesc.local_anchor_a = to_baryon_vec3(def.local_anchor_a);
		jdesc.local_anchor_b = to_baryon_vec3(def.local_anchor_b);
		jdesc.kind = JointKindDesc::Revolute {
			axis_a: to_baryon_vec3(def.local_axis_a),
			axis_b: to_baryon_vec3(def.local_axis_b),
			initial_rel_orientation: None,
			limits,
			motor: None,
		};
		let b_joint = self.world.create_joint(jdesc).map_err(map_err)?;
		let jh = JointHandle(self.next_joint_id);
		self.next_joint_id += 1;
		self.joints.insert(jh, b_joint);
		Ok(jh)
	}

	fn add_fixed_joint(&mut self, def: &FixedJointDef) -> PhiResult<JointHandle> {
		let ba = self.get_baryon_body(def.body_a)?;
		let bb = self.get_baryon_body(def.body_b)?;
		let mut jdesc = JointDesc::fixed(ba, bb);
		jdesc.local_anchor_a = to_baryon_vec3(def.local_anchor_a);
		jdesc.local_anchor_b = to_baryon_vec3(def.local_anchor_b);
		let b_joint = self.world.create_joint(jdesc).map_err(map_err)?;
		let jh = JointHandle(self.next_joint_id);
		self.next_joint_id += 1;
		self.joints.insert(jh, b_joint);
		Ok(jh)
	}

	fn add_spring_joint(&mut self, def: &SpringJointDef) -> PhiResult<JointHandle> {
		let ba = self.get_baryon_body(def.body_a)?;
		let bb = self.get_baryon_body(def.body_b)?;
		let mut jdesc = JointDesc::spring(ba, bb, def.rest_length, def.stiffness, def.damping);
		jdesc.local_anchor_a = to_baryon_vec3(def.local_anchor_a);
		jdesc.local_anchor_b = to_baryon_vec3(def.local_anchor_b);
		let b_joint = self.world.create_joint(jdesc).map_err(map_err)?;
		let jh = JointHandle(self.next_joint_id);
		self.next_joint_id += 1;
		self.joints.insert(jh, b_joint);
		Ok(jh)
	}

	fn remove_joint(&mut self, joint: JointHandle) -> PhiResult<()> {
		let b_joint = self.joints.remove(&joint).ok_or(PhiError::JointNotFound(joint))?;
		self.world.destroy_joint(b_joint).map_err(map_err)
	}

	fn raycast(&self, ray: &Ray) -> Option<RaycastHit> {
		let hit = self.world.raycast(
			to_baryon_vec3(ray.origin),
			to_baryon_vec3(ray.direction),
			ray.max_distance,
			ray.mask,
		)?;
		let (body, collider) = hit
			.body
			.map(|bh| self.first_collider_for_baryon(bh))
			.unwrap_or((BodyHandle::INVALID, ColliderHandle::INVALID));
		Some(RaycastHit {
			body,
			collider,
			point: from_baryon_vec3(hit.position),
			normal: from_baryon_vec3(hit.normal),
			distance: hit.distance,
		})
	}

	fn raycast_all(&self, ray: &Ray) -> Vec<RaycastHit> {
		self
			.world
			.raycast_all(
				to_baryon_vec3(ray.origin),
				to_baryon_vec3(ray.direction),
				ray.max_distance,
				ray.mask,
			)
			.into_iter()
			.map(|hit| {
				let (body, collider) = hit
					.body
					.map(|bh| self.first_collider_for_baryon(bh))
					.unwrap_or((BodyHandle::INVALID, ColliderHandle::INVALID));
				RaycastHit {
					body,
					collider,
					point: from_baryon_vec3(hit.position),
					normal: from_baryon_vec3(hit.normal),
					distance: hit.distance,
				}
			})
			.collect()
	}

	fn sweep_sphere(&self, origin: Vec3<f32>, radius: f32, direction: Vec3<f32>, max_distance: f32, mask: u32) -> Option<SweepHit> {
		let hit = self
			.world
			.sweep_sphere(to_baryon_vec3(origin), radius, to_baryon_vec3(direction), max_distance, mask)?;
		let (body, collider) = hit
			.body
			.map(|bh| self.first_collider_for_baryon(bh))
			.unwrap_or((BodyHandle::INVALID, ColliderHandle::INVALID));
		Some(SweepHit {
			body,
			collider,
			point: from_baryon_vec3(hit.point),
			normal: from_baryon_vec3(hit.normal),
			distance: hit.distance,
		})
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
		if !radius.is_finite() || radius <= 0.0 {
			return None;
		}
		self.sweep_shape_filtered_internal(
			&BaryonShape::Sphere { radius },
			&BaryonPose::from_position(to_baryon_vec3(origin)),
			direction,
			max_distance,
			mask,
			ignore_body,
		)
	}

	fn sweep_capsule(
		&self,
		origin: Vec3<f32>,
		radius: f32,
		height: f32,
		rotation: Quat<f32>,
		direction: Vec3<f32>,
		max_distance: f32,
		mask: u32,
	) -> Option<SweepHit> {
		let hit = self.world.sweep_capsule(
			to_baryon_vec3(origin),
			radius,
			height,
			to_baryon_quat(rotation),
			to_baryon_vec3(direction),
			max_distance,
			mask,
		)?;
		let (body, collider) = hit
			.body
			.map(|bh| self.first_collider_for_baryon(bh))
			.unwrap_or((BodyHandle::INVALID, ColliderHandle::INVALID));
		Some(SweepHit {
			body,
			collider,
			point: from_baryon_vec3(hit.point),
			normal: from_baryon_vec3(hit.normal),
			distance: hit.distance,
		})
	}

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
		if !radius.is_finite() || !height.is_finite() || radius <= 0.0 || height < 0.0 {
			return None;
		}
		self.sweep_shape_filtered_internal(
			&BaryonShape::Capsule { radius, height },
			&BaryonPose::new(to_baryon_vec3(origin), to_baryon_quat(rotation)),
			direction,
			max_distance,
			mask,
			ignore_body,
		)
	}

	fn overlap_sphere(&self, center: Vec3<f32>, radius: f32, mask: u32) -> Vec<BodyHandle> {
		self
			.world
			.overlap_sphere(to_baryon_vec3(center), radius, mask)
			.into_iter()
			.filter_map(|bh| self.baryon_to_body.get(&bh).copied())
			.collect()
	}

	fn contact_manifolds(&self) -> Vec<ContactManifold> {
		self.world.manifolds().iter().filter_map(|m| self.map_manifold(m)).collect()
	}

	fn contacts_for_body(&self, body: BodyHandle) -> Vec<ContactManifold> {
		let Ok(bh) = self.get_baryon_body(body) else {
			return Vec::new();
		};
		self
			.world
			.contacts_for_body(bh)
			.into_iter()
			.filter_map(|m| self.map_manifold(m))
			.collect()
	}

	fn events(&self) -> Vec<PhysicsEvent> {
		self
			.world
			.last_collision_events()
			.iter()
			.filter_map(|ev| match ev {
				CollisionEvent::CollisionEnter { body_a, body_b, .. } => Some(PhysicsEvent::CollisionEnter {
					body_a: *self.baryon_to_body.get(body_a)?,
					body_b: *self.baryon_to_body.get(body_b)?,
				}),
				CollisionEvent::CollisionExit { body_a, body_b } => Some(PhysicsEvent::CollisionExit {
					body_a: *self.baryon_to_body.get(body_a)?,
					body_b: *self.baryon_to_body.get(body_b)?,
				}),
				CollisionEvent::TriggerEnter { body_a, body_b } => Some(PhysicsEvent::TriggerEnter {
					body_a: *self.baryon_to_body.get(body_a)?,
					body_b: *self.baryon_to_body.get(body_b)?,
				}),
				CollisionEvent::TriggerExit { body_a, body_b } => Some(PhysicsEvent::TriggerExit {
					body_a: *self.baryon_to_body.get(body_a)?,
					body_b: *self.baryon_to_body.get(body_b)?,
				}),
			})
			.collect()
	}
}


#[cfg(test)]
mod tests {
	use super::*;
	use mochi_phi::PhysicsWorld;

	#[test]
	fn test_baryon_falling_box_hits_floor() {
		let mut world = PhysicsWorld::new(&BaryonBackend, PhysicsConfig::default()).expect("failed to init Baryon");

		let floor = world
			.create_body(&BodyDef::static_body().with_position(Vec3::new(0.0, -0.5, 0.0)))
			.unwrap();
		world
			.add_collider(floor, &ColliderDef::new(ColliderShape::box_shape(10.0, 0.5, 10.0)))
			.unwrap();

		let box_body = world
			.create_body(&BodyDef::dynamic().with_position(Vec3::new(0.0, 3.0, 0.0)))
			.unwrap();
		world
			.add_collider(box_body, &ColliderDef::new(ColliderShape::box_shape(0.5, 0.5, 0.5)))
			.unwrap();

		for _ in 0..120 {
			world.step(1.0 / 60.0);
		}

		let (pos, _) = world.body_transform(box_body).unwrap();
		assert!(
			pos.y > 0.35 && pos.y < 0.75,
			"expected box resting on floor (~0.5), got y={}",
			pos.y
		);
	}

	#[test]
	fn test_baryon_trigger_event() {
		let mut world = PhysicsWorld::new(&BaryonBackend, PhysicsConfig::default()).unwrap();

		let sensor = world
			.create_body(&BodyDef::static_body().with_position(Vec3::new(0.0, 0.5, 0.0)))
			.unwrap();
		world
			.add_collider(sensor, &ColliderDef::new(ColliderShape::box_shape(1.0, 0.5, 1.0)).as_trigger(true))
			.unwrap();

		let ball = world
			.create_body(&BodyDef::dynamic().with_position(Vec3::new(0.0, 2.0, 0.0)))
			.unwrap();
		world.add_collider(ball, &ColliderDef::new(ColliderShape::sphere(0.3))).unwrap();

		let mut entered = false;
		for _ in 0..90 {
			world.step(1.0 / 60.0);
			for ev in world.events() {
				if let PhysicsEvent::TriggerEnter { body_a, body_b } = ev
					&& ((body_a == ball && body_b == sensor) || (body_a == sensor && body_b == ball))
				{
					entered = true;
				}
			}
		}
		assert!(entered, "expected TriggerEnter event");
	}

	#[test]
	fn test_baryon_queries_and_lock_axis() {
		let mut world = PhysicsWorld::new(&BaryonBackend, PhysicsConfig::default()).unwrap();

		let target = world
			.create_body(&BodyDef::static_body().with_position(Vec3::new(0.0, 1.0, 5.0)))
			.unwrap();
		let col = world.add_collider(target, &ColliderDef::new(ColliderShape::sphere(1.0))).unwrap();

		let ray = Ray::new(Vec3::new(0.0, 1.0, 0.0), Vec3::new(0.0, 0.0, 1.0), 10.0);
		let hit = world.raycast(&ray).expect("raycast should hit");
		assert_eq!(hit.body, target);
		assert_eq!(hit.collider, col);
		assert!((hit.distance - 4.0).abs() < 1e-2);

		let sweep = world
			.sweep_sphere(Vec3::new(0.0, 1.0, 0.0), 0.25, Vec3::new(0.0, 0.0, 1.0), 10.0, u32::MAX)
			.expect("sweep should hit");
		assert_eq!(sweep.body, target);

		let overlap = world.overlap_sphere(Vec3::new(0.0, 1.0, 4.5), 1.0, u32::MAX);
		assert!(overlap.contains(&target));

		let locked = world
			.create_body(
				&BodyDef::dynamic()
					.with_position(Vec3::new(5.0, 2.0, 0.0))
					.with_lock_axes(LockAxis::ALL_ROTATION),
			)
			.unwrap();
		world
			.add_collider(locked, &ColliderDef::new(ColliderShape::box_shape(0.5, 0.5, 0.5)))
			.unwrap();
		world.apply_torque(locked, Vec3::new(0.0, 50.0, 0.0)).unwrap();
		world.step(1.0 / 60.0);
		let (_, rot) = world.body_transform(locked).unwrap();
		assert!((rot.w - 1.0).abs() < 1e-4, "rotation should remain locked");
	}

	#[test]
	fn test_baryon_joints() {
		let mut world = PhysicsWorld::new(&BaryonBackend, PhysicsConfig::default()).unwrap();

		let a = world
			.create_body(&BodyDef::static_body().with_position(Vec3::new(0.0, 5.0, 0.0)))
			.unwrap();
		world.add_collider(a, &ColliderDef::new(ColliderShape::sphere(0.2))).unwrap();

		let b = world
			.create_body(&BodyDef::dynamic().with_position(Vec3::new(2.0, 5.0, 0.0)))
			.unwrap();
		world.add_collider(b, &ColliderDef::new(ColliderShape::sphere(0.2))).unwrap();

		let j = world
			.add_distance_joint(&DistanceJointDef {
				body_a: a,
				body_b: b,
				target_distance: 2.0,
				..Default::default()
			})
			.unwrap();
		assert!(j.is_valid());

		for _ in 0..60 {
			world.step(1.0 / 60.0);
		}
		let (pos_a, _) = world.body_transform(a).unwrap();
		let (pos_b, _) = world.body_transform(b).unwrap();
		let dist = (pos_b - pos_a).length();
		assert!((dist - 2.0).abs() < 0.25, "expected distance ~2.0, got {dist}");
	}

	#[test]
	fn test_baryon_filtered_queries_and_sweep_capsule() {
		let mut world = PhysicsWorld::new(&BaryonBackend, PhysicsConfig::default()).unwrap();

		let self_body = world
			.create_body(&BodyDef::kinematic().with_position(Vec3::new(0.0, 1.0, 0.0)))
			.unwrap();
		world
			.add_collider(self_body, &ColliderDef::new(ColliderShape::capsule(0.4, 1.0)))
			.unwrap();

		let wall = world
			.create_body(&BodyDef::static_body().with_position(Vec3::new(0.0, 1.0, 5.0)))
			.unwrap();
		world
			.add_collider(wall, &ColliderDef::new(ColliderShape::box_shape(2.0, 2.0, 0.5)))
			.unwrap();

		// Raycast ignoring self_body should hit wall behind it
		let ray = Ray::new(Vec3::new(0.0, 1.0, 0.0), Vec3::new(0.0, 0.0, 1.0), 10.0);
		let hit = world
			.raycast_filtered(&ray, Some(self_body))
			.expect("filtered raycast should hit wall");
		assert_eq!(hit.body, wall);

		// Sweep sphere from inside self_body ignoring self_body should hit wall
		let sh = world
			.sweep_sphere_filtered(
				Vec3::new(0.0, 1.0, 0.0),
				0.3,
				Vec3::new(0.0, 0.0, 1.0),
				10.0,
				u32::MAX,
				Some(self_body),
			)
			.expect("filtered sphere sweep should hit wall");
		assert_eq!(sh.body, wall);

		// Sweep capsule from inside self_body ignoring self_body should hit wall
		let ch = world
			.sweep_capsule_filtered(
				Vec3::new(0.0, 1.0, 0.0),
				0.4,
				1.0,
				Quat::IDENTITY,
				Vec3::new(0.0, 0.0, 1.0),
				10.0,
				u32::MAX,
				Some(self_body),
			)
			.expect("filtered capsule sweep should hit wall");
		assert_eq!(ch.body, wall);
	}
}
