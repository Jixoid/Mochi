// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use mochi_ecs::Component;
use mochi_math::{Quat, Vec3};
use mochi_phi::{BodyHandle, ONE_WAY_LAYER, PhysicsWorld, Ray, SweepHit};


const MAX_SLIDE_ITERATIONS: usize = 4;
const MIN_MOVE: f32 = 1e-5;
/// The least sine of the angle between a way and a surface that counts for the skin.
const MIN_GRAZE: f32 = 0.05;
const UP: Vec3<f32> = Vec3 { x: 0.0, y: 1.0, z: 0.0 };
const DOWN: Vec3<f32> = Vec3 { x: 0.0, y: -1.0, z: 0.0 };


/// Moves the entity as a capsule that slides along walls, climbs steps and slopes up to `max_slope_deg`, and sticks
/// to the ground; driven by scripts (`move_and_slide`) or navigation agents.
#[derive(Component, Clone, Debug, PartialEq)]
#[component(category = "Physics")]
pub struct CharacterController {
	pub height: f32,
	pub radius: f32,
	#[reflect(range(0.0, 90.0))]
	pub max_slope_deg: f32,
	pub step_height: f32,
	pub skin_width: f32,
	/// Keeps the character on its Z, for games seen from the side.
	pub lock_z: bool,
	#[reflect(skip)]
	grounded: bool,
	#[reflect(skip)]
	ground_normal: Vec3<f32>,
	#[reflect(skip)]
	last_displacement: Vec3<f32>,
	/// Platforms above this height do not hold the character, which is dropping through them.
	#[reflect(skip)]
	drop_below: Option<f32>,
}

impl Default for CharacterController {
	fn default() -> Self {
		Self::new(1.8, 0.35, 45.0, 0.35, 0.02)
	}
}

#[derive(Copy, Clone, PartialEq, Eq)]
enum SlidePass {
	Horizontal,
	Vertical,
}

impl CharacterController {
	pub fn new(height: f32, radius: f32, max_slope_deg: f32, step_height: f32, skin_width: f32) -> Self {
		Self {
			height,
			radius,
			max_slope_deg,
			step_height,
			skin_width,
			lock_z: false,
			grounded: false,
			ground_normal: UP,
			last_displacement: Vec3::ZERO,
			drop_below: None,
		}
	}

	pub fn is_grounded(&self) -> bool {
		self.grounded
	}

	pub fn ground_normal(&self) -> Vec3<f32> {
		self.ground_normal
	}

	pub fn last_displacement(&self) -> Vec3<f32> {
		self.last_displacement
	}

	/// Lets the character fall through the one-way platform it stands on, with the next moves.
	pub fn drop_down(&mut self, position: Vec3<f32>) {
		self.drop_below = Some(self.feet(position) - self.skin() * 4.0);
	}

	fn feet(&self, center: Vec3<f32>) -> f32 {
		center.y - (self.segment_height() * 0.5 + self.effective_radius())
	}

	/// Makes the capsule taller or shorter with its feet where they are: to crouch, and to stand up again. Gives the
	/// new center, or `None` if there is no room to grow.
	pub fn set_height(
		&mut self,
		physics: &PhysicsWorld,
		position: Vec3<f32>,
		height: f32,
		ignore_body: Option<BodyHandle>,
	) -> Option<Vec3<f32>> {
		let grow = height.max(2.0 * self.effective_radius()) - self.height;
		if grow > 0.0 && self.sweep(physics, position, UP, grow + self.skin(), ignore_body).is_some() {
			return None;
		}
		self.height += grow;
		Some(position + UP * (grow * 0.5))
	}

	fn effective_radius(&self) -> f32 {
		self.radius.max(0.01)
	}

	fn segment_height(&self) -> f32 {
		(self.height - 2.0 * self.effective_radius()).max(0.0)
	}

	fn skin(&self) -> f32 {
		self.skin_width.clamp(0.001, self.effective_radius() * 0.5)
	}

	fn min_ground_dot(&self) -> f32 {
		self.max_slope_deg.clamp(0.0, 89.0).to_radians().cos()
	}

	fn sweep(
		&self,
		physics: &PhysicsWorld,
		origin: Vec3<f32>,
		dir: Vec3<f32>,
		distance: f32,
		ignore: Option<BodyHandle>,
	) -> Option<SweepHit> {
		let sweep = |radius: f32, mask: u32| {
			let height = self.segment_height();
			physics.sweep_capsule_filtered(origin, radius, height, Quat::IDENTITY, dir, distance, mask, ignore)
		};
		let solid = match sweep(self.effective_radius(), !ONE_WAY_LAYER) {
			// A sweep that starts on a surface is stopped by it on every way, even off it; a thinner one is not.
			Some(hit) if hit.distance <= 0.0 => sweep(self.effective_radius() - self.skin() * 0.5, !ONE_WAY_LAYER),
			hit => hit,
		};
		if dir.y > -0.7 {
			return solid;
		}
		let platform = sweep(self.effective_radius() - self.skin() * 0.5, ONE_WAY_LAYER).filter(|hit| {
			let above = hit.distance > 0.0 && hit.normal.y.abs() >= self.min_ground_dot();
			above && self.drop_below.is_none_or(|y| hit.point.y < y)
		});
		match (solid, platform) {
			(Some(s), Some(p)) => Some(if p.distance < s.distance { p } else { s }),
			(s, p) => s.or(p),
		}
	}

	/// Out of what is nearer than half of the skin: something moved into it, or many ways that graze a surface wore the
	/// skin off.
	fn push_out(&self, physics: &PhysicsWorld, center: Vec3<f32>, ignore: Option<BodyHandle>) -> Vec3<f32> {
		let radius = self.effective_radius() + self.skin() * 0.5;
		physics.push_out_capsule(center, radius, self.segment_height(), Quat::IDENTITY, !ONE_WAY_LAYER, ignore)
	}

	fn support_normal(&self, physics: &PhysicsWorld, hit: &SweepHit, center: Vec3<f32>, ignore: Option<BodyHandle>) -> Vec3<f32> {
		let normal = hit.normal.normalize();
		if normal.y >= self.min_ground_dot() {
			return normal;
		}
		let outward = Vec3::new(hit.point.x - center.x, 0.0, hit.point.z - center.z).normalize();
		let origin = hit.point + outward * 0.02 + UP * 0.05;
		match physics.raycast_filtered(&Ray::new(origin, DOWN, 0.1), ignore) {
			Some(ray_hit) if ray_hit.normal.y > normal.y => ray_hit.normal.normalize(),
			_ => normal,
		}
	}

	pub fn move_and_slide(
		&mut self,
		physics: &PhysicsWorld,
		position: Vec3<f32>,
		delta: Vec3<f32>,
		ignore_body: Option<BodyHandle>,
	) -> Vec3<f32> {
		let was_grounded = self.grounded && self.drop_below.is_none();
		let min_ground_dot = self.min_ground_dot();
		let skin = self.skin();
		let start = position + self.push_out(physics, position, ignore_body);

		// Horizontal movement, with automatic step-up when blocked
		let horizontal = Vec3::new(delta.x, 0.0, delta.z);
		let mut pos = self.slide(physics, start, horizontal, SlidePass::Horizontal, ignore_body);
		if was_grounded && self.step_height > 0.0 {
			pos = self.try_step_up(physics, start, pos, horizontal, ignore_body);
		}

		// Vertical movement (gravity, jumps)
		pos = self.slide(physics, pos, Vec3::new(0.0, delta.y, 0.0), SlidePass::Vertical, ignore_body);

		// Ground probe; snap down to stay glued to slopes/steps while walking (not while jumping)
		let snap = if was_grounded && delta.y <= 0.0 {
			self.step_height.max(0.0)
		} else {
			0.0
		};
		let probe = skin * 2.0 + snap;
		self.grounded = false;
		self.ground_normal = UP;
		if let Some(hit) = self.sweep(physics, pos, DOWN, probe + skin, ignore_body)
			&& let normal = self.support_normal(physics, &hit, pos, ignore_body)
			&& normal.y >= min_ground_dot
		{
			self.grounded = true;
			self.ground_normal = normal;
			let gap = hit.distance - skin;
			// The first move of a jump may be shorter than the probe.
			if gap > 0.0 && delta.y <= MIN_MOVE {
				pos += DOWN * gap;
			}
		}

		if self.lock_z {
			pos.z = position.z;
		}
		if self.grounded || delta.y > 0.0 {
			self.drop_below = None;
		}
		self.last_displacement = pos - position;
		pos
	}

	fn try_step_up(
		&self,
		physics: &PhysicsWorld,
		start: Vec3<f32>,
		flat_result: Vec3<f32>,
		horizontal: Vec3<f32>,
		ignore_body: Option<BodyHandle>,
	) -> Vec3<f32> {
		let len = horizontal.length();
		if len < MIN_MOVE {
			return flat_result;
		}
		let dir = horizontal * (1.0 / len);
		let flat_progress = (flat_result - start).dot(&dir);
		if flat_progress >= len - 1e-3 {
			return flat_result;
		}

		let skin = self.skin();
		let climb = match self.sweep(physics, start, UP, self.step_height + skin, ignore_body) {
			Some(hit) => (hit.distance - skin).max(0.0),
			None => self.step_height,
		};
		if climb <= skin {
			return flat_result;
		}

		let raised = self.slide(physics, start + UP * climb, horizontal, SlidePass::Horizontal, ignore_body);
		if (raised - start).dot(&dir) <= flat_progress + 1e-3 {
			return flat_result;
		}

		match self.sweep(physics, raised, DOWN, climb + skin, ignore_body) {
			Some(hit) if self.support_normal(physics, &hit, raised, ignore_body).y >= self.min_ground_dot() => {
				raised + DOWN * (hit.distance - skin).max(0.0)
			}
			// Nothing walkable under the raised position (e.g. a wall top or an edge): keep the flat result
			_ => flat_result,
		}
	}

	fn slide(
		&self,
		physics: &PhysicsWorld,
		start: Vec3<f32>,
		delta: Vec3<f32>,
		pass: SlidePass,
		ignore_body: Option<BodyHandle>,
	) -> Vec3<f32> {
		let skin = self.skin();
		let min_ground_dot = self.min_ground_dot();
		let original_dir = delta.normalize();
		let mut pos = start;
		let mut remaining = delta;

		for _ in 0..MAX_SLIDE_ITERATIONS {
			let len = remaining.length();
			if len < MIN_MOVE {
				break;
			}
			let dir = remaining * (1.0 / len);
			let Some(hit) = self.sweep(physics, pos, dir, len + skin, ignore_body) else {
				pos += remaining;
				break;
			};

			let mut normal = hit.normal.normalize();
			if normal.dot(&dir) > 0.0 {
				normal = -normal;
			}
			// The skin is kept across the surface: along a way that only grazes it, it would wear off.
			let travel = (hit.distance - skin / (-normal.dot(&dir)).max(MIN_GRAZE)).clamp(0.0, len);
			pos += dir * travel;
			remaining = dir * (len - travel);
			let walkable = if pass == SlidePass::Vertical && dir.y < 0.0 {
				self.support_normal(physics, &hit, pos, ignore_body).y >= min_ground_dot
			} else {
				normal.y >= min_ground_dot
			};

			match pass {
				SlidePass::Vertical => {
					// Landing on walkable ground or bumping a ceiling ends vertical motion
					if (dir.y < 0.0 && walkable) || (dir.y > 0.0 && normal.y < -0.1) {
						break;
					}
				}
				SlidePass::Horizontal => {
					if !walkable {
						// Treat steep surfaces as vertical walls so walking never climbs them
						let flat = Vec3::new(normal.x, 0.0, normal.z);
						if flat.length() > 1e-4 {
							normal = flat.normalize();
						}
					}
				}
			}

			remaining = remaining - normal * remaining.dot(&normal);
			// Never slide back against the requested direction (prevents corner jitter)
			if remaining.dot(&original_dir) <= 0.0 {
				break;
			}
		}

		pos
	}
}


#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn capsule_dimensions_are_derived_safely() {
		let cc = CharacterController::new(1.8, 0.4, 45.0, 0.3, 0.02);
		assert!((cc.segment_height() - 1.0).abs() < 1e-6);
		assert!((cc.min_ground_dot() - 45f32.to_radians().cos()).abs() < 1e-6);

		// Degenerate input: height smaller than the caps and absurd skin/slope values
		let cc = CharacterController::new(0.2, 0.5, 120.0, 0.0, 5.0);
		assert_eq!(cc.segment_height(), 0.0);
		assert!(cc.skin() <= 0.25);
		assert!(cc.min_ground_dot() > 0.0);
		assert!(!cc.is_grounded());
		assert_eq!(cc.ground_normal(), UP);
	}
}
