// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::collections::HashMap;
use mochi_except::*;
use mochi_files::masset::{IndexFormat, MAssetReader};
use mochi_files::mnav::{NavGeometrySource, NavLink};
use mochi_files::mscene::{BodyType, ColliderShape, Component, MSceneData};
use mochi_math::{Mat4x4, Quat, Transform, Vec3, Vec4};
use crate::{NavGeometry, box_corners};


/// Collects the static walkable geometry of a cooked scene. `read_asset` returns cooked `.masset` bytes by path.
pub fn gather_scene_geometry(
	scene: &MSceneData,
	source: NavGeometrySource,
	mut read_asset: impl FnMut(&str) -> Option<Vec<u8>>,
) -> NavGeometry {
	let mut geometry = NavGeometry::default();
	let mut world = vec![None; scene.entities.len()];
	let mut meshes: HashMap<u32, Option<MeshTris>> = HashMap::new();
	let (use_meshes, use_colliders) = match source {
		NavGeometrySource::Meshes => (true, false),
		NavGeometrySource::Colliders => (false, true),
		NavGeometrySource::Both => (true, true),
	};

	let mut moving = vec![None; scene.entities.len()];
	for (i, record) in scene.entities.iter().enumerate() {
		if is_moving(scene, i, &mut moving, 0) {
			continue;
		}
		let m = world_matrix(scene, i, &mut world, 0);
		for comp in &record.components {
			match comp {
				Component::MeshRenderer { asset_id, .. } if use_meshes => {
					let tris = meshes.entry(*asset_id).or_insert_with(|| {
						let path = scene.assets.get(*asset_id as usize)?;
						let bytes = read_asset(path)?;
						load_mesh(path, &bytes)
					});
					if let Some(t) = tris {
						geometry.append(t.vertices.iter().map(|&p| transform(&m, p)), t.triangles.iter().copied());
					}
				}
				Component::Collider {
					shape, is_trigger: false, ..
				} if use_colliders => {
					let half = match *shape {
						ColliderShape::Box { half_extents } => half_extents,
						ColliderShape::Sphere { radius } => [radius; 3],
						ColliderShape::Capsule { radius, height } => [radius, height * 0.5 + radius, radius],
					};
					geometry.append_box(box_corners(half).map(|p| transform(&m, p)));
				}
				_ => {}
			}
		}
	}
	geometry
}

/// Off-mesh links of a cooked scene, in world space.
pub fn gather_scene_links(scene: &MSceneData) -> Vec<NavLink> {
	let mut world = vec![None; scene.entities.len()];
	let mut links = Vec::new();
	for (i, record) in scene.entities.iter().enumerate() {
		for comp in &record.components {
			if let Component::NavLink(link) = comp {
				let m = world_matrix(scene, i, &mut world, 0);
				links.push(NavLink {
					start: transform(&m, [0.0; 3]),
					end: transform(&m, link.end),
					radius: link.radius,
					bidirectional: link.bidirectional,
				});
			}
		}
	}
	links
}

/// Whether the scene has `NavObstacle`s, which need a rebuildable navmesh.
pub fn scene_has_obstacles(scene: &MSceneData) -> bool {
	scene
		.entities
		.iter()
		.flat_map(|e| &e.components)
		.any(|c| matches!(c, Component::NavObstacle(_)))
}

/// Whether the entity moves at runtime, so its geometry must stay out of the bake. Applies to the whole subtree:
/// the mesh child of a dynamic body or an agent moves with it. Obstacles are carved at runtime instead of baked.
fn is_moving(scene: &MSceneData, i: usize, cache: &mut [Option<bool>], depth: usize) -> bool {
	if let Some(m) = cache[i] {
		return m;
	}
	let record = &scene.entities[i];
	let moving = record.components.iter().any(moves_entity)
		|| match record.parent {
			Some(p) if (p as usize) < scene.entities.len() && depth < scene.entities.len() => is_moving(scene, p as usize, cache, depth + 1),
			_ => false,
		};
	cache[i] = Some(moving);
	moving
}

fn moves_entity(c: &Component) -> bool {
	match c {
		Component::RigidBody { body_type, .. } => *body_type != BodyType::Static,
		Component::CharacterController(_) | Component::NavAgent(_) | Component::NavObstacle(_) => true,
		_ => false,
	}
}

fn world_matrix(scene: &MSceneData, i: usize, cache: &mut [Option<Mat4x4<f32>>], depth: usize) -> Mat4x4<f32> {
	if let Some(m) = cache[i] {
		return m;
	}
	let t = &scene.entities[i].transform;
	let local = Transform::new(
		Vec3::new(t.translation[0], t.translation[1], t.translation[2]),
		Quat::new(t.rotation[0], t.rotation[1], t.rotation[2], t.rotation[3]),
		Vec3::new(t.scale[0], t.scale[1], t.scale[2]),
	)
	.to_mat4();
	let m = match scene.entities[i].parent {
		Some(p) if (p as usize) < scene.entities.len() && depth < scene.entities.len() => {
			world_matrix(scene, p as usize, cache, depth + 1) * local
		}
		_ => local,
	};
	cache[i] = Some(m);
	m
}

fn transform(m: &Mat4x4<f32>, p: [f32; 3]) -> [f32; 3] {
	let v = *m * Vec4::new(p[0], p[1], p[2], 1.0);
	[v.x, v.y, v.z]
}

struct MeshTris {
	vertices: Vec<[f32; 3]>,
	triangles: Vec<[u32; 3]>,
}

/// Non-skinned submesh triangles of a cooked asset, in model space.
fn load_mesh(path: &str, bytes: &[u8]) -> Option<MeshTris> {
	let reader = match MAssetReader::load(bytes) {
		Ok(r) => r,
		Err(e) => {
			mochi_warn!("Navmesh bake: cannot read '{path}': {e:?}");
			return None;
		}
	};
	let mut out = MeshTris {
		vertices: Vec::new(),
		triangles: Vec::new(),
	};
	for sub in reader.meta().submeshes.iter().filter(|s| s.skin.is_none()) {
		let base = out.vertices.len() as u32;
		let f = |b: &[u8]| f32::from_le_bytes([b[0], b[1], b[2], b[3]]);
		out.vertices.extend(
			reader
				.blob(sub.positions)
				.as_chunks::<12>()
				.0
				.iter()
				.take(sub.vertex_count as usize)
				.map(|c| [f(&c[0..4]), f(&c[4..8]), f(&c[8..12])]),
		);
		let indices: Vec<u32> = match sub.index_format {
			IndexFormat::U16 => reader.blob(sub.indices).as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c) as u32).collect(),
			IndexFormat::U32 => reader.blob(sub.indices).as_chunks::<4>().0.iter().map(|c| u32::from_le_bytes(*c)).collect(),
		};
		out.triangles.extend(
			indices
				.as_chunks::<3>()
				.0
				.iter()
				.filter(|t| t.iter().all(|&i| i < sub.vertex_count))
				.map(|t| t.map(|i| i + base)),
		);
	}
	Some(out)
}
