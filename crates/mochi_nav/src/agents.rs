// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::collections::{HashMap, HashSet};
use mochi_ecs::{Component, Entity, World};
use mochi_math::{Quat, Rad, Vec3};
use crate::{AgentId, AgentParams, NavMesh, Obstacle, ObstacleId, ObstacleShape};
use mochi_ecs::{LocalTransform, Scene, WorldTransform};
use mochi_physics::{BodyKind, CharacterController, Physics};


/// Movement further than this between frames, not caused by navigation, counts as a teleport.
const TELEPORT_EPSILON: f32 = 0.05;
const TURN_RATE: f32 = 10.0;
/// Arrival also needs the agent nearly at rest; clearing the target while moving would let it coast past the goal.
const ARRIVAL_SPEED: f32 = 0.25;
const MIN_APPROACH_SPEED: f32 = 0.3;
/// Navmesh tiles rebuilt per frame for moving obstacles; the rest waits for later frames.
const TILE_REBUILD_BUDGET: usize = 4;
const OBSTACLE_MOVE_EPSILON: f32 = 0.02;
const OBSTACLE_TURN_EPSILON: f32 = 0.01;


#[derive(Copy, Clone, Debug, PartialEq)]
pub enum NavAgentRequest {
	MoveTo(Vec3<f32>),
	Stop,
}

/// An entity steered over the scene's navmesh by the crowd: path following, local avoidance and separation.
/// Moves through its `CharacterController` when it has one, otherwise sets its position directly.
#[derive(Component, Clone, Debug, PartialEq)]
#[component(category = "Navigation")]
pub struct NavAgent {
	pub radius: f32,
	pub height: f32,
	pub max_speed: f32,
	pub max_acceleration: f32,
	pub separation_weight: f32,
	/// 0 (cheap) to 3 (best).
	#[reflect(range(0, 3))]
	pub avoidance_quality: u8,
	/// Distance from the target at which the agent stops and reports arrival.
	pub stopping_distance: f32,
	/// Turn to face the direction of travel.
	pub face_movement: bool,

	/// Pending command, consumed by [`update_navigation`].
	#[reflect(skip)]
	pub request: Option<NavAgentRequest>,

	// Runtime state owned by the navigation system.
	#[reflect(skip)]
	pub agent: Option<AgentId>,
	#[reflect(skip)]
	pub target: Option<Vec3<f32>>,
	#[reflect(skip)]
	pub velocity: Vec3<f32>,
	#[reflect(skip)]
	pub arrived: bool,
	/// The path ends short of the target.
	#[reflect(skip)]
	pub partial: bool,
	/// The last target was off the mesh or had no path.
	#[reflect(skip)]
	pub unreachable: bool,
	/// Currently crossing an off-mesh link (jump, ladder).
	#[reflect(skip)]
	pub on_link: bool,
	#[reflect(skip)]
	synced_params: Option<AgentParams>,
	#[reflect(skip)]
	last_position: Option<Vec3<f32>>,
}

impl Default for NavAgent {
	fn default() -> Self {
		let p = AgentParams::default();
		Self {
			radius: p.radius,
			height: p.height,
			max_speed: p.max_speed,
			max_acceleration: p.max_acceleration,
			separation_weight: p.separation_weight,
			avoidance_quality: p.avoidance_quality,
			stopping_distance: 0.2,
			face_movement: true,
			request: None,
			agent: None,
			target: None,
			velocity: Vec3::ZERO,
			arrived: false,
			partial: false,
			unreachable: false,
			on_link: false,
			synced_params: None,
			last_position: None,
		}
	}
}

impl NavAgent {
	pub fn move_to(&mut self, target: Vec3<f32>) {
		self.request = Some(NavAgentRequest::MoveTo(target));
	}

	pub fn stop(&mut self) {
		self.request = Some(NavAgentRequest::Stop);
	}

	pub fn is_moving(&self) -> bool {
		self.target.is_some() || matches!(self.request, Some(NavAgentRequest::MoveTo(_)))
	}

	pub fn params(&self) -> AgentParams {
		AgentParams {
			radius: self.radius,
			height: self.height,
			max_acceleration: self.max_acceleration,
			max_speed: self.max_speed,
			separation_weight: self.separation_weight,
			avoidance_quality: self.avoidance_quality,
		}
	}

	/// Settings without runtime state, for duplicating an entity.
	pub fn fresh_copy(&self) -> Self {
		Self {
			radius: self.radius,
			height: self.height,
			max_speed: self.max_speed,
			max_acceleration: self.max_acceleration,
			separation_weight: self.separation_weight,
			avoidance_quality: self.avoidance_quality,
			stopping_distance: self.stopping_distance,
			face_movement: self.face_movement,
			..Default::default()
		}
	}

	fn forget_agent(&mut self) {
		self.agent = None;
		self.synced_params = None;
		self.last_position = None;
	}
}


/// Carves its shape out of the scene's navmesh and follows the entity (position and yaw).
/// Needs a navmesh baked with `runtime_rebuild`, which baking enables when a scene has obstacles.
#[derive(Component, Clone, Debug, Default, PartialEq)]
#[component(category = "Navigation")]
pub struct NavObstacle {
	pub shape: ObstacleShape,
	#[reflect(skip)]
	handle: Option<ObstacleId>,
	#[reflect(skip)]
	placed: Option<(Vec3<f32>, f32)>,
}

impl NavObstacle {
	pub fn new(shape: ObstacleShape) -> Self {
		Self {
			shape,
			handle: None,
			placed: None,
		}
	}

	/// Whether the obstacle is registered with a rebuildable navmesh.
	pub fn is_active(&self) -> bool {
		self.handle.is_some()
	}

	fn forget(&mut self) {
		self.handle = None;
		self.placed = None;
	}
}

/// An off-mesh link baked into the navmesh, from the entity to `end` (entity-local): jumps, ladders, drops.
#[derive(Component, Copy, Clone, Debug, PartialEq)]
#[component(category = "Navigation")]
pub struct OffMeshLink {
	pub end: Vec3<f32>,
	pub radius: f32,
	pub bidirectional: bool,
}

impl Default for OffMeshLink {
	fn default() -> Self {
		Self {
			end: Vec3::new(0.0, 0.0, 2.0),
			radius: 0.5,
			bidirectional: true,
		}
	}
}

/// Navmesh bake settings of the scene, on the `Environment` entity; `mochi compile` bakes scenes that have it.
#[derive(Component, Clone, Debug, Default, PartialEq)]
#[component(name = "Navigation", scene_setting)]
pub struct NavigationSettings(pub mochi_files::mnav::NavSettings);


/// Crowd and obstacle bookkeeping of a scene.
#[derive(Default)]
struct NavAgents {
	agents: HashMap<Entity, AgentId>,
	obstacles: HashMap<Entity, ObstacleId>,
}

/// Rotation around +Y that maps local +X onto the rotated +X (shim convention).
fn yaw_of(rotation: Quat<f32>) -> f32 {
	let x = rotation * Vec3::new(1.0, 0.0, 0.0);
	(-x.z).atan2(x.x)
}

impl NavAgents {
	/// Forgets every agent (the navmesh they lived in was replaced).
	fn reset(&mut self, world: &mut World) {
		self.agents.clear();
		self.obstacles.clear();
		for (_, agent) in world.query_mut::<&mut NavAgent>() {
			agent.forget_agent();
		}
		for (_, obstacle) in world.query_mut::<&mut NavObstacle>() {
			obstacle.forget();
		}
	}

	fn sync_obstacles(&mut self, world: &mut World, nav: &mut NavMesh) {
		let mut seen = HashMap::with_capacity(self.obstacles.len());
		for (entity, (obstacle, tf, global)) in
			world.query_mut::<(&mut NavObstacle, &LocalTransform, Option<&WorldTransform>)>()
		{
			let position = global.map_or(tf.translation, |g| g.translation());
			let yaw = yaw_of(tf.rotation);
			let shape = Obstacle {
				shape: obstacle.shape,
				position,
				yaw,
			};
			match obstacle.handle {
				None => {
					obstacle.handle = nav.add_obstacle(shape);
					obstacle.placed = Some((position, yaw));
				}
				Some(id) => {
					let moved = obstacle.placed.is_none_or(|(p, y)| {
						(p - position).length() > OBSTACLE_MOVE_EPSILON || (y - yaw).abs() > OBSTACLE_TURN_EPSILON
					});
					if moved {
						nav.move_obstacle(id, shape);
						obstacle.placed = Some((position, yaw));
					}
				}
			}
			if let Some(id) = obstacle.handle {
				seen.insert(entity, id);
			}
		}
		for (entity, id) in &self.obstacles {
			if seen.get(entity) != Some(id) {
				nav.remove_obstacle(*id);
			}
		}
		self.obstacles = seen;
		nav.rebuild_dirty_tiles(TILE_REBUILD_BUDGET);
	}

	fn update(&mut self, world: &mut World, nav: Option<&mut NavMesh>, mut physics: Option<&mut Physics>, dt: f32) {
		let Some(nav) = nav else {
			return;
		};
		self.sync_obstacles(world, nav);
		let mut seen = HashSet::with_capacity(self.agents.len());

		for (entity, (agent, tf)) in world.query_mut::<(&mut NavAgent, &LocalTransform)>() {
			seen.insert(entity);
			let position = tf.translation;
			let params = agent.params();

			let teleported = agent.last_position.is_some_and(|p| (p - position).length() > TELEPORT_EPSILON);
			if let Some(id) = agent.agent
				&& teleported
			{
				nav.remove_agent(id);
				agent.forget_agent();
				if let Some(t) = agent.target
					&& agent.request.is_none()
				{
					agent.request = Some(NavAgentRequest::MoveTo(t));
				}
			}
			if agent.agent.is_none() {
				agent.agent = nav.add_agent(position, &params);
				agent.synced_params = Some(params);
				if agent.agent.is_none() {
					continue;
				}
			}
			let id = agent.agent.expect("added above");

			match agent.request.take() {
				Some(NavAgentRequest::MoveTo(target)) => {
					agent.arrived = false;
					if nav.set_agent_target(id, target) {
						agent.target = Some(target);
						agent.unreachable = false;
					} else {
						agent.target = None;
						agent.unreachable = true;
					}
				}
				Some(NavAgentRequest::Stop) => {
					nav.clear_agent_target(id);
					agent.target = None;
				}
				None => {}
			}

			// Detour only slows down within two radii of the goal; brake early enough to stop on it.
			let mut params = params;
			if let Some(target) = agent.target {
				let to = target - position;
				let remaining = (Vec3::new(to.x, 0.0, to.z).length() - agent.stopping_distance * 0.5).max(0.0);
				let braking_speed = (2.0 * params.max_acceleration * remaining).sqrt();
				params.max_speed = params.max_speed.min(braking_speed.max(MIN_APPROACH_SPEED));
			}
			if agent.synced_params != Some(params) {
				nav.set_agent_params(id, &params);
				agent.synced_params = Some(params);
			}
		}

		for (entity, id) in &self.agents {
			if !seen.contains(entity) {
				nav.remove_agent(*id);
			}
		}

		nav.update_agents(dt);

		self.agents.clear();
		for (entity, (agent, tf, cc)) in world.query_mut::<(&mut NavAgent, &mut LocalTransform, Option<&mut CharacterController>)>() {
			let Some(id) = agent.agent else {
				continue;
			};
			self.agents.insert(entity, id);
			let Some(state) = nav.agent_state(id) else {
				agent.forget_agent();
				continue;
			};
			agent.velocity = state.velocity;
			agent.partial = state.partial;
			agent.on_link = state.on_link;

			let start = tf.translation;
			tf.translation = match (cc, physics.as_deref_mut()) {
				(Some(cc), Some(physics)) => {
					let end = cc.move_and_slide(physics, start, state.position - start, physics.body_of(entity));
					if physics.body_kind(entity).is_some_and(|k| k != BodyKind::Dynamic) {
						physics.teleport(entity, end, tf.rotation);
					}
					end
				}
				_ => state.position,
			};
			agent.last_position = Some(tf.translation);

			let flat = Vec3::new(state.velocity.x, 0.0, state.velocity.z);
			if agent.face_movement && flat.length() > 0.1 {
				let yaw = (-flat.x).atan2(-flat.z);
				let facing = Quat::from_axis_angle(Vec3::UP, Rad::new(yaw));
				tf.rotation = tf.rotation.slerp(facing, (dt * TURN_RATE).min(1.0)).normalize();
			}

			if state.target_failed && agent.target.is_some() {
				agent.target = None;
				agent.unreachable = true;
				nav.clear_agent_target(id);
			} else if let Some(target) = state.target.filter(|_| agent.target.is_some()) {
				let to = target - tf.translation;
				let flat_dist = Vec3::new(to.x, 0.0, to.z).length();
				if flat_dist <= agent.stopping_distance.max(0.05) && flat.length() <= ARRIVAL_SPEED {
					agent.target = None;
					agent.arrived = true;
					nav.clear_agent_target(id);
				}
			}
		}
	}
}


/// A scene's navmesh and the crowd state of its agents and obstacles, stored as a scene resource.
#[derive(Default)]
pub struct Navigation {
	navmesh: Option<NavMesh>,
	agents: NavAgents,
}

impl Navigation {
	pub fn navmesh(&self) -> Option<&NavMesh> {
		self.navmesh.as_ref()
	}

	pub fn navmesh_mut(&mut self) -> Option<&mut NavMesh> {
		self.navmesh.as_mut()
	}

	/// Replaces the navmesh; agents re-join the new one on the next update.
	pub fn set_navmesh(&mut self, world: &mut World, navmesh: Option<NavMesh>) {
		self.agents.reset(world);
		self.navmesh = navmesh;
	}

	/// Steers every [`NavAgent`] over the navmesh and moves its entity.
	pub fn update(&mut self, world: &mut World, physics: Option<&mut Physics>, dt: f32) {
		self.agents.update(world, self.navmesh.as_mut(), physics, dt);
	}
}

pub fn set_navmesh(scene: &mut Scene, navmesh: Option<NavMesh>) {
	let (world, resources) = scene.split_mut();
	resources.get_or_default::<Navigation>().set_navmesh(world, navmesh);
}

pub fn update_navigation(scene: &mut Scene, dt: f32, physics: Option<&mut Physics>) {
	let (world, resources) = scene.split_mut();
	if let Some(nav) = resources.get_mut::<Navigation>() {
		nav.update(world, physics, dt);
	}
}


#[cfg(test)]
mod tests {
	use crate::{NavGeometry, NavSettings, bake, box_corners};
	use super::*;

	/// 20 x 20 m floor with a wall across z = 0, open at x > 6.
	fn scene_with_navmesh() -> Scene {
		let mut g = NavGeometry::default();
		g.append(
			[[-10.0, 0.0, -10.0], [10.0, 0.0, -10.0], [10.0, 0.0, 10.0], [-10.0, 0.0, 10.0]],
			[[0, 2, 1], [0, 3, 2]],
		);
		g.append_box(box_corners([8.0, 1.0, 0.25]).map(|[x, y, z]| [x - 2.0, y + 1.0, z]));
		let mut scene = Scene::new();
		set_navmesh(&mut scene, Some(NavMesh::from_data(&bake(&g, &NavSettings::default()).unwrap()).unwrap()));
		scene
	}

	fn spawn_agent(scene: &mut Scene, at: Vec3<f32>) -> Entity {
		let tf = LocalTransform(mochi_math::Transform {
			translation: at,
			..mochi_math::Transform::IDENTITY
		});
		scene.world_mut().spawn((tf, NavAgent::default()))
	}

	fn run(scene: &mut Scene, seconds: f32) {
		for _ in 0..(seconds * 60.0) as usize {
			update_navigation(scene, 1.0 / 60.0, None);
		}
	}

	fn pos(scene: &Scene, e: Entity) -> Vec3<f32> {
		scene.world().get::<&LocalTransform>(e).unwrap().translation
	}

	#[test]
	fn agent_walks_to_target_and_reports_arrival() {
		let mut scene = scene_with_navmesh();
		let e = spawn_agent(&mut scene, Vec3::new(-5.0, 0.0, -5.0));
		scene.world().get::<&mut NavAgent>(e).unwrap().move_to(Vec3::new(-5.0, 0.0, 5.0));
		run(&mut scene, 1.0);
		{
			let a = scene.world().get::<&NavAgent>(e).unwrap();
			assert!(a.is_moving() && !a.arrived && a.velocity.length() > 1.0);
		}
		let r = scene.world().get::<&LocalTransform>(e).unwrap().rotation;
		assert!((r.dot(Quat::IDENTITY)).abs() < 0.999, "agent turned towards its path");

		run(&mut scene, 25.0);
		let a = scene.world().get::<&NavAgent>(e).unwrap();
		assert!(a.arrived && !a.is_moving(), "arrived: {:?}", pos(&scene, e));
		assert!((pos(&scene, e) - Vec3::new(-5.0, 0.0, 5.0)).length() < 0.5);
	}

	#[test]
	fn fast_agents_brake_instead_of_overshooting() {
		let mut scene = scene_with_navmesh();
		let e = spawn_agent(&mut scene, Vec3::new(-8.0, 0.0, -6.0));
		{
			let mut a = scene.world().get::<&mut NavAgent>(e).unwrap();
			a.max_speed = 8.0;
			a.move_to(Vec3::new(4.0, 0.0, -6.0));
		}
		let mut furthest: f32 = f32::MIN;
		for _ in 0..(5 * 60) {
			update_navigation(&mut scene, 1.0 / 60.0, None);
			furthest = furthest.max(pos(&scene, e).x);
		}
		assert!(furthest < 4.1, "overshot to x = {furthest}");
		assert!(scene.world().get::<&NavAgent>(e).unwrap().arrived);
		assert!((pos(&scene, e).x - 4.0).abs() < 0.15);
	}

	#[test]
	fn unreachable_target_stop_teleport_and_despawn() {
		let mut scene = scene_with_navmesh();
		let e = spawn_agent(&mut scene, Vec3::new(-5.0, 0.0, -5.0));
		scene.world().get::<&mut NavAgent>(e).unwrap().move_to(Vec3::new(500.0, 0.0, 0.0));
		run(&mut scene, 0.1);
		assert!(scene.world().get::<&NavAgent>(e).unwrap().unreachable);

		scene.world().get::<&mut NavAgent>(e).unwrap().move_to(Vec3::new(5.0, 0.0, -5.0));
		run(&mut scene, 0.5);
		scene.world().get::<&mut NavAgent>(e).unwrap().stop();
		run(&mut scene, 1.0);
		let stopped_at = pos(&scene, e);
		run(&mut scene, 1.0);
		assert!((pos(&scene, e) - stopped_at).length() < 0.1, "stopped agents stay put");

		// Moved by "a script": the crowd follows instead of pulling it back.
		scene.world().get::<&mut LocalTransform>(e).unwrap().translation = Vec3::new(2.0, 0.0, 6.0);
		run(&mut scene, 0.2);
		assert!((pos(&scene, e) - Vec3::new(2.0, 0.0, 6.0)).length() < 0.3);

		let other = spawn_agent(&mut scene, Vec3::new(0.0, 0.0, -8.0));
		run(&mut scene, 0.1);
		scene.world_mut().despawn(e).unwrap();
		run(&mut scene, 0.1);
		assert_eq!(scene.resource::<Navigation>().unwrap().agents.agents.len(), 1);
		assert!(scene.resource::<Navigation>().unwrap().agents.agents.contains_key(&other));
	}

	#[test]
	fn obstacle_components_follow_their_entity_and_go_away_on_despawn() {
		let mut g = NavGeometry::default();
		g.append(
			[[-10.0, 0.0, -10.0], [10.0, 0.0, -10.0], [10.0, 0.0, 10.0], [-10.0, 0.0, 10.0]],
			[[0, 2, 1], [0, 3, 2]],
		);
		g.append_box(box_corners([8.0, 1.0, 0.25]).map(|[x, y, z]| [x - 2.0, y + 1.0, z]));
		let settings = NavSettings {
			runtime_rebuild: true,
			..NavSettings::default()
		};
		let mut scene = Scene::new();
		set_navmesh(&mut scene, Some(NavMesh::from_data(&bake(&g, &settings).unwrap()).unwrap()));

		let plug_tf = LocalTransform(mochi_math::Transform {
			translation: Vec3::new(8.0, 1.0, 0.0),
			..mochi_math::Transform::IDENTITY
		});
		let plug = scene.world_mut().spawn((
			plug_tf,
			NavObstacle::new(ObstacleShape::Box {
				half_extents: Vec3::new(2.2, 1.0, 0.5),
			}),
		));
		let blocked = |scene: &mut Scene| {
			scene
				.resource_mut::<Navigation>()
				.unwrap()
				.navmesh_mut()
				.unwrap()
				.find_path(Vec3::new(-5.0, 0.0, -5.0), Vec3::new(-5.0, 0.0, 5.0))
				.unwrap()
				.partial
		};
		run(&mut scene, 0.2);
		assert!(scene.world().get::<&NavObstacle>(plug).unwrap().is_active());
		assert_eq!(scene.resource::<Navigation>().unwrap().navmesh().unwrap().pending_tile_rebuilds(), 0);
		assert!(blocked(&mut scene));

		scene.world().get::<&mut LocalTransform>(plug).unwrap().translation = Vec3::new(8.0, 1.0, 6.0);
		run(&mut scene, 0.2);
		assert!(!blocked(&mut scene), "moving the plug reopens the gap");

		scene.world().get::<&mut LocalTransform>(plug).unwrap().translation = Vec3::new(8.0, 1.0, 0.0);
		run(&mut scene, 0.2);
		assert!(blocked(&mut scene));
		scene.world_mut().despawn(plug).unwrap();
		run(&mut scene, 0.2);
		assert!(!blocked(&mut scene), "despawning removes the obstacle");
		assert_eq!(scene.resource::<Navigation>().unwrap().navmesh().unwrap().obstacle_count(), 0);
	}

	#[test]
	fn replacing_the_navmesh_resets_agents() {
		let mut scene = scene_with_navmesh();
		let e = spawn_agent(&mut scene, Vec3::new(-5.0, 0.0, -5.0));
		run(&mut scene, 0.1);
		assert!(scene.world().get::<&NavAgent>(e).unwrap().agent.is_some());
		set_navmesh(&mut scene, None);
		assert!(scene.world().get::<&NavAgent>(e).unwrap().agent.is_none());
		run(&mut scene, 0.1);
		assert!(scene.world().get::<&NavAgent>(e).unwrap().agent.is_none(), "no navmesh, no agent");
	}
}
