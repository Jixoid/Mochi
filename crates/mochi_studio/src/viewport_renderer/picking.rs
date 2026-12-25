// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın
use mochi::ecs::{Children, World, WorldTransform};
use mochi::animation::{AnimationPlayer, Pose};
use mochi::math::Mat4x4;
use mochi::rendering::{DebugDraw, MeshRenderer, Sprite, SpriteTexture, TilemapState};

use super::*;


/// How large the icon of a light or a camera is to the pointer.
const ICON_RADIUS: f32 = 0.45;

/// Whether an image covers what is behind it at a place, in parts of its width and height.
type IsSolid<'a> = &'a mut dyn FnMut(&str, [f32; 2]) -> bool;

struct Hit {
	root: usize,
	/// False on the clear parts of a sprite, such as mist: what is behind it is picked first.
	solid: bool,
	distance: f32,
	/// Layer and order of a sprite: they say what covers what.
	sprite: Option<(i32, i32)>,
}

/// The entities of `roots` under the ray, by what is seen first. An entity counts with everything below it.
pub(super) fn pick(world: &World, roots: &[Entity], origin: Vec3<f32>, dir: Vec3<f32>, is_solid: IsSolid<'_>) -> Vec<usize> {
	let mut hits: Vec<Hit> = Vec::new();
	for (root, &entity) in roots.iter().enumerate() {
		let mut best: Option<Hit> = None;
		let mut open = vec![entity];
		while let Some(e) = open.pop() {
			if let Ok(children) = world.get::<&Children>(e) {
				open.extend(children.as_slice());
			}
			if let Some((distance, sprite, solid)) = hit(world, e, origin, dir, is_solid)
				&& best.as_ref().is_none_or(|b| distance < b.distance)
			{
				best = Some(Hit { root, solid, distance, sprite });
			}
		}
		hits.extend(best);
	}
	hits.sort_by(|a, b| a.distance.total_cmp(&b.distance));
	// Among sprites the layer decides, so the topmost one takes the place of the nearest.
	let mut sprites: Vec<usize> = (0..hits.len()).filter(|&i| hits[i].sprite.is_some()).collect();
	let places = sprites.clone();
	sprites.sort_by_key(|&i| std::cmp::Reverse(hits[i].sprite));
	let mut order: Vec<usize> = hits.iter().map(|h| h.root).collect();
	for (place, from) in places.into_iter().zip(sprites) {
		order[place] = hits[from].root;
	}
	let solid = |root: &usize| !hits.iter().any(|h| h.root == *root && !h.solid);
	order.sort_by_key(|root| !solid(root));
	order
}

type Found = (f32, Option<(i32, i32)>, bool);

fn hit(world: &World, entity: Entity, origin: Vec3<f32>, dir: Vec3<f32>, is_solid: IsSolid<'_>) -> Option<Found> {
	let entry = world.entity(entity).ok()?;
	let pose = entry.get::<&WorldTransform>()?;
	if let Some(sprite) = entry.get::<&Sprite>().filter(|s| s.visible) {
		let inverse = pose.matrix().inverse();
		let (from, along) = (apply(&inverse, origin, 1.0), apply(&inverse, dir, 0.0));
		let t = -from.z / along.z;
		let at = from + along * t;
		let mut solid = true;
		let inside = match entry.get::<&TilemapState>() {
			Some(map) => map.cell_at(&sprite, at).is_some_and(|(x, y)| map.tile(x, y).is_some()),
			None => {
				let (min, max) = sprite_rect(&sprite, entry.get::<&SpriteTexture>().as_deref());
				let [x, y, w, h] = sprite.region;
				if !sprite.texture.is_empty() && [x, y, w, h] == [0.0; 4] {
					let part = |v: f32, a: f32, b: f32, flip: bool| if flip { (b - v) / (b - a) } else { (v - a) / (b - a) };
					solid = is_solid(&sprite.texture, [part(at.x, min.x, max.x, sprite.flip_x), part(at.y, min.y, max.y, !sprite.flip_y)]);
				}
				(min.x..=max.x).contains(&at.x) && (min.y..=max.y).contains(&at.y)
			}
		};
		return (inside && t.is_finite() && t >= 0.0).then_some((t, Some((sprite.layer, sprite.order)), solid));
	}
	if entry.has::<MeshRenderer>() {
		let inverse = pose.matrix().inverse();
		let (min, max) = local_bounds(entry)?;
		let t = ray_box(apply(&inverse, origin, 1.0), apply(&inverse, dir, 0.0), min, max)?;
		return Some((t, None, true));
	}
	let icon = entry.has::<Camera>()
		|| entry.has::<mochi::rendering::PointLight>()
		|| entry.has::<mochi::rendering::SpotLight>()
		|| entry.has::<mochi::rendering::DirectionalLight>()
		|| entry.has::<ParticleEmitter>()
		|| entry.has::<mochi::rendering::FogVolume>()
		|| entry.has::<mochi::rendering::VoxelGiVolume>();
	if !icon {
		return None;
	}
	let r = Vec3::new(ICON_RADIUS, ICON_RADIUS, ICON_RADIUS);
	let at = pose.translation();
	ray_box(origin, dir, at - r, at + r).map(|t| (t, None, true))
}

/// The opaque parts of the images that were clicked.
#[derive(Default)]
pub(super) struct Masks(HashMap<PathBuf, Option<image::GrayImage>>);

impl Masks {
	pub(super) fn is_solid(&mut self, root: &Path, file: &str, [u, v]: [f32; 2]) -> bool {
		let path = root.join(file);
		let mask = self.0.entry(path).or_insert_with_key(|path| {
			let image = image::open(path).ok()?.into_rgba8();
			Some(image::GrayImage::from_fn(image.width(), image.height(), |x, y| image::Luma([image.get_pixel(x, y)[3]])))
		});
		let Some(mask) = mask else { return true };
		let at = |part: f32, size: u32| ((part * size as f32) as u32).min(size.saturating_sub(1));
		mask.get_pixel(at(u, mask.width()), at(v, mask.height()))[0] > 128
	}
}

pub(crate) fn apply(m: &Mat4x4<f32>, v: Vec3<f32>, w: f32) -> Vec3<f32> {
	let axis = |i: usize| m.rows[i].x * v.x + m.rows[i].y * v.y + m.rows[i].z * v.z + m.rows[i].w * w;
	Vec3::new(axis(0), axis(1), axis(2))
}

fn sprite_rect(sprite: &Sprite, texture: Option<&SpriteTexture>) -> (Vec3<f32>, Vec3<f32>) {
	let [w, h] = sprite.shown_size(texture);
	let min = Vec3::new(-sprite.pivot[0] * w, -sprite.pivot[1] * h, 0.0);
	(min, min + Vec3::new(w, h, 0.0))
}

fn ray_box(origin: Vec3<f32>, dir: Vec3<f32>, min: Vec3<f32>, max: Vec3<f32>) -> Option<f32> {
	let (mut near, mut far) = (0.0f32, f32::INFINITY);
	for (o, d, lo, hi) in [(origin.x, dir.x, min.x, max.x), (origin.y, dir.y, min.y, max.y), (origin.z, dir.z, min.z, max.z)] {
		let (a, b) = ((lo - o) / d, (hi - o) / d);
		if d.abs() < 1e-9 {
			if o < lo || o > hi {
				return None;
			}
			continue;
		}
		near = near.max(a.min(b));
		far = far.min(a.max(b));
	}
	(near <= far).then_some(near)
}

/// The room that the joints take, and some for the skin around them: the mesh itself may be of another size.
fn joint_bounds(player: &AnimationPlayer) -> Option<(Vec3<f32>, Vec3<f32>)> {
	let skin = player.rig.skins.get(player.skin_index)?;
	let mut joints = Vec::new();
	let bind = Pose::bind(&player.rig);
	let pose = if player.pose().is_empty() { &bind } else { player.pose() };
	pose.compute_globals(&player.rig, &mut joints);
	let mut points = skin.joint_node_indices.iter().map(|&i| apply(&joints[i], Vec3::ZERO, 1.0));
	let first = points.next()?;
	let (min, max) = points.fold((first, first), |(a, b), p| {
		(Vec3::new(a.x.min(p.x), a.y.min(p.y), a.z.min(p.z)), Vec3::new(b.x.max(p.x), b.y.max(p.y), b.z.max(p.z)))
	});
	let around = (max - min).length() * 0.08;
	let around = Vec3::new(around, around, around);
	Some((min - around, max + around))
}

/// What a mesh, sprite or tilemap covers, in its own space.
pub(crate) fn local_bounds(entry: mochi::ecs::hecs::EntityRef<'_>) -> Option<(Vec3<f32>, Vec3<f32>)> {
	if let Some(sprite) = entry.get::<&Sprite>() {
		match entry.get::<&TilemapState>() {
			Some(map) => {
				let (columns, rows) = map.size();
				let corners = map.cell_center(&sprite, 0, 0).zip(map.cell_center(&sprite, columns as i32, rows as i32));
				let half = map.cell_center(&sprite, 1, 1).zip(map.cell_center(&sprite, 0, 0)).map(|(b, a)| (b - a) * 0.5);
				corners.zip(half).map(|((a, b), h)| (a - h, b - h))
			}
			None => Some(sprite_rect(&sprite, entry.get::<&SpriteTexture>().as_deref())),
		}
	} else {
		let posed = entry.get::<&AnimationPlayer>().and_then(|p| joint_bounds(&p));
		posed.or_else(|| entry.get::<&MeshRenderer>().map(|m| (m.mesh.aabb().min, m.mesh.aabb().max)))
	}
}

/// A frame around each selected mesh, sprite and tilemap.
pub(super) fn outline_selection(world: &World, selected: &[Entity], debug: &mut DebugDraw) {
	const COLOR: [f32; 4] = [1.0, 0.62, 0.18, 0.95];
	for &entity in selected {
		let Ok(entry) = world.entity(entity) else { continue };
		let Some(pose) = entry.get::<&WorldTransform>() else { continue };
		let bounds = local_bounds(entry);
		let Some((a, b)) = bounds else { continue };
		let corner = |i: usize| {
			let pick = |bit: usize, a: f32, b: f32| if i >> bit & 1 == 0 { a } else { b };
			apply(&pose.matrix(), Vec3::new(pick(0, a.x, b.x), pick(1, a.y, b.y), pick(2, a.z, b.z)), 1.0)
		};
		for i in 0..8usize {
			for bit in 0..3 {
				if i >> bit & 1 == 0 {
					debug.line(corner(i), corner(i | 1 << bit), COLOR);
				}
			}
		}
	}
}
