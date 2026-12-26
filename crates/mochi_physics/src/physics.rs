// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::collections::{HashMap, HashSet};
use std::ops::{Deref, DerefMut};

use mochi_ecs::{InactiveInHierarchy, Entity, LocalTransform, Parent, World, world_pose};
use mochi_except::{mochi_verb, mochi_warn};
use mochi_math::{Quat, Transform, Vec3};
use mochi_phi::{
	BodyHandle, ColliderDef, ColliderHandle, DistanceJointDef, FixedJointDef, JointHandle, PhysicsWorld,
	RevoluteJointDef, SpringJointDef,
};

use crate::collider::Collider;
use crate::{
	BodyKind, BoxCollider, CapsuleCollider, CylinderCollider, DistanceJoint, FixedJoint, HingeJoint, RigidBody, SphereCollider, SpringJoint,
	TilemapCollider, TilemapColliderShapes,
};


/// Poses closer than this are treated as unchanged, so float noise from local/world conversions never re-creates
/// colliders or teleports bodies.
const POSE_EPSILON: f32 = 1e-4;

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
enum ShapeSlot {
	Box,
	Sphere,
	Capsule,
	Cylinder,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
enum JointSlot {
	Fixed,
	Hinge,
	Distance,
	Spring,
}

#[derive(Clone, Debug, PartialEq)]
enum JointDef {
	Fixed(FixedJointDef),
	Hinge(RevoluteJointDef),
	Distance(DistanceJointDef),
	Spring(SpringJointDef),
}

struct BodyBinding {
	handle: BodyHandle,
	settings: RigidBody,
	/// Created for colliders that have no body on themselves or an ancestor.
	implicit: bool,
	/// Last pose written to or read from the backend.
	pose: (Vec3<f32>, Quat<f32>),
}

struct ColliderBinding {
	handle: ColliderHandle,
	owner: Entity,
	def: ColliderDef,
}

struct TilemapBinding {
	handles: Vec<ColliderHandle>,
	/// One-way tiles have a body of their own: some backends have the layers of a body, not of each collider.
	one_way: Option<BodyHandle>,
	/// Of `one_way`.
	one_way_pose: (Vec3<f32>, Quat<f32>),
	owner: Entity,
	collider: TilemapCollider,
	version: u64,
	/// Relative to the owner.
	pose: (Vec3<f32>, Quat<f32>),
}

struct JointBinding {
	handle: JointHandle,
	bodies: (BodyHandle, BodyHandle),
	def: JointDef,
}


/// The physics world of a scene and the link between its bodies, colliders and joints and the entities that describe
/// them.
///
/// Each frame, [`Physics::sync`] makes the backend match the components: it creates what is new, rebuilds what
/// changed, removes what is gone, and moves bodies whose entity was moved. After stepping, [`Physics::write_back`]
/// copies dynamic bodies back into their [`LocalTransform`]. Backend queries go through `Deref` to [`PhysicsWorld`].
pub struct Physics {
	world: PhysicsWorld,
	bodies: HashMap<Entity, BodyBinding>,
	body_entities: HashMap<BodyHandle, Entity>,
	colliders: HashMap<(Entity, ShapeSlot), ColliderBinding>,
	tilemaps: HashMap<Entity, TilemapBinding>,
	collider_entities: HashMap<ColliderHandle, Entity>,
	joints: HashMap<(Entity, JointSlot), JointBinding>,
	missing_targets: HashSet<(Entity, JointSlot)>,
}

impl Deref for Physics {
	type Target = PhysicsWorld;

	fn deref(&self) -> &PhysicsWorld {
		&self.world
	}
}

impl DerefMut for Physics {
	fn deref_mut(&mut self) -> &mut PhysicsWorld {
		&mut self.world
	}
}

impl Physics {
	pub fn new(world: PhysicsWorld) -> Self {
		Self {
			world,
			bodies: HashMap::new(),
			body_entities: HashMap::new(),
			colliders: HashMap::new(),
			tilemaps: HashMap::new(),
			collider_entities: HashMap::new(),
			joints: HashMap::new(),
			missing_targets: HashSet::new(),
		}
	}

	pub fn body_of(&self, entity: Entity) -> Option<BodyHandle> {
		self.bodies.get(&entity).map(|b| b.handle)
	}

	pub fn body_kind(&self, entity: Entity) -> Option<BodyKind> {
		self.bodies.get(&entity).map(|b| b.settings.kind)
	}

	pub fn entity_of_body(&self, body: BodyHandle) -> Option<Entity> {
		self.body_entities.get(&body).copied()
	}

	pub fn entity_of_collider(&self, collider: ColliderHandle) -> Option<Entity> {
		self.collider_entities.get(&collider).copied()
	}

	pub fn body_count(&self) -> usize {
		self.bodies.len()
	}

	pub fn collider_count(&self) -> usize {
		self.colliders.len() + self.tilemaps.values().map(|t| t.handles.len()).sum::<usize>()
	}

	pub fn joint_count(&self) -> usize {
		self.joints.len()
	}

	/// Moves the entity's body right away (normally [`Physics::sync`] does it before the next step).
	pub fn teleport(&mut self, entity: Entity, position: Vec3<f32>, rotation: Quat<f32>) {
		if let Some(body) = self.bodies.get_mut(&entity) {
			let _ = self.world.set_body_transform(body.handle, position, rotation);
			body.pose = (position, rotation);
		}
	}

	/// Removes everything the entity owns from the backend right away.
	pub fn remove_entity(&mut self, entity: Entity) {
		self.destroy_body(entity);
		let colliders: Vec<_> = self.colliders.keys().filter(|(e, _)| *e == entity).copied().collect();
		for key in colliders {
			self.remove_collider(key);
		}
		self.remove_tilemap(entity);
		let joints: Vec<_> = self.joints.keys().filter(|(e, _)| *e == entity).copied().collect();
		for key in joints {
			self.remove_joint(key);
		}
	}

	/// Removes every body, collider and joint, e.g. before loading another scene.
	pub fn clear(&mut self) {
		let entities: Vec<_> = self.bodies.keys().copied().collect();
		for entity in entities {
			self.destroy_body(entity);
		}
		let colliders: Vec<_> = self.colliders.keys().copied().collect();
		for key in colliders {
			self.remove_collider(key);
		}
		let tilemaps: Vec<_> = self.tilemaps.keys().copied().collect();
		for entity in tilemaps {
			self.remove_tilemap(entity);
		}
		let joints: Vec<_> = self.joints.keys().copied().collect();
		for key in joints {
			self.remove_joint(key);
		}
		self.missing_targets.clear();
	}

	/// Makes the backend match the physics components of `world`.
	pub fn sync(&mut self, world: &World) {
		let mut created = [0usize; 3];

		let colliders = collect_colliders(world);
		let mut wanted: HashMap<Entity, (RigidBody, bool)> = world
			.query::<&RigidBody>()
			.without::<&InactiveInHierarchy>()
			.iter()
			.map(|(e, rb)| (e, (*rb, false)))
			.collect();
		let tilemaps: Vec<Entity> = world
			.query::<(&TilemapCollider, &TilemapColliderShapes)>()
			.without::<&InactiveInHierarchy>()
			.iter()
			.map(|(e, _)| e)
			.collect();
		for entity in colliders.iter().map(|(e, ..)| e).chain(&tilemaps) {
			if owner_of(world, *entity).is_none() {
				wanted.entry(*entity).or_insert((RigidBody::new(BodyKind::Static), true));
			}
		}

		let stale: Vec<Entity> = self
			.bodies
			.iter()
			.filter(|(e, b)| {
				wanted
					.get(e)
					.is_none_or(|(rb, implicit)| *rb != b.settings || *implicit != b.implicit)
			})
			.map(|(e, _)| *e)
			.collect();
		for entity in stale {
			self.destroy_body(entity);
		}

		for (entity, (settings, implicit)) in wanted {
			let pose = world_pose(world, entity);
			let pose = (pose.translation, pose.rotation);
			if let Some(body) = self.bodies.get_mut(&entity) {
				if !same_pose(body.pose, pose) {
					let _ = self.world.set_body_transform(body.handle, pose.0, pose.1);
					body.pose = pose;
				}
				continue;
			}
			match self.world.create_body(&settings.to_def(pose.0, pose.1, entity.to_bits().get())) {
				Ok(handle) => {
					self.bodies.insert(
						entity,
						BodyBinding {
							handle,
							settings,
							implicit,
							pose,
						},
					);
					self.body_entities.insert(handle, entity);
					created[0] += 1;
				}
				Err(e) => mochi_warn!("Failed to create a physics body: {e:?}"),
			}
		}

		let mut seen = HashSet::new();
		for (entity, slot, def) in colliders {
			let owner = owner_of(world, entity).unwrap_or(entity);
			let Some(body) = self.bodies.get(&owner).map(|b| b.handle) else {
				continue;
			};
			let def = if owner == entity {
				def.on_owner()
			} else {
				def.relative_to(&world_pose(world, owner), &world_pose(world, entity))
			};
			let key = (entity, slot);
			seen.insert(key);
			if self
				.colliders
				.get(&key)
				.is_some_and(|b| b.owner == owner && same_collider(&b.def, &def))
			{
				continue;
			}
			self.remove_collider(key);
			match self.world.add_collider(body, &def) {
				Ok(handle) => {
					self.colliders.insert(key, ColliderBinding { handle, owner, def });
					self.collider_entities.insert(handle, entity);
					created[1] += 1;
				}
				Err(e) => mochi_warn!("Failed to add a collider: {e:?}"),
			}
		}
		let stale: Vec<_> = self.colliders.keys().filter(|k| !seen.contains(k)).copied().collect();
		for key in stale {
			self.remove_collider(key);
		}

		for &entity in &tilemaps {
			created[1] += self.sync_tilemap(world, entity);
		}
		let stale: Vec<_> = self.tilemaps.keys().filter(|e| !tilemaps.contains(e)).copied().collect();
		for entity in stale {
			self.remove_tilemap(entity);
		}

		let mut seen = HashSet::new();
		for (entity, slot, request) in collect_joints(world) {
			let key = (entity, slot);
			seen.insert(key);
			let Some((bodies, def)) = self.resolve_joint(world, entity, &request) else {
				if self.missing_targets.insert(key) {
					mochi_warn!("{slot:?} joint on {entity:?}: its target is missing or has no rigid body");
				}
				self.remove_joint(key);
				continue;
			};
			self.missing_targets.remove(&key);
			if self.joints.get(&key).is_some_and(|j| j.bodies == bodies && same_joint(&j.def, &def)) {
				continue;
			}
			self.remove_joint(key);
			let result = match &def {
				JointDef::Fixed(d) => self.world.add_fixed_joint(d),
				JointDef::Hinge(d) => self.world.add_revolute_joint(d),
				JointDef::Distance(d) => self.world.add_distance_joint(d),
				JointDef::Spring(d) => self.world.add_spring_joint(d),
			};
			match result {
				Ok(handle) => {
					self.joints.insert(key, JointBinding { handle, bodies, def });
					created[2] += 1;
				}
				Err(e) => mochi_warn!("Failed to add a {slot:?} joint: {e:?}"),
			}
		}
		let stale: Vec<_> = self.joints.keys().filter(|k| !seen.contains(k)).copied().collect();
		for key in stale {
			self.remove_joint(key);
		}
		self.missing_targets.retain(|k| seen.contains(k));

		if created.iter().any(|&n| n > 0) {
			let [bodies, colliders, joints] = created;
			mochi_verb!("Created {bodies} bodies, {colliders} colliders, {joints} joints");
		}
	}

	/// Copies the pose of every dynamic body into its entity's [`LocalTransform`], relative to the entity's parent.
	/// Returns how many bodies were written.
	pub fn write_back(&mut self, world: &mut World) -> usize {
		let mut dynamic: Vec<(usize, Entity, BodyHandle)> = self
			.bodies
			.iter()
			.filter(|(_, b)| b.settings.kind == BodyKind::Dynamic)
			.map(|(e, b)| (depth(world, *e), *e, b.handle))
			.collect();
		// Parents first, so a child is placed relative to its parent's new pose.
		dynamic.sort_unstable_by_key(|d| d.0);

		let mut written = 0;
		for (_, entity, handle) in dynamic {
			let Ok((position, rotation)) = self.world.body_transform(handle) else {
				continue;
			};
			let pose = Transform::from((position, rotation));
			let local = match parent_of(world, entity) {
				Some(parent) => world_pose(world, parent).inverse() * pose,
				None => pose,
			};
			if let Ok(mut tf) = world.get::<&mut LocalTransform>(entity) {
				tf.translation = local.translation;
				tf.rotation = local.rotation;
			}
			if let Some(body) = self.bodies.get_mut(&entity) {
				body.pose = (position, rotation);
			}
			written += 1;
		}
		written
	}


	/// Returns how many colliders were created.
	fn sync_tilemap(&mut self, world: &World, entity: Entity) -> usize {
		let owner = owner_of(world, entity).unwrap_or(entity);
		let Some(body) = self.bodies.get(&owner).map(|b| b.handle) else { return 0 };
		let Ok(mut query) = world.query_one::<(&TilemapCollider, &TilemapColliderShapes)>(entity) else { return 0 };
		let Some((collider, shapes)) = query.get() else { return 0 };
		let rel = unscaled(&world_pose(world, owner)).inverse() * unscaled(&world_pose(world, entity));
		let pose = (rel.translation, rel.rotation);
		let at = unscaled(&world_pose(world, entity));
		let one_way_pose = (at.translation, at.rotation);
		if let Some(tilemap) = self.tilemaps.get_mut(&entity)
			&& let Some(body) = tilemap.one_way
			&& !same_pose(tilemap.one_way_pose, one_way_pose)
		{
			let _ = self.world.set_body_transform(body, at.translation, at.rotation);
			tilemap.one_way_pose = one_way_pose;
		}
		if self
			.tilemaps
			.get(&entity)
			.is_some_and(|t| t.owner == owner && t.version == shapes.version && t.collider == *collider && same_pose(t.pose, pose))
		{
			return 0;
		}
		self.remove_tilemap(entity);
		let mut one_way = None;
		if !shapes.one_way.is_empty() {
			let fixed = self.bodies.get(&owner).is_some_and(|b| b.settings.kind == BodyKind::Static);
			let kind = if fixed { BodyKind::Static } else { BodyKind::Kinematic };
			match self.world.create_body(&RigidBody::new(kind).to_def(at.translation, at.rotation, entity.to_bits().get())) {
				Ok(handle) => {
					self.body_entities.insert(handle, entity);
					one_way = Some(handle);
				}
				Err(e) => mochi_warn!("Failed to create the body of one-way tiles: {e:?}"),
			}
		}
		let mut handles = Vec::with_capacity(shapes.shapes.len() + shapes.one_way.len());
		let solid = shapes.shapes.iter().map(|s| (body, rel, s, false));
		let platforms = one_way.into_iter().flat_map(|body| shapes.one_way.iter().map(move |s| (body, Transform::default(), s, true)));
		for (body, rel, (center, shape), one_way) in solid.chain(platforms) {
			let def = ColliderDef {
				shape: shape.clone(),
				material: collider.material.into(),
				offset_position: rel.translation + rel.rotation * *center,
				offset_rotation: rel.rotation,
				is_trigger: collider.is_trigger,
				filter: collider.layers.filter(one_way),
			};
			match self.world.add_collider(body, &def) {
				Ok(handle) => {
					self.collider_entities.insert(handle, entity);
					handles.push(handle);
				}
				Err(e) => mochi_warn!("Failed to add a collider of a tilemap: {e:?}"),
			}
		}
		let created = handles.len();
		self.tilemaps.insert(entity, TilemapBinding { handles, one_way, one_way_pose, owner, collider: *collider, version: shapes.version, pose });
		created
	}

	fn remove_tilemap(&mut self, entity: Entity) {
		let Some(tilemap) = self.tilemaps.remove(&entity) else { return };
		for handle in tilemap.handles {
			self.collider_entities.remove(&handle);
			let _ = self.world.remove_collider(handle);
		}
		if let Some(body) = tilemap.one_way {
			self.body_entities.remove(&body);
			let _ = self.world.destroy_body(body);
		}
	}

	fn resolve_joint(&self, world: &World, entity: Entity, request: &JointRequest) -> Option<((BodyHandle, BodyHandle), JointDef)> {
		let owner = owner_of(world, entity)?;
		let target = request.target?.find(world)?;
		let target_owner = owner_of(world, target)?;
		let body_a = self.bodies.get(&owner)?.handle;
		let body_b = self.bodies.get(&target_owner)?.handle;

		let relative = |owner: Entity, entity: Entity| {
			if owner == entity {
				Transform::default()
			} else {
				world_pose(world, owner).inverse() * world_pose(world, entity)
			}
		};
		let (rel_a, rel_b) = (relative(owner, entity), relative(target_owner, target));
		let (anchor_a, anchor_b) = (rel_a * request.anchor, rel_b * request.target_anchor);
		let def = match request.kind {
			JointKindRequest::Fixed => JointDef::Fixed(FixedJointDef {
				body_a,
				body_b,
				local_anchor_a: anchor_a,
				local_anchor_b: anchor_b,
			}),
			JointKindRequest::Hinge {
				axis,
				target_axis,
				limits,
				lower_deg,
				upper_deg,
			} => JointDef::Hinge(RevoluteJointDef {
				body_a,
				body_b,
				local_anchor_a: anchor_a,
				local_anchor_b: anchor_b,
				local_axis_a: (rel_a.rotation * axis).normalize(),
				local_axis_b: (rel_b.rotation * target_axis).normalize(),
				enable_limits: limits,
				lower_angle_rad: lower_deg.to_radians(),
				upper_angle_rad: upper_deg.to_radians(),
			}),
			JointKindRequest::Distance {
				distance,
				stiffness,
				damping,
			} => JointDef::Distance(DistanceJointDef {
				body_a,
				body_b,
				local_anchor_a: anchor_a,
				local_anchor_b: anchor_b,
				target_distance: distance,
				stiffness,
				damping,
			}),
			JointKindRequest::Spring {
				rest_length,
				stiffness,
				damping,
			} => JointDef::Spring(SpringJointDef {
				body_a,
				body_b,
				local_anchor_a: anchor_a,
				local_anchor_b: anchor_b,
				rest_length,
				stiffness,
				damping,
			}),
		};
		Some(((body_a, body_b), def))
	}

	fn destroy_body(&mut self, entity: Entity) {
		let Some(body) = self.bodies.remove(&entity) else {
			return;
		};
		let joints: Vec<_> = self
			.joints
			.iter()
			.filter(|(_, j)| j.bodies.0 == body.handle || j.bodies.1 == body.handle)
			.map(|(k, _)| *k)
			.collect();
		for key in joints {
			self.remove_joint(key);
		}
		let colliders: Vec<_> = self.colliders.iter().filter(|(_, c)| c.owner == entity).map(|(k, _)| *k).collect();
		for key in colliders {
			self.remove_collider(key);
		}
		let tilemaps: Vec<_> = self.tilemaps.iter().filter(|(_, t)| t.owner == entity).map(|(e, _)| *e).collect();
		for tilemap in tilemaps {
			self.remove_tilemap(tilemap);
		}
		self.body_entities.remove(&body.handle);
		let _ = self.world.destroy_body(body.handle);
	}

	fn remove_collider(&mut self, key: (Entity, ShapeSlot)) {
		if let Some(c) = self.colliders.remove(&key) {
			self.collider_entities.remove(&c.handle);
			let _ = self.world.remove_collider(c.handle);
		}
	}

	fn remove_joint(&mut self, key: (Entity, JointSlot)) {
		if let Some(j) = self.joints.remove(&key) {
			let _ = self.world.remove_joint(j.handle);
		}
	}
}


struct ColliderRequest {
	def: ColliderDef,
	center: Vec3<f32>,
}

impl ColliderRequest {
	fn of<C: Collider>(c: &C) -> Self {
		let p = c.params();
		Self {
			def: ColliderDef {
				shape: c.shape(),
				material: p.material.into(),
				offset_position: Vec3::ZERO,
				offset_rotation: Quat::IDENTITY,
				is_trigger: p.is_trigger,
				filter: p.layers.filter(p.one_way),
			},
			center: p.center,
		}
	}

	fn on_owner(mut self) -> ColliderDef {
		self.def.offset_position = self.center;
		self.def
	}

	/// The collider placed on the owner's body: `entity`'s pose relative to the owner, then `center`.
	fn relative_to(mut self, owner: &Transform<f32>, entity: &Transform<f32>) -> ColliderDef {
		let rel = unscaled(owner).inverse() * unscaled(entity);
		self.def.offset_position = rel.translation + rel.rotation * self.center;
		self.def.offset_rotation = rel.rotation;
		self.def
	}
}

fn collect_colliders(world: &World) -> Vec<(Entity, ShapeSlot, ColliderRequest)> {
	fn of<C: Collider>(world: &World, slot: ShapeSlot, out: &mut Vec<(Entity, ShapeSlot, ColliderRequest)>) {
		out.extend(
			world
				.query::<&C>()
				.without::<&InactiveInHierarchy>()
				.iter()
				.map(|(e, c)| (e, slot, ColliderRequest::of(c))),
		);
	}
	let mut out = Vec::new();
	of::<BoxCollider>(world, ShapeSlot::Box, &mut out);
	of::<SphereCollider>(world, ShapeSlot::Sphere, &mut out);
	of::<CapsuleCollider>(world, ShapeSlot::Capsule, &mut out);
	of::<CylinderCollider>(world, ShapeSlot::Cylinder, &mut out);
	out
}


enum JointKindRequest {
	Fixed,
	Hinge {
		axis: Vec3<f32>,
		target_axis: Vec3<f32>,
		limits: bool,
		lower_deg: f32,
		upper_deg: f32,
	},
	Distance {
		distance: f32,
		stiffness: f32,
		damping: f32,
	},
	Spring {
		rest_length: f32,
		stiffness: f32,
		damping: f32,
	},
}

struct JointRequest {
	target: Option<mochi_ecs::EntityId>,
	anchor: Vec3<f32>,
	target_anchor: Vec3<f32>,
	kind: JointKindRequest,
}

fn collect_joints(world: &World) -> Vec<(Entity, JointSlot, JointRequest)> {
	let mut out = Vec::new();
	for (e, j) in world.query::<&FixedJoint>().iter() {
		out.push((
			e,
			JointSlot::Fixed,
			JointRequest {
				target: j.target,
				anchor: j.anchor,
				target_anchor: j.target_anchor,
				kind: JointKindRequest::Fixed,
			},
		));
	}
	for (e, j) in world.query::<&HingeJoint>().iter() {
		out.push((
			e,
			JointSlot::Hinge,
			JointRequest {
				target: j.target,
				anchor: j.anchor,
				target_anchor: j.target_anchor,
				kind: JointKindRequest::Hinge {
					axis: j.axis,
					target_axis: j.target_axis,
					limits: j.limits,
					lower_deg: j.lower_angle_deg,
					upper_deg: j.upper_angle_deg,
				},
			},
		));
	}
	for (e, j) in world.query::<&DistanceJoint>().iter() {
		out.push((
			e,
			JointSlot::Distance,
			JointRequest {
				target: j.target,
				anchor: j.anchor,
				target_anchor: j.target_anchor,
				kind: JointKindRequest::Distance {
					distance: j.distance,
					stiffness: j.stiffness,
					damping: j.damping,
				},
			},
		));
	}
	for (e, j) in world.query::<&SpringJoint>().iter() {
		out.push((
			e,
			JointSlot::Spring,
			JointRequest {
				target: j.target,
				anchor: j.anchor,
				target_anchor: j.target_anchor,
				kind: JointKindRequest::Spring {
					rest_length: j.rest_length,
					stiffness: j.stiffness,
					damping: j.damping,
				},
			},
		));
	}
	out
}


fn parent_of(world: &World, entity: Entity) -> Option<Entity> {
	world.get::<&Parent>(entity).ok().map(|p| p.get())
}

fn depth(world: &World, entity: Entity) -> usize {
	let mut n = 0;
	let mut cursor = parent_of(world, entity);
	while let Some(parent) = cursor {
		n += 1;
		cursor = parent_of(world, parent);
	}
	n
}

/// The entity whose body a collider or joint on `entity` belongs to: itself or the nearest ancestor with a
/// [`RigidBody`].
fn owner_of(world: &World, entity: Entity) -> Option<Entity> {
	let mut cursor = Some(entity);
	while let Some(e) = cursor {
		if world.satisfies::<&RigidBody>(e).unwrap_or(false) {
			return Some(e);
		}
		cursor = parent_of(world, e);
	}
	None
}

fn unscaled(t: &Transform<f32>) -> Transform<f32> {
	Transform::from((t.translation, t.rotation))
}

fn same_pose(a: (Vec3<f32>, Quat<f32>), b: (Vec3<f32>, Quat<f32>)) -> bool {
	// `1 - |dot|` is too coarse in `f32` for so small an angle. `q` and `-q` are the same rotation.
	let sign = if a.1.dot(b.1) < 0.0 { -1.0 } else { 1.0 };
	let turn = |a: f32, b: f32| (a - b * sign).abs() <= POSE_EPSILON;
	(a.0 - b.0).length() <= POSE_EPSILON
		&& turn(a.1.x, b.1.x)
		&& turn(a.1.y, b.1.y)
		&& turn(a.1.z, b.1.z)
		&& turn(a.1.w, b.1.w)
}

/// The anchors and axes come from world poses, so they carry rounding errors; the other values are compared exactly.
fn same_joint(a: &JointDef, b: &JointDef) -> bool {
	let near = |a: Vec3<f32>, b: Vec3<f32>| (a - b).length() <= POSE_EPSILON;
	macro_rules! same {
		($a:ident, $b:ident, $($field:ident),+) => {
			$(near($a.$field, $b.$field))&&+ && { let mut b = $b.clone(); $(b.$field = $a.$field;)+ *$a == b }
		};
	}
	match (a, b) {
		(JointDef::Fixed(a), JointDef::Fixed(b)) => same!(a, b, local_anchor_a, local_anchor_b),
		(JointDef::Hinge(a), JointDef::Hinge(b)) => same!(a, b, local_anchor_a, local_anchor_b, local_axis_a, local_axis_b),
		(JointDef::Distance(a), JointDef::Distance(b)) => same!(a, b, local_anchor_a, local_anchor_b),
		(JointDef::Spring(a), JointDef::Spring(b)) => same!(a, b, local_anchor_a, local_anchor_b),
		_ => false,
	}
}

fn same_collider(a: &ColliderDef, b: &ColliderDef) -> bool {
	a.shape == b.shape
		&& a.material == b.material
		&& a.is_trigger == b.is_trigger
		&& a.filter == b.filter
		&& same_pose((a.offset_position, a.offset_rotation), (b.offset_position, b.offset_rotation))
}


#[cfg(test)]
mod tests {
	use mochi_math::Rad;

	use super::*;


	#[test]
	fn a_moved_joint_is_told_from_rounding() {
		let hinge = |x: f32, upper: f32| {
			JointDef::Hinge(RevoluteJointDef {
				local_anchor_a: Vec3::new(x, 0.0, 0.0),
				upper_angle_rad: upper,
				..Default::default()
			})
		};
		assert!(same_joint(&hinge(1.0, 0.5), &hinge(1.00001, 0.5)));
		assert!(!same_joint(&hinge(1.0, 0.5), &hinge(1.01, 0.5)));
		assert!(!same_joint(&hinge(1.0, 0.5), &hinge(1.0, 0.6)));
	}

	#[test]
	fn rounding_does_not_count_as_a_new_pose() {
		let axis = Vec3::new(0.3, -0.8, 0.52).normalize();
		let still = (Vec3::ZERO, Quat::default());
		for i in 0..1000 {
			let q = Quat::from_axis_angle(axis, Rad::new(i as f32 * 0.0137));
			assert!(same_pose(still, (Vec3::ZERO, q.inverse() * q)), "step {i}");
			assert!(same_pose((Vec3::ZERO, q), (Vec3::ZERO, -q)), "step {i}");
			let turned = q * Quat::from_axis_angle(axis, Rad::new(0.001));
			assert!(!same_pose((Vec3::ZERO, q), (Vec3::ZERO, turned)), "step {i}");
		}
	}
}
