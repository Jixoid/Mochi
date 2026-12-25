// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use mochi::math::{Quat, Vec3};
use mochi::rendering::{DebugDraw, DebugIconKind};
use mochi::rendering::{Camera, DirectionalLight, FogVolume, FogVolumeShape, ParticleEmitter, PointLight, SpotLight, VoxelGiVolume};
use mochi::physics::{BoxCollider, CapsuleCollider, CharacterController, CylinderCollider, SphereCollider};
use mochi::ecs::{Entity, WorldTransform, Scene, LocalTransform};


#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct ViewportOverlayOptions {
	pub show_grid: bool,
	pub show_gizmos: bool,
	pub show_colliders: bool,
	pub show_navmesh: bool,
}

impl Default for ViewportOverlayOptions {
	fn default() -> Self {
		Self {
			show_grid: true,
			show_gizmos: true,
			show_colliders: false,
			show_navmesh: true,
		}
	}
}


/// Keeps the icons of lights and cameras at one size on the screen.
#[derive(Clone, Copy, Debug)]
pub(crate) struct IconView {
	pub eye: Vec3<f32>,
	/// The part of the view's height that an icon takes, at a distance of 1 or, in the 2D view, at any.
	pub scale: f32,
	pub flat: bool,
}

impl IconView {
	fn size_at(&self, at: Vec3<f32>) -> f32 {
		let size = if self.flat { self.scale } else { (at - self.eye).length() * self.scale };
		size.min(0.95)
	}
}

pub(crate) fn populate_scene_overlays(scene: &Scene, selected_entities: &[Entity], options: ViewportOverlayOptions, view: IconView, debug: &mut DebugDraw) {
	let icon_size = |at: Vec3<f32>, selected: bool| view.size_at(at) * if selected { 1.2 } else { 1.0 };
	debug.draw_grid = options.show_grid;

	let is_selected = |e: Entity| selected_entities.contains(&e);

	if options.show_navmesh
		&& let Some(nav) = scene.resource::<mochi::nav::Navigation>().and_then(|n| n.navmesh())
	{
		let lift = mochi::math::Vec3::new(0.0, 0.04, 0.0);
		for [a, b] in nav.edges() {
			debug.line(a + lift, b + lift, [0.2, 0.85, 0.95, 0.9]);
		}
	}

	if options.show_gizmos {
		let orange = |sel: bool| [1.0, 0.55, 0.15, if sel { 0.95 } else { 0.5 }];
		for (entity, (tf, obstacle)) in scene.world().query::<(&LocalTransform, &mochi::nav::NavObstacle)>().iter() {
			let color = orange(is_selected(entity));
			match obstacle.shape {
				mochi::nav::ObstacleShape::Box { half_extents } => debug.wire_box(tf.translation, half_extents, tf.rotation, color),
				mochi::nav::ObstacleShape::Cylinder { radius, height } => {
					debug.wire_cylinder(tf.translation, radius, height, mochi::math::Quat::IDENTITY, color)
				}
			}
		}
		for (entity, (tf, link)) in scene.world().query::<(&LocalTransform, &mochi::nav::OffMeshLink)>().iter() {
			let color = [1.0, 0.9, 0.2, if is_selected(entity) { 1.0 } else { 0.6 }];
			let end = tf.transform_point(link.end);
			let to = end - tf.translation;
			if to.length() > 1e-3 {
				debug.arrow(tf.translation, to.normalize(), to.length(), 0.3, color);
				if link.bidirectional {
					debug.arrow(end, -to.normalize(), to.length(), 0.3, color);
				}
			}
			debug.wire_sphere(tf.translation, link.radius, color);
			debug.wire_sphere(end, link.radius, color);
		}
		for (entity, (tf, agent)) in scene.world().query::<(&LocalTransform, &mochi::nav::NavAgent)>().iter() {
			let alpha = if is_selected(entity) { 0.95 } else { 0.45 };
			let center = tf.translation + mochi::math::Vec3::new(0.0, agent.height * 0.5, 0.0);
			debug.wire_cylinder(
				center,
				agent.radius,
				agent.height,
				mochi::math::Quat::IDENTITY,
				[0.25, 0.9, 0.6, alpha],
			);
		}
	}


	if options.show_gizmos {
		// Cameras
		for (entity, (tf, cam)) in scene.world().query::<(&LocalTransform, &Camera)>().iter() {
			let sel = is_selected(entity);
			let color = if sel { [0.80, 0.62, 1.0, 1.0] } else { [0.73, 0.53, 0.98, 0.85] };
			debug.billboard(tf.translation, icon_size(tf.translation, sel), color, DebugIconKind::Camera);

			let mut preview_cam = *cam;
			preview_cam.far = if sel { cam.far.min(24.0) } else { cam.far.min(3.2) };
			let vp = preview_cam.projection_matrix(16.0 / 9.0) * preview_cam.view_matrix(&tf.0);
			let inv_vp = vp.inverse();
			let frustum_col = if sel { [0.80, 0.62, 1.0, 0.95] } else { [0.73, 0.53, 0.98, 0.32] };
			debug.wire_frustum(inv_vp, frustum_col);
		}

		// Directional Lights
		for (entity, (tf, light)) in scene.world().query::<(&LocalTransform, &DirectionalLight)>().iter() {
			let sel = is_selected(entity);
			let tint = light_tint(light.color, if sel { 1.0 } else { 0.9 });
			debug.billboard(tf.translation, icon_size(tf.translation, sel), tint, DebugIconKind::DirectionalLight);

			let dir = tf.rotation * light.direction;
			let ray_col = light_tint(light.color, if sel { 0.95 } else { 0.45 });
			debug.arrow(tf.translation, dir, 2.2, 0.35, ray_col);

			if sel {
				let (u, v) = ortho_basis(dir);
				for offset in [u * 0.6, -u * 0.6, v * 0.6, -v * 0.6] {
					debug.arrow(tf.translation + offset, dir, 1.8, 0.25, light_tint(light.color, 0.65));
				}
			}
		}

		// Point Lights
		for (entity, (tf, light)) in scene.world().query::<(&LocalTransform, &PointLight)>().iter() {
			let sel = is_selected(entity);
			let tint = light_tint(light.color, if sel { 1.0 } else { 0.9 });
			debug.billboard(tf.translation, icon_size(tf.translation, sel), tint, DebugIconKind::PointLight);

			if sel {
				debug.wire_sphere(tf.translation, light.radius, light_tint(light.color, 0.80));
			}
		}

		// Spot Lights
		for (entity, (tf, light)) in scene.world().query::<(&LocalTransform, &SpotLight)>().iter() {
			let sel = is_selected(entity);
			let tint = light_tint(light.color, if sel { 1.0 } else { 0.9 });
			debug.billboard(tf.translation, icon_size(tf.translation, sel), tint, DebugIconKind::SpotLight);

			let dir = tf.rotation * Vec3::new(0.0, 0.0, -1.0);
			if sel {
				let len = light.radius.min(30.0);
				debug.wire_cone(
					tf.translation,
					dir,
					len,
					light.inner_cone_angle_deg * 0.5,
					20,
					light_tint(light.color, 0.92),
				);
				debug.wire_cone(
					tf.translation,
					dir,
					len,
					light.outer_cone_angle_deg * 0.5,
					24,
					light_tint(light.color, 0.45),
				);
			} else {
				debug.ray(tf.translation, dir, 1.5, light_tint(light.color, 0.40));
			}
		}
	}

	if options.show_gizmos {
		// Particle Emitters (icon + emission cone along local +Y and spawn disc when selected)
		for (entity, (emitter, global)) in scene.world().query::<(&ParticleEmitter, &WorldTransform)>().iter() {
			let sel = is_selected(entity);
			let origin = global.translation();
			let color = if sel { [1.0, 0.62, 0.28, 1.0] } else { [0.98, 0.56, 0.24, 0.85] };
			debug.billboard(origin, icon_size(origin, sel), color, DebugIconKind::ParticleEmitter);

			if sel {
				let m = global.matrix();
				let axis = |j: usize| {
					let v = Vec3::new(m.rows[0][j], m.rows[1][j], m.rows[2][j]);
					let len = (v.x * v.x + v.y * v.y + v.z * v.z).sqrt();
					if len > 1e-6 { v / len } else { Vec3::new(0.0, 1.0, 0.0) }
				};
				let (x_axis, up, z_axis) = (axis(0), axis(1), axis(2));
				let s = &emitter.settings;
				let reach = (s.speed[0].max(s.speed[1]) * s.lifetime[0].max(s.lifetime[1]) * 0.5).clamp(0.5, 6.0);
				let half_angle = s.spread_angle_deg.clamp(0.5, 89.0);
				debug.wire_cone(origin, up, reach, half_angle, 20, [1.0, 0.62, 0.28, 0.75]);
				if s.emit_radius > 1e-3 {
					debug.wire_circle(origin, x_axis, z_axis, s.emit_radius, 32, [1.0, 0.62, 0.28, 0.9]);
				}
			}
		}
	}

	if options.show_gizmos {
		for (entity, (volume, global)) in scene.world().query::<(&FogVolume, &WorldTransform)>().iter() {
			let sel = is_selected(entity);
			let origin = global.translation();
			let color = if sel { [0.80, 0.88, 0.95, 1.0] } else { [0.66, 0.75, 0.83, 0.85] };
			debug.billboard(origin, icon_size(origin, sel), color, DebugIconKind::FogVolume);
			if sel {
				let m = global.matrix();
				let axis = |j: usize, size: f32| Vec3::new(m.rows[0][j], m.rows[1][j], m.rows[2][j]) * (size * 0.5);
				let axes = [axis(0, volume.size.x), axis(1, volume.size.y), axis(2, volume.size.z)];
				let line = [0.80, 0.88, 0.95, 0.8];
				match volume.shape {
					FogVolumeShape::Box => wire_axes_box(debug, origin, axes, line),
					FogVolumeShape::Ellipsoid => {
						for (a, b) in [(0, 1), (0, 2), (1, 2)] {
							debug.wire_circle(origin, axes[a], axes[b], 1.0, 32, line);
						}
					}
				}
			}
		}
	}

	if options.show_gizmos {
		for (entity, (volume, global)) in scene.world().query::<(&VoxelGiVolume, &WorldTransform)>().iter() {
			let sel = is_selected(entity);
			let origin = global.translation();
			let color = if sel { [0.70, 0.95, 0.62, 1.0] } else { [0.56, 0.80, 0.50, 0.85] };
			debug.billboard(origin, icon_size(origin, sel), color, DebugIconKind::VoxelGiVolume);
			if sel {
				// The cells do not turn with the entity.
				let m = global.matrix();
				let half = |j: usize, size: f32| Vec3::new(m.rows[0][j], m.rows[1][j], m.rows[2][j]).length() * size.abs() * 0.5;
				let (x, y, z) = (half(0, volume.size.x), half(1, volume.size.y), half(2, volume.size.z));
				let axes = [Vec3::new(x, 0.0, 0.0), Vec3::new(0.0, y, 0.0), Vec3::new(0.0, 0.0, z)];
				wire_axes_box(debug, origin, axes, [0.70, 0.95, 0.62, 0.8]);
			}
		}
	}

	// Character Controllers
	for (entity, (gt, cc)) in scene.world().query::<(&WorldTransform, &CharacterController)>().iter() {
		let sel = is_selected(entity);
		if !options.show_colliders && !sel {
			continue;
		}
		let color = if sel { [0.35, 0.78, 1.0, 0.95] } else { [0.35, 0.72, 1.0, 0.45] };
		let center = gt.translation();
		let radius = cc.radius.max(0.01);
		debug.wire_capsule(center, radius, (cc.height - 2.0 * radius).max(0.0), Quat::IDENTITY, color);
		// Step height marker at the capsule's feet
		let feet = center - Vec3::new(0.0, cc.height * 0.5, 0.0);
		if cc.step_height > 0.0 {
			debug.wire_circle(
				feet + Vec3::new(0.0, cc.step_height, 0.0),
				Vec3::new(1.0, 0.0, 0.0),
				Vec3::new(0.0, 0.0, 1.0),
				radius,
				24,
				[color[0], color[1], color[2], color[3] * 0.6],
			);
		}
	}

	// Physics colliders, drawn as simulated: at the entity's world pose, unscaled
	let collider_color = |entity| {
		let sel = is_selected(entity);
		(options.show_colliders || sel).then_some(if sel { [0.32, 0.88, 0.48, 0.95] } else { [0.32, 0.82, 0.45, 0.42] })
	};
	let placed = |entity, center: Vec3<f32>| {
		let pose = mochi::ecs::world_pose(scene.world(), entity);
		(pose.translation + pose.rotation * center, normalize_quat(pose.rotation))
	};
	for (entity, c) in scene.world().query::<&BoxCollider>().iter() {
		if let Some(color) = collider_color(entity) {
			let (at, rot) = placed(entity, c.center);
			debug.wire_box(at, c.half_extents, rot, color);
		}
	}
	for (entity, c) in scene.world().query::<&SphereCollider>().iter() {
		if let Some(color) = collider_color(entity) {
			debug.wire_sphere(placed(entity, c.center).0, c.radius, color);
		}
	}
	for (entity, c) in scene.world().query::<&CapsuleCollider>().iter() {
		if let Some(color) = collider_color(entity) {
			let (at, rot) = placed(entity, c.center);
			debug.wire_capsule(at, c.radius, c.height, rot, color);
		}
	}
	for (entity, c) in scene.world().query::<&CylinderCollider>().iter() {
		if let Some(color) = collider_color(entity) {
			let (at, rot) = placed(entity, c.center);
			debug.wire_cylinder(at, c.radius, c.height, rot, color);
		}
	}
}


/// Lines on the XY plane for the 2D view, at a spacing of 1, 10, ... that keeps them apart on the screen.
pub(crate) fn flat_grid(target: [f32; 3], view_height: f32, (width, height): (u32, u32), debug: &mut DebugDraw) {
	let per_pixel = view_height / height.max(1) as f32;
	let mut step = 1.0f32;
	while step / per_pixel < 9.0 {
		step *= 10.0;
	}
	let half = [view_height * 0.5 * width as f32 / height.max(1) as f32, view_height * 0.5];
	for axis in 0..2 {
		let (from, to) = (target[axis] - half[axis], target[axis] + half[axis]);
		let (across, side) = (target[1 - axis], half[1 - axis]);
		for i in (from / step).ceil() as i64..=(to / step).floor() as i64 {
			let at = i as f32 * step;
			let color = match (i, axis) {
				(0, 0) => [0.45, 0.80, 0.40, 0.8],
				(0, _) => [0.88, 0.32, 0.34, 0.8],
				_ if i % 10 == 0 => [0.48, 0.52, 0.60, 0.42],
				_ => [0.32, 0.35, 0.42, 0.22],
			};
			let point = |other: f32| if axis == 0 { Vec3::new(at, other, 0.0) } else { Vec3::new(other, at, 0.0) };
			debug.line(point(across - side), point(across + side), color);
		}
	}
}


/// The edges of the box that reaches `axes` far from `center` to both sides.
fn wire_axes_box(debug: &mut DebugDraw, center: Vec3<f32>, axes: [Vec3<f32>; 3], color: [f32; 4]) {
	for along in 0..3 {
		let (u, v) = (axes[(along + 1) % 3], axes[(along + 2) % 3]);
		for edge in [u + v, u - v, -u + v, -u - v] {
			debug.line(center + edge - axes[along], center + edge + axes[along], color);
		}
	}
}

fn light_tint(c: Vec3<f32>, alpha: f32) -> [f32; 4] {
	let max_c = c.x.max(c.y).max(c.z).max(0.001);
	let scale = if max_c > 1.0 { 1.0 / max_c } else { 1.0 };
	[
		(c.x * scale).clamp(0.15, 1.0),
		(c.y * scale).clamp(0.15, 1.0),
		(c.z * scale).clamp(0.15, 1.0),
		alpha,
	]
}

fn ortho_basis(dir: Vec3<f32>) -> (Vec3<f32>, Vec3<f32>) {
	let len_sq = dir.x * dir.x + dir.y * dir.y + dir.z * dir.z;
	let d = if len_sq > 1e-8 {
		dir / len_sq.sqrt()
	} else {
		Vec3::new(0.0, -1.0, 0.0)
	};
	let up = if d.y.abs() < 0.99 {
		Vec3::new(0.0, 1.0, 0.0)
	} else {
		Vec3::new(1.0, 0.0, 0.0)
	};
	let u = d.cross(&up);
	let u_len = (u.x * u.x + u.y * u.y + u.z * u.z).sqrt().max(1e-6);
	let u = u / u_len;
	let v = d.cross(&u);
	(u, v)
}

fn normalize_quat(q: Quat<f32>) -> Quat<f32> {
	let len = (q.x * q.x + q.y * q.y + q.z * q.z + q.w * q.w).sqrt();
	if len > 1e-6 {
		Quat::new(q.x / len, q.y / len, q.z / len, q.w / len)
	} else {
		Quat::IDENTITY
	}
}
