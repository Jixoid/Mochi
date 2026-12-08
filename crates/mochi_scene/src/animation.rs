// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use std::sync::Arc;
use mochi_math::{Mat3x4, Mat4x4, Quat, Transform, Vec3, Vec4};
use crate::components::SkeletonComponent;


#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum AnimChannelPath {
	Translation,
	Rotation,
	Scale,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum AnimInterpolation {
	Linear,
	Step,
	CubicSpline,
}

#[derive(Clone, Debug)]
pub struct AnimationChannel {
	pub node_index: usize,
	pub path: AnimChannelPath,
	pub interpolation: AnimInterpolation,
	pub timestamps: Vec<f32>,
	pub values: Vec<f32>,
}

#[derive(Clone, Debug)]
pub struct AnimationClip {
	pub name: String,
	pub duration: f32,
	pub channels: Vec<AnimationChannel>,
}

#[derive(Clone, Debug)]
pub struct RigNode {
	pub name: String,
	pub parent: Option<usize>,
	pub translation: Vec3<f32>,
	pub rotation: Quat<f32>,
	pub scale: Vec3<f32>,
}

#[derive(Clone, Debug)]
pub struct RigSkin {
	pub name: String,
	pub joint_node_indices: Vec<usize>,
	pub inverse_bind_matrices: Vec<Mat4x4<f32>>,
}

/// Shared, immutable skeletal rig and animation clip library for a cooked model.
#[derive(Clone, Debug)]
pub struct SkeletonRig {
	pub nodes: Vec<RigNode>,
	pub topo_order: Vec<usize>,
	pub skins: Vec<RigSkin>,
	pub clips: Vec<AnimationClip>,
}

impl SkeletonRig {
	pub fn new(nodes: Vec<RigNode>, skins: Vec<RigSkin>, clips: Vec<AnimationClip>) -> Self {
		let topo_order = build_topo_order(&nodes);
		Self {
			nodes,
			topo_order,
			skins,
			clips,
		}
	}

	pub fn find_clip(&self, name_query: &str) -> Option<usize> {
		let q = name_query.to_ascii_lowercase();
		// Prefer exact match first, then suffix/substring match (e.g. "Walk" matches "CharacterArmature|Walk").
		if let Some(idx) = self.clips.iter().position(|c| c.name.to_ascii_lowercase() == q) {
			return Some(idx);
		}
		if let Some(idx) = self
			.clips
			.iter()
			.position(|c| c.name.to_ascii_lowercase().ends_with(&format!("|{q}")))
		{
			return Some(idx);
		}
		self.clips.iter().position(|c| c.name.to_ascii_lowercase().contains(&q))
	}
}

fn build_topo_order(nodes: &[RigNode]) -> Vec<usize> {
	let n = nodes.len();
	let mut order = Vec::with_capacity(n);
	let mut visited = vec![false; n];

	fn visit(idx: usize, nodes: &[RigNode], visited: &mut [bool], order: &mut Vec<usize>) {
		if idx >= nodes.len() || visited[idx] {
			return;
		}
		visited[idx] = true;
		if let Some(parent) = nodes[idx].parent {
			visit(parent, nodes, visited, order);
		}
		order.push(idx);
	}

	for i in 0..n {
		visit(i, nodes, &mut visited, &mut order);
	}
	order
}

/// Drives skeletal animation playback for a skinned mesh entity.
#[derive(Clone)]
pub struct AnimationPlayerComponent {
	pub rig: Arc<SkeletonRig>,
	pub skin_index: usize,
	pub active_clip: usize,
	pub time: f32,
	pub speed: f32,
	pub looping: bool,
	pub playing: bool,
}

impl AnimationPlayerComponent {
	pub fn new(rig: Arc<SkeletonRig>, skin_index: usize) -> Self {
		let default_clip = rig
			.find_clip("Walk")
			.or_else(|| rig.find_clip("Run"))
			.or_else(|| rig.find_clip("Idle"))
			.unwrap_or(0);
		Self {
			rig,
			skin_index,
			active_clip: default_clip,
			time: 0.0,
			speed: 1.0,
			looping: true,
			playing: true,
		}
	}

	pub fn play(&mut self, clip_name: &str, looping: bool, speed: f32) -> bool {
		if let Some(idx) = self.rig.find_clip(clip_name) {
			if self.active_clip != idx {
				self.active_clip = idx;
				self.time = 0.0;
			}
			self.looping = looping;
			self.speed = speed;
			self.playing = true;
			true
		} else {
			false
		}
	}

	pub fn evaluate(&mut self, dt: f32, skeleton: &mut SkeletonComponent) {
		let Some(skin) = self.rig.skins.get(self.skin_index) else {
			return;
		};
		let node_count = self.rig.nodes.len();
		if node_count == 0 {
			return;
		}

		let mut local_t: Vec<Vec3<f32>> = self.rig.nodes.iter().map(|n| n.translation).collect();
		let mut local_r: Vec<Quat<f32>> = self.rig.nodes.iter().map(|n| n.rotation).collect();
		let mut local_s: Vec<Vec3<f32>> = self.rig.nodes.iter().map(|n| n.scale).collect();

		if let Some(clip) = self.rig.clips.get(self.active_clip) {
			if self.playing && clip.duration > 0.0 {
				self.time += dt * self.speed;
				if self.looping {
					self.time = self.time.rem_euclid(clip.duration);
				} else {
					self.time = self.time.clamp(0.0, clip.duration);
				}
			}

			for ch in &clip.channels {
				if ch.node_index >= node_count || ch.timestamps.is_empty() {
					continue;
				}
				match ch.path {
					AnimChannelPath::Translation => {
						if let Some(v) = sample_vec3(&ch.timestamps, &ch.values, ch.interpolation, self.time) {
							local_t[ch.node_index] = v;
						}
					}
					AnimChannelPath::Scale => {
						if let Some(v) = sample_vec3(&ch.timestamps, &ch.values, ch.interpolation, self.time) {
							local_s[ch.node_index] = v;
						}
					}
					AnimChannelPath::Rotation => {
						if let Some(q) = sample_quat(&ch.timestamps, &ch.values, ch.interpolation, self.time) {
							local_r[ch.node_index] = q;
						}
					}
				}
			}
		}

		let mut globals = vec![Mat4x4::<f32>::IDENTITY; node_count];
		for &idx in &self.rig.topo_order {
			let local_mat = Transform::new(local_t[idx], local_r[idx], local_s[idx]).to_mat4();
			globals[idx] = if let Some(parent) = self.rig.nodes[idx].parent {
				globals[parent] * local_mat
			} else {
				local_mat
			};
		}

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
	Some(Vec3::new(
		v0.x + (v1.x - v0.x) * alpha,
		v0.y + (v1.y - v0.y) * alpha,
		v0.z + (v1.z - v0.z) * alpha,
	))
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
	let mut q1 = Quat::new(values[o1], values[o1 + 1], values[o1 + 2], values[o1 + 3]).normalize();
	// Shortest-arc nlerp
	let dot = q0.x * q1.x + q0.y * q1.y + q0.z * q1.z + q0.w * q1.w;
	if dot < 0.0 {
		q1 = Quat::new(-q1.x, -q1.y, -q1.z, -q1.w);
	}
	Some(
		Quat::new(
			q0.x + (q1.x - q0.x) * alpha,
			q0.y + (q1.y - q0.y) * alpha,
			q0.z + (q1.z - q0.z) * alpha,
			q0.w + (q1.w - q0.w) * alpha,
		)
		.normalize(),
	)
}

/// Converts a cooked row-major 3x4 inverse bind matrix into a 4x4 homogeneous matrix.
pub fn mat3x4_to_mat4x4(rows: [[f32; 4]; 3]) -> Mat4x4<f32> {
	Mat4x4::new(
		Vec4::new(rows[0][0], rows[0][1], rows[0][2], rows[0][3]),
		Vec4::new(rows[1][0], rows[1][1], rows[1][2], rows[1][3]),
		Vec4::new(rows[2][0], rows[2][1], rows[2][2], rows[2][3]),
		Vec4::new(0.0, 0.0, 0.0, 1.0),
	)
}
