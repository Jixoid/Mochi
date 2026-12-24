// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use crate::{Float, Mat4x4, Plane, Vec3, AABB};


#[repr(C)]
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Frustum<T: Float = f32> {
	pub planes: [Plane<T>; 6],
}

pub const FRUSTUM_LEFT: usize = 0;
pub const FRUSTUM_RIGHT: usize = 1;
pub const FRUSTUM_BOTTOM: usize = 2;
pub const FRUSTUM_TOP: usize = 3;
pub const FRUSTUM_NEAR: usize = 4;
pub const FRUSTUM_FAR: usize = 5;


impl<T: Float> Frustum<T> {
	pub const fn new(planes: [Plane<T>; 6]) -> Self {
		Self { planes }
	}


	pub fn from_view_projection(vp: &Mat4x4<T>) -> Self {
		let r0 = vp.rows[0];
		let r1 = vp.rows[1];
		let r2 = vp.rows[2];
		let r3 = vp.rows[3];

		let left = Plane::from_vec4(r3 + r0).normalize();
		let right = Plane::from_vec4(r3 - r0).normalize();
		let bottom = Plane::from_vec4(r3 + r1).normalize();
		let top = Plane::from_vec4(r3 - r1).normalize();
		let near = Plane::from_vec4(r2).normalize();
		let far = Plane::from_vec4(r3 - r2).normalize();

		Self {
			planes: [left, right, bottom, top, near, far],
		}
	}

	pub fn contains_point(&self, p: Vec3<T>) -> bool {
		for plane in &self.planes {
			if plane.distance_to_point(p) < T::ZERO {
				return false;
			}
		}
		true
	}

	pub fn intersects_sphere(&self, center: Vec3<T>, radius: T) -> bool {
		for plane in &self.planes {
			if plane.distance_to_point(center) < -radius {
				return false;
			}
		}
		true
	}

	pub fn intersects_aabb(&self, aabb: &AABB<T>) -> bool {
		for plane in &self.planes {
			// Find positive vertex (furthest in direction of normal)
			let px = if plane.normal.x >= T::ZERO { aabb.max.x } else { aabb.min.x };
			let py = if plane.normal.y >= T::ZERO { aabb.max.y } else { aabb.min.y };
			let pz = if plane.normal.z >= T::ZERO { aabb.max.z } else { aabb.min.z };

			if plane.distance_to_point(Vec3::new(px, py, pz)) < T::ZERO {
				return false;
			}
		}
		true
	}
}

impl Frustum<f32> {
	/// Extracts frustum planes from a row-major Vulkan `[0, 1]` depth view-projection matrix array.
	pub fn from_view_proj(vp: &[f32; 16]) -> Self {
		let mat = Mat4x4::from_array(*vp);
		Self::from_view_projection(&mat)
	}

	/// Tests whether a local-space `aabb` transformed by row-major `model` intersects this frustum.
	#[inline]
	pub fn intersects_transformed_aabb(&self, aabb: &AABB<f32>, model: &[f32; 16]) -> bool {
		self.intersects_padded_aabb(aabb, model, 0.0)
	}

	/// [`Self::intersects_transformed_aabb`] with the box grown by `padding` in world space.
	#[inline]
	pub fn intersects_padded_aabb(&self, aabb: &AABB<f32>, model: &[f32; 16], padding: f32) -> bool {
		let cx = (aabb.min.x + aabb.max.x) * 0.5;
		let cy = (aabb.min.y + aabb.max.y) * 0.5;
		let cz = (aabb.min.z + aabb.max.z) * 0.5;

		let ex = (aabb.max.x - aabb.min.x) * 0.5;
		let ey = (aabb.max.y - aabb.min.y) * 0.5;
		let ez = (aabb.max.z - aabb.min.z) * 0.5;

		let wc_x = model[0] * cx + model[1] * cy + model[2] * cz + model[3];
		let wc_y = model[4] * cx + model[5] * cy + model[6] * cz + model[7];
		let wc_z = model[8] * cx + model[9] * cy + model[10] * cz + model[11];

		let we_x = model[0].abs() * ex + model[1].abs() * ey + model[2].abs() * ez;
		let we_y = model[4].abs() * ex + model[5].abs() * ey + model[6].abs() * ez;
		let we_z = model[8].abs() * ex + model[9].abs() * ey + model[10].abs() * ez;

		for plane in &self.planes {
			let dist = plane.normal.x * wc_x + plane.normal.y * wc_y + plane.normal.z * wc_z + plane.distance;
			let radius = plane.normal.x.abs() * we_x + plane.normal.y.abs() * we_y + plane.normal.z.abs() * we_z;
			if dist + radius + padding < 0.0 {
				return false;
			}
		}
		true
	}
}

impl<T: Float> Default for Frustum<T> {
	fn default() -> Self {
		Self {
			planes: [Plane::default(); 6],
		}
	}
}
