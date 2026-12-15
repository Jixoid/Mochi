// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use mochi_math::{Mat3x4, Mat4x4, Quat, Transform, Vec3};
use crate::components::SkeletonComponent;
use super::{AnimChannelPath, AnimInterpolation, AnimationClip, RigSkin, SkeletonRig};


/// Local (parent-relative) transforms of every rig node, stored per component.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pose {
	pub translations: Vec<Vec3<f32>>,
	pub rotations: Vec<Quat<f32>>,
	pub scales: Vec<Vec3<f32>>,
}

impl Pose {
	/// The rig's bind (rest) pose.
	pub fn bind(rig: &SkeletonRig) -> Self {
		let mut pose = Self::default();
		pose.reset_to_bind(rig);
		pose
	}

	/// An additive identity: zero offset, no rotation, unit scale.
	pub fn identity(node_count: usize) -> Self {
		Self {
			translations: vec![Vec3::ZERO; node_count],
			rotations: vec![Quat::IDENTITY; node_count],
			scales: vec![Vec3::ONE; node_count],
		}
	}

	pub fn len(&self) -> usize {
		self.translations.len()
	}

	pub fn is_empty(&self) -> bool {
		self.translations.is_empty()
	}

	/// Resets to the bind pose, reusing the allocation.
	pub fn reset_to_bind(&mut self, rig: &SkeletonRig) {
		self.translations.clear();
		self.rotations.clear();
		self.scales.clear();
		self.translations.extend(rig.nodes.iter().map(|n| n.translation));
		self.rotations.extend(rig.nodes.iter().map(|n| n.rotation));
		self.scales.extend(rig.nodes.iter().map(|n| n.scale));
	}

	pub fn copy_from(&mut self, other: &Pose) {
		self.translations.clone_from(&other.translations);
		self.rotations.clone_from(&other.rotations);
		self.scales.clone_from(&other.scales);
	}

	/// Overwrites the nodes `clip` animates with their values at `time`; other nodes keep their current value.
	pub fn sample_clip(&mut self, clip: &AnimationClip, time: f32) {
		let node_count = self.len();
		for ch in &clip.channels {
			if ch.node_index >= node_count || ch.timestamps.is_empty() {
				continue;
			}
			match ch.path {
				AnimChannelPath::Translation => {
					if let Some(v) = sample_vec3(&ch.timestamps, &ch.values, ch.interpolation, time) {
						self.translations[ch.node_index] = v;
					}
				}
				AnimChannelPath::Scale => {
					if let Some(v) = sample_vec3(&ch.timestamps, &ch.values, ch.interpolation, time) {
						self.scales[ch.node_index] = v;
					}
				}
				AnimChannelPath::Rotation => {
					if let Some(q) = sample_quat(&ch.timestamps, &ch.values, ch.interpolation, time) {
						self.rotations[ch.node_index] = q;
					}
				}
			}
		}
	}

	/// `self = lerp(self, other, w)` for every node (`w = 1` yields `other`).
	pub fn blend(&mut self, other: &Pose, w: f32) {
		let n = self.len().min(other.len());
		for i in 0..n {
			self.blend_node(other, i, w);
		}
	}

	/// Like [`Pose::blend`], with the weight scaled per node by `mask`.
	pub fn blend_masked(&mut self, other: &Pose, w: f32, mask: &BoneMask) {
		let n = self.len().min(other.len());
		for i in 0..n {
			let wi = w * mask.weight(i);
			if wi > 0.0 {
				self.blend_node(other, i, wi);
			}
		}
	}

	#[inline]
	fn blend_node(&mut self, other: &Pose, i: usize, w: f32) {
		self.translations[i] = lerp_vec3(self.translations[i], other.translations[i], w);
		self.scales[i] = lerp_vec3(self.scales[i], other.scales[i], w);
		self.rotations[i] = nlerp_quat(self.rotations[i], other.rotations[i], w);
	}

	/// Turns `self` into the difference from `reference`, for use with [`Pose::add_additive`].
	pub fn make_additive(&mut self, reference: &Pose) {
		let n = self.len().min(reference.len());
		for i in 0..n {
			self.translations[i] -= reference.translations[i];
			self.rotations[i] = (reference.rotations[i].inverse() * self.rotations[i]).normalize();
			let (s, r) = (self.scales[i], reference.scales[i]);
			self.scales[i] = Vec3::new(safe_div(s.x, r.x), safe_div(s.y, r.y), safe_div(s.z, r.z));
		}
	}

	/// Layers an additive pose (see [`Pose::make_additive`]) on top, scaled by `w` and an optional mask.
	pub fn add_additive(&mut self, delta: &Pose, w: f32, mask: Option<&BoneMask>) {
		let n = self.len().min(delta.len());
		for i in 0..n {
			let wi = w * mask.map_or(1.0, |m| m.weight(i));
			if wi <= 0.0 {
				continue;
			}
			self.translations[i] += delta.translations[i] * wi;
			let dr = nlerp_quat(Quat::IDENTITY, delta.rotations[i], wi);
			self.rotations[i] = (self.rotations[i] * dr).normalize();
			let ds = lerp_vec3(Vec3::ONE, delta.scales[i], wi);
			let s = self.scales[i];
			self.scales[i] = Vec3::new(s.x * ds.x, s.y * ds.y, s.z * ds.z);
		}
	}

	/// Model-space matrix of every node, in `globals` (resized as needed).
	pub fn compute_globals(&self, rig: &SkeletonRig, globals: &mut Vec<Mat4x4<f32>>) {
		globals.clear();
		globals.resize(self.len(), Mat4x4::IDENTITY);
		for &idx in &rig.topo_order {
			if idx >= self.len() {
				continue;
			}
			let local = Transform::new(self.translations[idx], self.rotations[idx], self.scales[idx]).to_mat4();
			globals[idx] = match rig.nodes[idx].parent {
				Some(parent) if parent < globals.len() => globals[parent] * local,
				_ => local,
			};
		}
	}
}

fn safe_div(a: f32, b: f32) -> f32 {
	if b.abs() > 1e-6 { a / b } else { 1.0 }
}


/// Per-node blend weights in `[0, 1]`; nodes not listed weigh 0.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BoneMask {
	weights: Vec<f32>,
}

impl BoneMask {
	pub fn all(node_count: usize) -> Self {
		Self {
			weights: vec![1.0; node_count],
		}
	}

	/// Includes the named bones (case-insensitive) and, with `with_children`, everything below them.
	pub fn from_bones(rig: &SkeletonRig, names: &[&str], with_children: bool) -> Self {
		let mut weights = vec![0.0f32; rig.nodes.len()];
		for (i, node) in rig.nodes.iter().enumerate() {
			if names.iter().any(|n| n.eq_ignore_ascii_case(&node.name)) {
				weights[i] = 1.0;
			}
		}
		if with_children {
			// topo_order lists parents before children.
			for &i in &rig.topo_order {
				if let Some(p) = rig.nodes[i].parent
					&& weights[p] > 0.0
				{
					weights[i] = weights[i].max(weights[p]);
				}
			}
		}
		Self { weights }
	}

	pub fn weight(&self, node: usize) -> f32 {
		self.weights.get(node).copied().unwrap_or(0.0)
	}

	pub fn set_weight(&mut self, node: usize, weight: f32) {
		if node >= self.weights.len() {
			self.weights.resize(node + 1, 0.0);
		}
		self.weights[node] = weight.clamp(0.0, 1.0);
	}
}


/// Writes `skin`'s joint matrices (global * inverse bind) into `skeleton`.
pub fn write_skin_matrices(skin: &RigSkin, globals: &[Mat4x4<f32>], skeleton: &mut SkeletonComponent) {
	let joint_count = skin.joint_node_indices.len();
	if skeleton.joint_matrices.len() != joint_count {
		skeleton.joint_matrices.resize(joint_count, Mat3x4::IDENTITY);
	}
	for (j, &node_idx) in skin.joint_node_indices.iter().enumerate() {
		let g = globals.get(node_idx).copied().unwrap_or(Mat4x4::IDENTITY);
		let ibm = skin.inverse_bind_matrices.get(j).copied().unwrap_or(Mat4x4::IDENTITY);
		let m = g * ibm;
		skeleton.joint_matrices[j] = Mat3x4::new(m.rows[0], m.rows[1], m.rows[2]);
	}
}


fn lerp_vec3(a: Vec3<f32>, b: Vec3<f32>, t: f32) -> Vec3<f32> {
	Vec3::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t, a.z + (b.z - a.z) * t)
}

fn nlerp_quat(a: Quat<f32>, b: Quat<f32>, t: f32) -> Quat<f32> {
	let dot = a.x * b.x + a.y * b.y + a.z * b.z + a.w * b.w;
	let b = if dot < 0.0 { Quat::new(-b.x, -b.y, -b.z, -b.w) } else { b };
	Quat::new(
		a.x + (b.x - a.x) * t,
		a.y + (b.y - a.y) * t,
		a.z + (b.z - a.z) * t,
		a.w + (b.w - a.w) * t,
	)
	.normalize()
}

fn find_keyframe_interval(timestamps: &[f32], t: f32) -> (usize, usize, f32) {
	let n = timestamps.len();
	if n <= 1 || t <= timestamps[0] {
		return (0, 0, 0.0);
	}
	if t >= timestamps[n - 1] {
		return (n - 1, n - 1, 0.0);
	}
	let i1 = timestamps.partition_point(|&ts| ts <= t).clamp(1, n - 1);
	let i0 = i1 - 1;
	let span = timestamps[i1] - timestamps[i0];
	let alpha = if span > 1e-6 {
		((t - timestamps[i0]) / span).clamp(0.0, 1.0)
	} else {
		0.0
	};
	(i0, i1, alpha)
}

fn sample_vec3(timestamps: &[f32], values: &[f32], interp: AnimInterpolation, t: f32) -> Option<Vec3<f32>> {
	let (i0, i1, alpha) = find_keyframe_interval(timestamps, t);
	let stride = if interp == AnimInterpolation::CubicSpline { 9 } else { 3 };
	let val_off = if interp == AnimInterpolation::CubicSpline { 3 } else { 0 };

	let o0 = i0 * stride + val_off;
	let o1 = i1 * stride + val_off;
	if o0 + 2 >= values.len() || o1 + 2 >= values.len() {
		return None;
	}
	let v0 = Vec3::new(values[o0], values[o0 + 1], values[o0 + 2]);
	if i0 == i1 || interp == AnimInterpolation::Step {
		return Some(v0);
	}
	let v1 = Vec3::new(values[o1], values[o1 + 1], values[o1 + 2]);
	Some(lerp_vec3(v0, v1, alpha))
}

fn sample_quat(timestamps: &[f32], values: &[f32], interp: AnimInterpolation, t: f32) -> Option<Quat<f32>> {
	let (i0, i1, alpha) = find_keyframe_interval(timestamps, t);
	let stride = if interp == AnimInterpolation::CubicSpline { 12 } else { 4 };
	let val_off = if interp == AnimInterpolation::CubicSpline { 4 } else { 0 };

	let o0 = i0 * stride + val_off;
	let o1 = i1 * stride + val_off;
	if o0 + 3 >= values.len() || o1 + 3 >= values.len() {
		return None;
	}
	let q0 = Quat::new(values[o0], values[o0 + 1], values[o0 + 2], values[o0 + 3]).normalize();
	if i0 == i1 || interp == AnimInterpolation::Step {
		return Some(q0);
	}
	let q1 = Quat::new(values[o1], values[o1 + 1], values[o1 + 2], values[o1 + 3]).normalize();
	Some(nlerp_quat(q0, q1, alpha))
}


#[cfg(test)]
mod tests {
	use std::f32::consts::FRAC_PI_2;
	use mochi_math::Rad;
	use super::*;
	use crate::animation::{AnimationChannel, RigNode};

	/// root -> spine -> arm, plus a separate "leg" under root.
	fn rig() -> SkeletonRig {
		let node = |name: &str, parent: Option<usize>, x: f32| RigNode {
			name: name.into(),
			parent,
			translation: Vec3::new(x, 0.0, 0.0),
			rotation: Quat::IDENTITY,
			scale: Vec3::ONE,
		};
		let clip = AnimationClip {
			name: "Raise".into(),
			duration: 1.0,
			channels: vec![AnimationChannel {
				node_index: 2,
				path: AnimChannelPath::Translation,
				interpolation: AnimInterpolation::Linear,
				timestamps: vec![0.0, 1.0],
				values: vec![1.0, 0.0, 0.0, 1.0, 4.0, 0.0],
			}],
		};
		SkeletonRig::new(
			vec![node("Root", None, 0.0), node("Spine", Some(0), 1.0), node("Arm", Some(1), 1.0), node("Leg", Some(0), -1.0)],
			Vec::new(),
			vec![clip],
		)
	}

	fn yaw(rad: f32) -> Quat<f32> {
		Quat::from_axis_angle(Vec3::UP, Rad::new(rad))
	}

	fn close(a: Vec3<f32>, b: Vec3<f32>) -> bool {
		(a - b).length() < 1e-4
	}

	#[test]
	fn sampling_overrides_only_animated_nodes() {
		let rig = rig();
		let mut pose = Pose::bind(&rig);
		pose.sample_clip(&rig.clips[0], 0.5);
		assert!(close(pose.translations[2], Vec3::new(1.0, 2.0, 0.0)));
		assert!(close(pose.translations[3], Vec3::new(-1.0, 0.0, 0.0)), "unanimated nodes keep the bind pose");
	}

	#[test]
	fn blend_and_masked_blend() {
		let rig = rig();
		let a = Pose::bind(&rig);
		let mut b = Pose::bind(&rig);
		for t in &mut b.translations {
			*t += Vec3::new(0.0, 2.0, 0.0);
		}
		b.rotations[1] = yaw(FRAC_PI_2);

		let mut half = a.clone();
		half.blend(&b, 0.5);
		assert!(close(half.translations[3], Vec3::new(-1.0, 1.0, 0.0)));
		assert!(half.rotations[1].dot(yaw(FRAC_PI_2 * 0.5)).abs() > 0.999);

		let upper = BoneMask::from_bones(&rig, &["spine"], true);
		assert_eq!((upper.weight(0), upper.weight(1), upper.weight(2), upper.weight(3)), (0.0, 1.0, 1.0, 0.0));
		let mut masked = a.clone();
		masked.blend_masked(&b, 1.0, &upper);
		assert!(close(masked.translations[2], b.translations[2]));
		assert!(close(masked.translations[3], a.translations[3]), "masked-out bones are untouched");
		assert_eq!(BoneMask::from_bones(&rig, &["Spine"], false).weight(2), 0.0);
	}

	#[test]
	fn additive_round_trip_restores_the_pose() {
		let rig = rig();
		let reference = Pose::bind(&rig);
		let mut target = Pose::bind(&rig);
		target.translations[2] = Vec3::new(3.0, 1.0, 0.0);
		target.rotations[1] = yaw(0.7);
		target.scales[3] = Vec3::new(2.0, 1.0, 0.5);

		let mut delta = target.clone();
		delta.make_additive(&reference);
		let mut rebuilt = reference.clone();
		rebuilt.add_additive(&delta, 1.0, None);
		for i in 0..rebuilt.len() {
			assert!(close(rebuilt.translations[i], target.translations[i]));
			assert!(close(rebuilt.scales[i], target.scales[i]));
			assert!(rebuilt.rotations[i].dot(target.rotations[i]).abs() > 0.9999);
		}

		let mut none = reference.clone();
		none.add_additive(&delta, 0.0, None);
		assert_eq!(none, reference, "zero weight changes nothing");
		let identity = Pose::identity(rig.nodes.len());
		let mut same = target.clone();
		same.add_additive(&identity, 1.0, None);
		assert_eq!(same.translations, target.translations);
	}

	#[test]
	fn globals_follow_the_hierarchy() {
		let rig = rig();
		let mut pose = Pose::bind(&rig);
		pose.rotations[1] = yaw(FRAC_PI_2);
		let mut globals = Vec::new();
		pose.compute_globals(&rig, &mut globals);
		let pos = |m: &Mat4x4<f32>| Vec3::new(m.rows[0].w, m.rows[1].w, m.rows[2].w);
		assert!(close(pos(&globals[1]), Vec3::new(1.0, 0.0, 0.0)));
		// The arm's +X offset is rotated 90 degrees about Y by its parent: +X -> -Z.
		assert!(close(pos(&globals[2]), Vec3::new(1.0, 0.0, -1.0)), "{:?}", pos(&globals[2]));
		assert!(close(pos(&globals[3]), Vec3::new(-1.0, 0.0, 0.0)));
	}
}
