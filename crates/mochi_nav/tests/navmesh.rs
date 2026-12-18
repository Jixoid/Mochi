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
	use mochi_files::document::Document;
	use mochi_files::mnav::NavGeometrySource;
	use mochi_nav::gather_scene_geometry;

	let scene = Document::from_text(
		r#"(entities: [
			(components: {"Transform": (translation: (100.0, 0.0, 0.0))}, children: [
				(components: {"BoxCollider": (half_extents: (10.0, 0.1, 10.0)), "RigidBody": (kind: Static)}),
			]),
			(components: {"BoxCollider": (), "RigidBody": (kind: Dynamic)}, children: [
				(components: {"BoxCollider": ()}),
			]),
			(components: {"BoxCollider": (half_extents: (50.0, 1.0, 50.0), is_trigger: true)}),
			(components: {"NavAgent": (), "BoxCollider": ()}),
			(components: {"CharacterController": ()}, children: [(components: {"BoxCollider": ()})]),
			(components: {"NavObstacle": (), "BoxCollider": ()}),
		])"#,
	)
	.unwrap();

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
fn scene_links_and_obstacles_are_found() {
	use mochi_files::document::Document;
	use mochi_nav::{gather_scene_links, scene_has_obstacles};

	let src = r#"(entities: [
		(components: {"Transform": (translation: (10.0, 0.0, 0.0))}, children: [
			(components: {
				"Transform": (translation: (1.0, 0.0, 0.0), rotation: (0.0, 1.0, 0.0, 0.0)),
				"OffMeshLink": (end: (0.0, 2.0, 3.0), radius: 0.4, bidirectional: false),
			}),
		]),
	])"#;
	let scene = Document::from_text(src).unwrap();
	let links = gather_scene_links(&scene);
	assert_eq!(links.len(), 1);
	assert_eq!(links[0].start, [11.0, 0.0, 0.0]);
	let e = links[0].end;
	assert!((e[0] - 11.0).abs() < 1e-4 && (e[1] - 2.0).abs() < 1e-4 && (e[2] + 3.0).abs() < 1e-4, "end follows the rotation: {e:?}");
	assert!(!links[0].bidirectional);
	assert!(!scene_has_obstacles(&scene));

	let mut with_obstacle = scene.clone();
	with_obstacle.entities[0].set_component("NavObstacle", mochi_reflect::Value::Struct(Vec::new()));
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
