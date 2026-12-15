// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::collections::{HashMap, HashSet};
use hecs::{Entity, World};
use mochi_math::{Quat, Rad, Vec3};
use mochi_nav::{AgentId, AgentParams, NavMesh};
use mochi_phi::PhysicsWorld;
use crate::{CharacterControllerComponent, RigidBodyComponent, TransformComponent};


/// Movement further than this between frames, not caused by navigation, counts as a teleport.
const TELEPORT_EPSILON: f32 = 0.05;
const TURN_RATE: f32 = 10.0;
/// Arrival also needs the agent nearly at rest; clearing the target while moving would let it coast past the goal.
const ARRIVAL_SPEED: f32 = 0.25;
const MIN_APPROACH_SPEED: f32 = 0.3;


#[derive(Copy, Clone, Debug, PartialEq)]
pub enum NavAgentRequest {
	MoveTo(Vec3<f32>),
	Stop,
}

/// An entity steered over the scene's navmesh by the crowd: path following, local avoidance and separation.
/// Moves through its `CharacterControllerComponent` when it has one, otherwise sets its position directly.
#[derive(Clone, Debug, PartialEq)]
pub struct NavAgentComponent {
	pub radius: f32,
	pub height: f32,
	pub max_speed: f32,
	pub max_acceleration: f32,
	pub separation_weight: f32,
	/// 0 (cheap) to 3 (best).
	pub avoidance_quality: u8,
	/// Distance from the target at which the agent stops and reports arrival.
	pub stopping_distance: f32,
	/// Turn to face the direction of travel.
	pub face_movement: bool,

	/// Pending command, consumed by [`crate::Scene::update_navigation`].
	pub request: Option<NavAgentRequest>,

	// Runtime state owned by the navigation system.
	pub agent: Option<AgentId>,
	pub target: Option<Vec3<f32>>,
	pub velocity: Vec3<f32>,
	pub arrived: bool,
	/// The path ends short of the target.
	pub partial: bool,
	/// The last target was off the mesh or had no path.
	pub unreachable: bool,
	synced_params: Option<AgentParams>,
	last_position: Option<Vec3<f32>>,
}

impl Default for NavAgentComponent {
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
			synced_params: None,
			last_position: None,
		}
	}
}

impl NavAgentComponent {
	pub fn from_desc(d: &mochi_files::mscene::NavAgentDesc) -> Self {
		Self {
			radius: d.radius,
			height: d.height,
			max_speed: d.max_speed,
			max_acceleration: d.max_acceleration,
			separation_weight: d.separation_weight,
			avoidance_quality: d.avoidance_quality,
			stopping_distance: d.stopping_distance,
			face_movement: d.face_movement,
			..Default::default()
		}
	}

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


/// Crowd bookkeeping of a scene: which entity owns which crowd agent.
#[derive(Default)]
pub(crate) struct NavAgents {
	agents: HashMap<Entity, AgentId>,
}

impl NavAgents {
	/// Forgets every agent (the navmesh they lived in was replaced).
	pub(crate) fn reset(&mut self, world: &mut World) {
		self.agents.clear();
		for (_, agent) in world.query_mut::<&mut NavAgentComponent>() {
			agent.forget_agent();
		}
	}

	pub(crate) fn update(&mut self, world: &mut World, nav: Option<&mut NavMesh>, mut physics: Option<&mut PhysicsWorld>, dt: f32) {
		let Some(nav) = nav else {
			return;
		};
		let mut seen = HashSet::with_capacity(self.agents.len());

		for (entity, (agent, tf)) in world.query_mut::<(&mut NavAgentComponent, &TransformComponent)>() {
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
		for (entity, (agent, tf, cc, rb)) in world.query_mut::<(
			&mut NavAgentComponent,
			&mut TransformComponent,
			Option<&mut CharacterControllerComponent>,
			Option<&RigidBodyComponent>,
		)>() {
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

			let start = tf.translation;
			tf.translation = match (cc, physics.as_deref_mut()) {
				(Some(cc), Some(physics)) => {
					let body = rb.map(|r| r.handle).filter(|h| h.is_valid());
					let end = cc.move_and_slide(physics, start, state.position - start, body);
					if let Some(body) = body
						&& rb.is_some_and(|r| r.def.body_type != mochi_phi::BodyType::Dynamic)
					{
						let _ = physics.set_body_transform(body, end, tf.rotation);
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


#[cfg(test)]
mod tests {
	use mochi_nav::{NavGeometry, NavSettings, bake, box_corners};
	use super::*;
	use crate::Scene;

	/// 20 x 20 m floor with a wall across z = 0, open at x > 6.
	fn scene_with_navmesh() -> Scene {
		let mut g = NavGeometry::default();
		g.append(
			[[-10.0, 0.0, -10.0], [10.0, 0.0, -10.0], [10.0, 0.0, 10.0], [-10.0, 0.0, 10.0]],
			[[0, 2, 1], [0, 3, 2]],
		);
		g.append_box(box_corners([8.0, 1.0, 0.25]).map(|[x, y, z]| [x - 2.0, y + 1.0, z]));
		let mut scene = Scene::new();
		scene.set_navmesh(Some(NavMesh::from_data(&bake(&g, &NavSettings::default()).unwrap()).unwrap()));
		scene
	}

	fn spawn_agent(scene: &mut Scene, at: Vec3<f32>) -> Entity {
		let tf = TransformComponent(mochi_math::Transform {
			translation: at,
			..mochi_math::Transform::IDENTITY
		});
		scene.world_mut().spawn((tf, NavAgentComponent::default()))
	}

	fn run(scene: &mut Scene, seconds: f32) {
		for _ in 0..(seconds * 60.0) as usize {
			scene.update_navigation(1.0 / 60.0, None);
		}
	}

	fn pos(scene: &Scene, e: Entity) -> Vec3<f32> {
		scene.world().get::<&TransformComponent>(e).unwrap().translation
	}

	#[test]
	fn agent_walks_to_target_and_reports_arrival() {
		let mut scene = scene_with_navmesh();
		let e = spawn_agent(&mut scene, Vec3::new(-5.0, 0.0, -5.0));
		scene.world().get::<&mut NavAgentComponent>(e).unwrap().move_to(Vec3::new(-5.0, 0.0, 5.0));
		run(&mut scene, 1.0);
		{
			let a = scene.world().get::<&NavAgentComponent>(e).unwrap();
			assert!(a.is_moving() && !a.arrived && a.velocity.length() > 1.0);
		}
		let r = scene.world().get::<&TransformComponent>(e).unwrap().rotation;
		assert!((r.dot(Quat::IDENTITY)).abs() < 0.999, "agent turned towards its path");

		run(&mut scene, 25.0);
		let a = scene.world().get::<&NavAgentComponent>(e).unwrap();
		assert!(a.arrived && !a.is_moving(), "arrived: {:?}", pos(&scene, e));
		assert!((pos(&scene, e) - Vec3::new(-5.0, 0.0, 5.0)).length() < 0.5);
	}

	#[test]
	fn fast_agents_brake_instead_of_overshooting() {
		let mut scene = scene_with_navmesh();
		let e = spawn_agent(&mut scene, Vec3::new(-8.0, 0.0, -6.0));
		{
			let mut a = scene.world().get::<&mut NavAgentComponent>(e).unwrap();
			a.max_speed = 8.0;
			a.move_to(Vec3::new(4.0, 0.0, -6.0));
		}
		let mut furthest: f32 = f32::MIN;
		for _ in 0..(5 * 60) {
			scene.update_navigation(1.0 / 60.0, None);
			furthest = furthest.max(pos(&scene, e).x);
		}
		assert!(furthest < 4.1, "overshot to x = {furthest}");
		assert!(scene.world().get::<&NavAgentComponent>(e).unwrap().arrived);
		assert!((pos(&scene, e).x - 4.0).abs() < 0.15);
	}

	#[test]
	fn unreachable_target_stop_teleport_and_despawn() {
		let mut scene = scene_with_navmesh();
		let e = spawn_agent(&mut scene, Vec3::new(-5.0, 0.0, -5.0));
		scene.world().get::<&mut NavAgentComponent>(e).unwrap().move_to(Vec3::new(500.0, 0.0, 0.0));
		run(&mut scene, 0.1);
		assert!(scene.world().get::<&NavAgentComponent>(e).unwrap().unreachable);

		scene.world().get::<&mut NavAgentComponent>(e).unwrap().move_to(Vec3::new(5.0, 0.0, -5.0));
		run(&mut scene, 0.5);
		scene.world().get::<&mut NavAgentComponent>(e).unwrap().stop();
		run(&mut scene, 1.0);
		let stopped_at = pos(&scene, e);
		run(&mut scene, 1.0);
		assert!((pos(&scene, e) - stopped_at).length() < 0.1, "stopped agents stay put");

		// Moved by "a script": the crowd follows instead of pulling it back.
		scene.world().get::<&mut TransformComponent>(e).unwrap().translation = Vec3::new(2.0, 0.0, 6.0);
		run(&mut scene, 0.2);
		assert!((pos(&scene, e) - Vec3::new(2.0, 0.0, 6.0)).length() < 0.3);

		let other = spawn_agent(&mut scene, Vec3::new(0.0, 0.0, -8.0));
		run(&mut scene, 0.1);
		scene.world_mut().despawn(e).unwrap();
		run(&mut scene, 0.1);
		assert_eq!(scene.nav_agents.agents.len(), 1);
		assert!(scene.nav_agents.agents.contains_key(&other));
	}

	#[test]
	fn replacing_the_navmesh_resets_agents() {
		let mut scene = scene_with_navmesh();
		let e = spawn_agent(&mut scene, Vec3::new(-5.0, 0.0, -5.0));
		run(&mut scene, 0.1);
		assert!(scene.world().get::<&NavAgentComponent>(e).unwrap().agent.is_some());
		scene.set_navmesh(None);
		assert!(scene.world().get::<&NavAgentComponent>(e).unwrap().agent.is_none());
		run(&mut scene, 0.1);
		assert!(scene.world().get::<&NavAgentComponent>(e).unwrap().agent.is_none(), "no navmesh, no agent");
	}
}
