// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use mochi_math::Vec3;
use mochi_nav::{NavError, NavGeometry, NavMesh, NavMeshData, NavSettings, bake, box_corners};


/// A 20 x 20 m floor with a 2 m tall wall across the middle (z = 0) that leaves a gap at x > 6.
fn arena() -> NavGeometry {
	let mut g = NavGeometry::default();
	g.append(
		[[-10.0, 0.0, -10.0], [10.0, 0.0, -10.0], [10.0, 0.0, 10.0], [-10.0, 0.0, 10.0]],
		[[0, 2, 1], [0, 3, 2]],
	);
	let wall = box_corners([8.0, 1.0, 0.25]).map(|[x, y, z]| [x - 2.0, y + 1.0, z]);
	g.append_box(wall);
	g
}

fn baked() -> NavMeshData {
	bake(&arena(), &NavSettings::default()).expect("bake")
}

fn path_length(points: &[Vec3<f32>]) -> f32 {
	points.windows(2).map(|w| (w[1] - w[0]).length()).sum()
}


#[test]
fn bakes_a_multi_tile_mesh_that_round_trips_through_bytes() {
	let data = baked();
	assert!(data.tiles.len() > 1, "20 m at 0.2 m cells and 64-cell tiles needs several tiles");
	let back = NavMeshData::from_bytes(&data.to_bytes()).unwrap();
	assert_eq!(back, data);
	let mesh = NavMesh::from_data(&back).unwrap();
	assert!(mesh.poly_count() > 0);
	assert!(!mesh.edges().is_empty());
}

#[test]
fn path_goes_around_the_wall() {
	let mut mesh = NavMesh::from_data(&baked()).unwrap();
	let (start, goal) = (Vec3::new(-5.0, 0.0, -5.0), Vec3::new(-5.0, 0.0, 5.0));
	let path = mesh.find_path(start, goal).expect("path exists through the gap");
	assert!(!path.partial);
	assert!(path.points.len() >= 3, "must bend around the wall, got {:?}", path.points);
	assert!((path.points[0] - start).length() < 0.5);
	assert!((*path.points.last().unwrap() - goal).length() < 0.5);
	assert!(path.points.iter().any(|p| p.x > 5.5), "detour passes the gap at x > 6: {:?}", path.points);
	assert!(path_length(&path.points) > 20.0, "straight line is 10 m, the detour is much longer");
}

#[test]
fn closest_point_raycast_and_random_point() {
	let mut mesh = NavMesh::from_data(&baked()).unwrap();
	let snapped = mesh.closest_point(Vec3::new(1.0, 1.5, -3.0)).expect("floor below");
	assert!(snapped.y.abs() < 0.3 && (snapped.x - 1.0).abs() < 0.3);
	assert!(mesh.closest_point(Vec3::new(100.0, 0.0, 100.0)).is_none(), "far off the mesh");

	let hit = mesh.raycast(Vec3::new(-5.0, 0.0, -5.0), Vec3::new(-5.0, 0.0, 5.0)).expect("the wall blocks");
	assert!(hit.position.z < 0.0 && hit.position.z > -1.0, "stops just before the wall: {:?}", hit.position);
	assert!(hit.normal.z < -0.9, "wall faces the start: {:?}", hit.normal);
	assert!(mesh.raycast(Vec3::new(-5.0, 0.0, -5.0), Vec3::new(5.0, 0.0, -5.0)).is_none(), "open floor");

	let a = mesh.random_point(7).unwrap();
	assert_eq!(mesh.random_point(7), Some(a), "same seed, same point");
	assert!(a.x.abs() <= 10.0 && a.z.abs() <= 10.0);
}

#[test]
fn unreachable_goal_gives_a_partial_path() {
	let mut g = arena();
	// A separate island floating 5 m away with no connection.
	g.append(
		[[20.0, 0.0, -2.0], [24.0, 0.0, -2.0], [24.0, 0.0, 2.0], [20.0, 0.0, 2.0]],
		[[0, 2, 1], [0, 3, 2]],
	);
	let mut mesh = NavMesh::from_data(&bake(&g, &NavSettings::default()).unwrap()).unwrap();
	let path = mesh.find_path(Vec3::new(-5.0, 0.0, -5.0), Vec3::new(22.0, 0.0, 0.0)).unwrap();
	assert!(path.partial);
	assert!(path.points.last().unwrap().x < 10.5);
}

#[test]
fn empty_geometry_is_an_error() {
	assert_eq!(bake(&NavGeometry::default(), &NavSettings::default()), Err(NavError::NoGeometry));
	assert!(NavMesh::from_bytes(b"nope").is_err());
}

#[test]
fn scene_colliders_are_gathered_in_world_space() {
	use mochi_files::mnav::NavGeometrySource;
	use mochi_files::mscene::{BodyType, ColliderShape, Component, EntityRecord, MSceneData, Transform};
	use mochi_nav::gather_scene_geometry;

	let collider = |half: [f32; 3], trigger: bool| Component::Collider {
		shape: ColliderShape::Box { half_extents: half },
		friction: 0.5,
		restitution: 0.0,
		is_trigger: trigger,
	};
	let body = |body_type| Component::RigidBody {
		body_type,
		mass: 1.0,
		linear_damping: 0.0,
		angular_damping: 0.0,
		gravity_scale: 1.0,
		use_ccd: false,
	};
	let record = |name: &str, parent, x: f32, components| EntityRecord {
		name: name.into(),
		parent,
		transform: Transform {
			translation: [x, 0.0, 0.0],
			..Default::default()
		},
		components,
	};
	let scene = MSceneData {
		entities: vec![
			record("Level", None, 100.0, vec![]),
			record("Floor", Some(0), 0.0, vec![collider([10.0, 0.1, 10.0], false), body(BodyType::Static)]),
			record("Crate", None, 0.0, vec![collider([1.0, 1.0, 1.0], false), body(BodyType::Dynamic)]),
			record("Zone", None, 0.0, vec![collider([50.0, 1.0, 50.0], true)]),
			record("CrateBox", Some(2), 0.0, vec![collider([1.0, 1.0, 1.0], false)]),
			record(
				"Agent",
				None,
				0.0,
				vec![Component::NavAgent(Default::default()), collider([0.5, 1.0, 0.5], false)],
			),
			record("Player", None, 0.0, vec![Component::CharacterController(Default::default())]),
			record("PlayerBox", Some(6), 0.0, vec![collider([0.5, 1.0, 0.5], false)]),
			record(
				"Door",
				None,
				0.0,
				vec![Component::NavObstacle(Default::default()), collider([1.0, 1.0, 0.2], false)],
			),
		],
		..Default::default()
	};

	let geometry = gather_scene_geometry(&scene, NavGeometrySource::Both, |_| None);
	assert_eq!(geometry.triangles.len(), 12, "only the static, non-trigger floor box; moving bodies, agents, players, obstacles and their children are skipped");
	let xs: Vec<f32> = geometry.vertices.iter().map(|v| v[0]).collect();
	assert!(xs.iter().all(|x| (90.0..=110.0).contains(x)), "floor follows its parent's offset: {xs:?}");
	assert!(gather_scene_geometry(&scene, NavGeometrySource::Meshes, |_| None).is_empty());

	let mut mesh = NavMesh::from_data(&bake(&geometry, &NavSettings::default()).unwrap()).unwrap();
	let p = mesh.closest_point(Vec3::new(100.0, 0.5, 0.0)).expect("walkable top of the floor");
	assert!((p.y - 0.1).abs() < 0.25, "{p:?}");
}

#[test]
fn crowd_agents_walk_around_the_wall_and_avoid_each_other() {
	use mochi_nav::AgentParams;
	let mut mesh = NavMesh::from_data(&baked()).unwrap();
	let params = AgentParams::default();
	let a = mesh.add_agent(Vec3::new(-5.0, 0.0, -5.0), &params).unwrap();
	let b = mesh.add_agent(Vec3::new(-3.0, 0.0, -5.0), &params).unwrap();
	assert!(mesh.set_agent_target(a, Vec3::new(-5.0, 0.0, 5.0)));
	assert!(mesh.set_agent_target(b, Vec3::new(-3.0, 0.0, 5.0)));
	assert!(!mesh.set_agent_target(a, Vec3::new(100.0, 0.0, 100.0)), "off-mesh targets are refused");
	assert!(mesh.set_agent_target(a, Vec3::new(-5.0, 0.0, 5.0)));

	let mut closest = f32::MAX;
	let mut crossed_gap = false;
	for _ in 0..(30 * 60) {
		mesh.update_agents(1.0 / 60.0);
		let (sa, sb) = (mesh.agent_state(a).unwrap(), mesh.agent_state(b).unwrap());
		closest = closest.min((sa.position - sb.position).length());
		crossed_gap |= sa.position.z.abs() < 0.3 && sa.position.x > 5.5;
	}
	let end = mesh.agent_state(a).unwrap();
	assert!((end.position - Vec3::new(-5.0, 0.0, 5.0)).length() < 0.5, "agent arrived: {:?}", end.position);
	assert!(crossed_gap, "the agent went through the gap past the wall");
	assert!(closest > params.radius * 1.5, "agents kept apart, closest {closest}");
	assert!(end.velocity.length() < 0.5);

	mesh.remove_agent(b);
	assert!(mesh.agent_state(b).is_none());
	mesh.clear_agent_target(a);
	assert!(mesh.agent_state(a).unwrap().target.is_none());
}

#[test]
fn obstacles_carve_tiles_at_runtime() {
	use mochi_nav::{Obstacle, ObstacleShape};
	let rebuildable = NavSettings {
		runtime_rebuild: true,
		..NavSettings::default()
	};
	let data = bake(&arena(), &rebuildable).unwrap();
	assert!(data.geometry.is_some());
	let mut mesh = NavMesh::from_data(&data).unwrap();
	assert!(mesh.supports_rebuild());

	let (start, goal) = (Vec3::new(-5.0, 0.0, -5.0), Vec3::new(-5.0, 0.0, 5.0));
	let open = path_length(&mesh.find_path(start, goal).unwrap().points);

	// Plug the gap at x in (6, 10).
	let plug = Obstacle {
		shape: ObstacleShape::Box {
			half_extents: Vec3::new(2.2, 1.0, 0.5),
		},
		position: Vec3::new(8.0, 1.0, 0.0),
		yaw: 0.0,
	};
	let id = mesh.add_obstacle(plug).unwrap();
	assert!(mesh.pending_tile_rebuilds() > 0);
	let mut steps = 0;
	while mesh.pending_tile_rebuilds() > 0 {
		mesh.rebuild_dirty_tiles(2);
		steps += 1;
	}
	assert!(steps >= 1);
	let blocked = mesh.find_path(start, goal).unwrap();
	assert!(blocked.partial, "the only way across is plugged");

	// Rotated 90 degrees the plug no longer spans the gap.
	mesh.move_obstacle(id, Obstacle { yaw: std::f32::consts::FRAC_PI_2, ..plug });
	mesh.rebuild_dirty_tiles(usize::MAX);
	let rotated = mesh.find_path(start, goal).unwrap();
	assert!(!rotated.partial, "a gap opens beside the rotated plug");

	mesh.remove_obstacle(id);
	mesh.rebuild_dirty_tiles(usize::MAX);
	let reopened = mesh.find_path(start, goal).unwrap();
	assert!(!reopened.partial && (path_length(&reopened.points) - open).abs() < 0.5);
	assert_eq!(mesh.obstacle_count(), 0);

	let mut static_mesh = NavMesh::from_data(&baked()).unwrap();
	assert!(!static_mesh.supports_rebuild());
	assert!(static_mesh.add_obstacle(plug).is_none(), "obstacles need a rebuildable navmesh");
}

#[test]
fn links_connect_islands_and_agents_cross_them() {
	use mochi_nav::{AgentParams, NavLink, bake_with_links};
	let mut g = NavGeometry::default();
	g.append([[-6.0, 0.0, -3.0], [0.0, 0.0, -3.0], [0.0, 0.0, 3.0], [-6.0, 0.0, 3.0]], [[0, 2, 1], [0, 3, 2]]);
	// A ledge 1.5 m higher, 1 m away: not walkable without a link.
	g.append([[1.0, 1.5, -3.0], [7.0, 1.5, -3.0], [7.0, 1.5, 3.0], [1.0, 1.5, 3.0]], [[0, 2, 1], [0, 3, 2]]);
	let (start, goal) = (Vec3::new(-4.0, 0.0, 0.0), Vec3::new(5.0, 1.5, 0.0));

	let mut without = NavMesh::from_data(&bake(&g, &NavSettings::default()).unwrap()).unwrap();
	assert!(without.find_path(start, goal).unwrap().partial);

	let jump = NavLink {
		start: [-0.5, 0.0, 0.0],
		end: [1.5, 1.5, 0.0],
		radius: 0.6,
		bidirectional: true,
	};
	let mut mesh = NavMesh::from_data(&bake_with_links(&g, &NavSettings::default(), &[jump]).unwrap()).unwrap();
	assert_eq!(mesh.links().len(), 1);
	let path = mesh.find_path(start, goal).unwrap();
	assert!(!path.partial, "the link joins the two floors: {:?}", path.points);

	let agent = mesh.add_agent(start, &AgentParams::default()).unwrap();
	assert!(mesh.set_agent_target(agent, goal));
	let mut used_link = false;
	for _ in 0..(15 * 60) {
		mesh.update_agents(1.0 / 60.0);
		used_link |= mesh.agent_state(agent).unwrap().on_link;
	}
	let end = mesh.agent_state(agent).unwrap().position;
	assert!(used_link, "the agent traversed the link");
	assert!((end - goal).length() < 0.6, "reached the ledge: {end:?}");
}

#[test]
fn scene_links_and_obstacles_are_found() {
	use mochi_files::mscene::{Component, EntityRecord, MSceneData, NavLinkDesc, NavObstacleShape, Transform};
	use mochi_nav::{gather_scene_links, scene_has_obstacles};

	let record = |parent, translation, rotation, components| EntityRecord {
		name: String::new(),
		parent,
		transform: Transform {
			translation,
			rotation,
			scale: [1.0; 3],
		},
		components,
	};
	let half_turn = [0.0, 1.0, 0.0, 0.0];
	let scene = MSceneData {
		entities: vec![
			record(None, [10.0, 0.0, 0.0], [0.0, 0.0, 0.0, 1.0], vec![]),
			record(
				Some(0),
				[1.0, 0.0, 0.0],
				half_turn,
				vec![Component::NavLink(NavLinkDesc {
					end: [0.0, 2.0, 3.0],
					radius: 0.4,
					bidirectional: false,
				})],
			),
		],
		..Default::default()
	};
	let links = gather_scene_links(&scene);
	assert_eq!(links.len(), 1);
	assert_eq!(links[0].start, [11.0, 0.0, 0.0]);
	let e = links[0].end;
	assert!((e[0] - 11.0).abs() < 1e-4 && (e[1] - 2.0).abs() < 1e-4 && (e[2] + 3.0).abs() < 1e-4, "end follows the rotation: {e:?}");
	assert!(!links[0].bidirectional);
	assert!(!scene_has_obstacles(&scene));

	let mut with_obstacle = scene.clone();
	with_obstacle.entities[0].components.push(Component::NavObstacle(NavObstacleShape::default()));
	assert!(scene_has_obstacles(&with_obstacle));
}

#[test]
fn box_tops_are_walkable() {
	let mut g = NavGeometry::default();
	g.append_box(box_corners([20.0, 0.5, 20.0]).map(|[x, y, z]| [x, y - 0.5, z]));
	let data = bake(&g, &NavSettings::default()).unwrap();
	assert_eq!(data.tiles.len(), (data.tiles_x * data.tiles_z) as usize, "every tile of a box floor has walkable polys");
	let mut mesh = NavMesh::from_data(&data).unwrap();
	let p = mesh.closest_point(Vec3::new(15.0, 0.0, -15.0)).expect("point on the box top");
	assert!(p.y.abs() < 0.3, "snapped to the top face, got {p:?}");
}
