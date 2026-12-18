// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::collections::HashMap;
use mochi_ecs::{Component, Environment, LocalTransform};
use mochi_except::*;
use mochi_files::document::{Document, EntityDocument};
use mochi_files::mmesh::{IndexFormat, MeshFile};
use mochi_files::primitive::MeshSource;
use mochi_files::mnav::{NavGeometrySource, NavLink, NavSettings};
use mochi_math::{Mat4x4, Vec3, Vec4};
use mochi_physics::{BodyKind, BoxCollider, CapsuleCollider, CharacterController, CylinderCollider, RigidBody, SphereCollider};
use mochi_reflect::Reflect;
use crate::{NavAgent, NavObstacle, NavigationSettings, OffMeshLink, NavGeometry, box_corners};


/// An entity of a scene document with its world matrix, and whether it moves at runtime.
struct Placed<'a> {
	entity: &'a EntityDocument,
	world: Mat4x4<f32>,
	moving: bool,
}

fn component<T: Component>(entity: &EntityDocument) -> Option<T> {
	entity.component(T::NAME).and_then(|v| T::from_value(v).ok())
}

/// Whether the entity moves at runtime, so its geometry (and its children's) must stay out of the bake. Obstacles are
/// carved at runtime instead of baked.
fn moves(entity: &EntityDocument) -> bool {
	component::<RigidBody>(entity).is_some_and(|b| b.kind != BodyKind::Static)
		|| entity.has(CharacterController::NAME)
		|| entity.has(NavAgent::NAME)
		|| entity.has(NavObstacle::NAME)
}

fn placed(scene: &Document) -> Vec<Placed<'_>> {
	let flat = scene.flatten();
	let mut out: Vec<Placed> = Vec::with_capacity(flat.len());
	for (parent, entity) in flat {
		let local = component::<LocalTransform>(entity).unwrap_or_default().0.to_mat4();
		let (world, moving) = match parent {
			Some(p) => (out[p].world * local, out[p].moving || moves(entity)),
			None => (local, moves(entity)),
		};
		out.push(Placed { entity, world, moving });
	}
	out
}

/// The navmesh bake settings on the scene's Environment entity, if it has navigation.
pub fn scene_nav_settings(scene: &Document) -> Option<NavSettings> {
	scene
		.flatten()
		.into_iter()
		.filter(|(_, e)| e.has(Environment::NAME))
		.find_map(|(_, e)| component::<NavigationSettings>(e))
		.map(|n| n.0)
}

/// Collects the static walkable geometry of a scene document. `read_asset` returns cooked `.mmesh` bytes by cooked
/// path.
/// Entities instantiated from prefabs are not included.
pub fn gather_scene_geometry(
	scene: &Document,
	source: NavGeometrySource,
	mut read_asset: impl FnMut(&str) -> Option<Vec<u8>>,
) -> NavGeometry {
	let mut geometry = NavGeometry::default();
	let mut meshes: HashMap<String, Option<MeshTris>> = HashMap::new();
	let (use_meshes, use_colliders) = match source {
		NavGeometrySource::Meshes => (true, false),
		NavGeometrySource::Colliders => (false, true),
		NavGeometrySource::Both => (true, true),
	};

	for p in placed(scene).into_iter().filter(|p| !p.moving) {
		let m = p.world;
		if use_meshes && let Some(mesh) = model_mesh(p.entity) {
			let tris = meshes.entry(format!("{mesh:?}")).or_insert_with(|| match mesh.path() {
				Some(path) => {
					let path = mochi_files::asset_path::cooked_path(path);
					load_mesh(&path, &read_asset(&path)?)
				}
				None => mesh.shape_geometry().map(|data| MeshTris {
					vertices: data.positions.iter().map(|p| p.pos).collect(),
					triangles: data.indices.as_chunks::<3>().0.to_vec(),
				}),
			});
			if let Some(t) = tris {
				geometry.append(t.vertices.iter().map(|&v| transform(&m, v)), t.triangles.iter().copied());
			}
		}
		if use_colliders {
			let boxes = [
				component::<BoxCollider>(p.entity).filter(|c| !c.is_trigger).map(|c| (c.center, c.half_extents)),
				component::<SphereCollider>(p.entity).filter(|c| !c.is_trigger).map(|c| (c.center, Vec3::new(c.radius, c.radius, c.radius))),
				component::<CapsuleCollider>(p.entity)
					.filter(|c| !c.is_trigger)
					.map(|c| (c.center, Vec3::new(c.radius, c.height * 0.5 + c.radius, c.radius))),
				component::<CylinderCollider>(p.entity)
					.filter(|c| !c.is_trigger)
					.map(|c| (c.center, Vec3::new(c.radius, c.height * 0.5, c.radius))),
			];
			for (center, half) in boxes.into_iter().flatten() {
				geometry.append_box(box_corners([half.x, half.y, half.z]).map(|v| transform(&m, [v[0] + center.x, v[1] + center.y, v[2] + center.z])));
			}
		}
	}
	geometry
}

/// Off-mesh links of a scene document, in world space.
pub fn gather_scene_links(scene: &Document) -> Vec<NavLink> {
	placed(scene)
		.into_iter()
		.filter_map(|p| {
			let link = component::<OffMeshLink>(p.entity)?;
			Some(NavLink {
				start: transform(&p.world, [0.0; 3]),
				end: transform(&p.world, [link.end.x, link.end.y, link.end.z]),
				radius: link.radius,
				bidirectional: link.bidirectional,
			})
		})
		.collect()
}

/// Whether the scene has `NavObstacle`s, which need a rebuildable navmesh.
pub fn scene_has_obstacles(scene: &Document) -> bool {
	scene.flatten().iter().any(|(_, e)| e.has(NavObstacle::NAME))
}

fn transform(m: &Mat4x4<f32>, p: [f32; 3]) -> [f32; 3] {
	let v = *m * Vec4::new(p[0], p[1], p[2], 1.0);
	[v.x, v.y, v.z]
}

struct MeshTris {
	vertices: Vec<[f32; 3]>,
	triangles: Vec<[u32; 3]>,
}

/// The mesh a document entity's `Model` draws.
fn model_mesh(entity: &EntityDocument) -> Option<MeshSource> {
	let value = entity.component("Model")?.field("mesh")?;
	let mut mesh = MeshSource::default();
	mesh.apply(value).ok()?;
	Some(mesh)
}

/// Non-skinned submesh triangles of a cooked mesh, in model space.
fn load_mesh(path: &str, bytes: &[u8]) -> Option<MeshTris> {
	let reader = match MeshFile::load(bytes) {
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
