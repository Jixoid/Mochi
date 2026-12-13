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

#[derive(Clone, Debug, PartialEq)]
pub struct AnimationEvent {
	pub clip: usize,
	pub time: f32,
	pub name: String,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct FadeOut {
	clip: usize,
	time: f32,
	speed: f32,
	looping: bool,
	elapsed: f32,
	duration: f32,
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
	pub events: Vec<AnimationEvent>,
	fired_events: Vec<String>,
	fade: Option<FadeOut>,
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
			events: Vec::new(),
			fired_events: Vec::new(),
			fade: None,
		}
	}

	pub fn play(&mut self, clip_name: &str, looping: bool, speed: f32) -> bool {
		self.cross_fade(clip_name, 0.0, looping, speed)
	}

	pub fn cross_fade(&mut self, clip_name: &str, duration: f32, looping: bool, speed: f32) -> bool {
		let Some(idx) = self.rig.find_clip(clip_name) else {
			return false;
		};
		self.cross_fade_to(idx, duration, looping, speed);
		true
	}

	pub fn cross_fade_to(&mut self, clip: usize, duration: f32, looping: bool, speed: f32) {
		if self.active_clip != clip {
			self.fade = (duration > 0.0 && self.active_clip < self.rig.clips.len()).then_some(FadeOut {
				clip: self.active_clip,
				time: self.time,
				speed: if self.playing { self.speed } else { 0.0 },
				looping: self.looping,
				elapsed: 0.0,
				duration,
			});
			self.active_clip = clip;
			self.time = if speed < 0.0 {
				self.rig.clips.get(clip).map_or(0.0, |c| c.duration)
			} else {
				0.0
			};
		}
		self.looping = looping;
		self.speed = speed;
		self.playing = true;
	}

	pub fn is_blending(&self) -> bool {
		self.fade.is_some()
	}

	pub fn add_event(&mut self, clip_name: &str, time: f32, name: impl Into<String>) -> bool {
		let Some(clip) = self.rig.find_clip(clip_name) else {
			return false;
		};
		self.events.push(AnimationEvent {
			clip,
			time: time.max(0.0),
			name: name.into(),
		});
		true
	}

	pub fn fired_events(&self) -> &[String] {
		&self.fired_events
	}

	pub fn event_fired(&self, name: &str) -> bool {
		self.fired_events.iter().any(|e| e == name)
	}

	pub fn evaluate(&mut self, dt: f32, skeleton: &mut SkeletonComponent) {
		self.evaluate_with_ik(dt, skeleton, None);
	}

	pub fn evaluate_with_ik(&mut self, dt: f32, skeleton: &mut SkeletonComponent, ik: Option<&crate::ik::IkComponent>) {
		self.fired_events.clear();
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
				let t0 = self.time;
				let raw = t0 + dt * self.speed;
				for ev in self.events.iter().filter(|e| e.clip == self.active_clip) {
					if event_crossed(t0, raw, ev.time, clip.duration, self.looping) {
						self.fired_events.push(ev.name.clone());
					}
				}
				self.time = advance_time(raw, clip.duration, self.looping);
			}
			sample_clip_pose(clip, self.time, &mut local_t, &mut local_r, &mut local_s);
		}

		if let Some(mut fade) = self.fade.take() {
			fade.elapsed += dt.max(0.0);
			if fade.elapsed < fade.duration
				&& let Some(prev_clip) = self.rig.clips.get(fade.clip)
			{
				if prev_clip.duration > 0.0 {
					fade.time = advance_time(fade.time + dt * fade.speed, prev_clip.duration, fade.looping);
				}
				let mut prev_t: Vec<Vec3<f32>> = self.rig.nodes.iter().map(|n| n.translation).collect();
				let mut prev_r: Vec<Quat<f32>> = self.rig.nodes.iter().map(|n| n.rotation).collect();
				let mut prev_s: Vec<Vec3<f32>> = self.rig.nodes.iter().map(|n| n.scale).collect();
				sample_clip_pose(prev_clip, fade.time, &mut prev_t, &mut prev_r, &mut prev_s);

				// Smoothstep weight of the incoming clip
				let x = (fade.elapsed / fade.duration).clamp(0.0, 1.0);
				let w = x * x * (3.0 - 2.0 * x);
				for i in 0..node_count {
					local_t[i] = lerp_vec3(prev_t[i], local_t[i], w);
					local_s[i] = lerp_vec3(prev_s[i], local_s[i], w);
					local_r[i] = nlerp_quat(prev_r[i], local_r[i], w);
				}
				self.fade = Some(fade);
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

		if let Some(ik) = ik {
			crate::ik::apply_ik_constraints(&self.rig, &local_t, &mut local_r, &local_s, &mut globals, ik);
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

fn advance_time(raw: f32, duration: f32, looping: bool) -> f32 {
	if looping {
		raw.rem_euclid(duration)
	} else {
		raw.clamp(0.0, duration)
	}
}

fn event_crossed(t0: f32, raw: f32, ev: f32, duration: f32, looping: bool) -> bool {
	if duration <= 0.0 || raw == t0 {
		return false;
	}
	if raw > t0 {
		if !looping {
			return ev > t0 && ev <= raw.min(duration);
		}
		if raw - t0 >= duration {
			return true;
		}
		if raw <= duration {
			ev > t0 && ev <= raw
		} else {
			ev > t0 || ev <= raw - duration
		}
	} else {
		if !looping {
			return ev < t0 && ev >= raw.max(0.0);
		}
		if t0 - raw >= duration {
			return true;
		}
		if raw >= 0.0 {
			ev < t0 && ev >= raw
		} else {
			ev < t0 || ev >= raw + duration
		}
	}
}

fn sample_clip_pose(clip: &AnimationClip, time: f32, local_t: &mut [Vec3<f32>], local_r: &mut [Quat<f32>], local_s: &mut [Vec3<f32>]) {
	let node_count = local_t.len();
	for ch in &clip.channels {
		if ch.node_index >= node_count || ch.timestamps.is_empty() {
			continue;
		}
		match ch.path {
			AnimChannelPath::Translation => {
				if let Some(v) = sample_vec3(&ch.timestamps, &ch.values, ch.interpolation, time) {
					local_t[ch.node_index] = v;
				}
			}
			AnimChannelPath::Scale => {
				if let Some(v) = sample_vec3(&ch.timestamps, &ch.values, ch.interpolation, time) {
					local_s[ch.node_index] = v;
				}
			}
			AnimChannelPath::Rotation => {
				if let Some(q) = sample_quat(&ch.timestamps, &ch.values, ch.interpolation, time) {
					local_r[ch.node_index] = q;
				}
			}
		}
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

/// Converts a cooked row-major 3x4 inverse bind matrix into a 4x4 homogeneous matrix.
pub fn mat3x4_to_mat4x4(rows: [[f32; 4]; 3]) -> Mat4x4<f32> {
	Mat4x4::new(
		Vec4::new(rows[0][0], rows[0][1], rows[0][2], rows[0][3]),
		Vec4::new(rows[1][0], rows[1][1], rows[1][2], rows[1][3]),
		Vec4::new(rows[2][0], rows[2][1], rows[2][2], rows[2][3]),
		Vec4::new(0.0, 0.0, 0.0, 1.0),
	)
}


#[cfg(test)]
mod tests {
	use super::*;

	/// One-joint rig with two constant-translation clips: "A" at x = 0 and "B" at x = 10 (1 s each).
	fn test_rig() -> Arc<SkeletonRig> {
		let clip = |name: &str, x: f32| AnimationClip {
			name: name.to_string(),
			duration: 1.0,
			channels: vec![AnimationChannel {
				node_index: 0,
				path: AnimChannelPath::Translation,
				interpolation: AnimInterpolation::Linear,
				timestamps: vec![0.0, 1.0],
				values: vec![x, 0.0, 0.0, x, 0.0, 0.0],
			}],
		};
		let nodes = vec![RigNode {
			name: "root".into(),
			parent: None,
			translation: Vec3::new(0.0, 0.0, 0.0),
			rotation: Quat::IDENTITY,
			scale: Vec3::new(1.0, 1.0, 1.0),
		}];
		let skins = vec![RigSkin {
			name: "skin".into(),
			joint_node_indices: vec![0],
			inverse_bind_matrices: vec![Mat4x4::IDENTITY],
		}];
		Arc::new(SkeletonRig::new(nodes, skins, vec![clip("A", 0.0), clip("B", 10.0)]))
	}

	fn skeleton() -> SkeletonComponent {
		SkeletonComponent::from_matrices(Vec::new())
	}

	fn joint_x(skel: &SkeletonComponent) -> f32 {
		skel.joint_matrices[0].rows[0].w
	}

	#[test]
	fn cross_fade_blends_smoothly_then_settles_on_target() {
		let mut player = AnimationPlayerComponent::new(test_rig(), 0);
		let mut skel = skeleton();
		assert!(player.play("A", true, 1.0));
		player.evaluate(0.1, &mut skel);
		assert!(joint_x(&skel).abs() < 1e-5);

		assert!(player.cross_fade("B", 0.4, true, 1.0));
		assert!(player.is_blending());

		// Halfway through the fade the smoothstep weight is exactly 0.5
		player.evaluate(0.2, &mut skel);
		assert!((joint_x(&skel) - 5.0).abs() < 1e-3, "x = {}", joint_x(&skel));

		let mut last = joint_x(&skel);
		player.evaluate(0.1, &mut skel);
		assert!(joint_x(&skel) > last);
		last = joint_x(&skel);
		assert!(last < 10.0);

		player.evaluate(0.2, &mut skel);
		assert!(!player.is_blending());
		assert!((joint_x(&skel) - 10.0).abs() < 1e-5);
	}

	#[test]
	fn zero_duration_cross_fade_and_same_clip_do_not_blend() {
		let mut player = AnimationPlayerComponent::new(test_rig(), 0);
		let mut skel = skeleton();
		player.play("A", true, 1.0);
		player.evaluate(0.3, &mut skel);

		// Same clip: keeps playhead, only updates speed
		player.cross_fade("A", 0.5, true, 2.0);
		assert!(!player.is_blending());
		assert!((player.time - 0.3).abs() < 1e-6);
		assert_eq!(player.speed, 2.0);

		player.play("B", true, 1.0);
		assert!(!player.is_blending());
		player.evaluate(0.0, &mut skel);
		assert!((joint_x(&skel) - 10.0).abs() < 1e-5);
		assert!(!player.cross_fade("Missing", 0.2, true, 1.0));
	}

	#[test]
	fn events_fire_once_when_crossed_including_loop_wrap() {
		let mut player = AnimationPlayerComponent::new(test_rig(), 0);
		let mut skel = skeleton();
		player.play("A", true, 1.0);
		assert!(player.add_event("A", 0.5, "step"));
		assert!(player.add_event("A", 0.05, "start"));
		assert!(player.add_event("B", 0.5, "other_clip"));
		assert!(!player.add_event("Missing", 0.5, "x"));

		player.evaluate(0.4, &mut skel);
		assert!(player.event_fired("start"));
		assert!(!player.event_fired("step"));

		player.evaluate(0.2, &mut skel); // 0.4 -> 0.6
		assert_eq!(player.fired_events(), ["step".to_string()]);

		player.evaluate(0.1, &mut skel); // cleared on the next evaluation
		assert!(player.fired_events().is_empty());

		player.evaluate(0.4, &mut skel); // 0.7 -> 1.1 wraps to 0.1, crossing "start"
		assert!(player.event_fired("start"));
		assert!(!player.event_fired("other_clip"));
	}

	#[test]
	fn event_crossing_handles_reverse_and_clamped_playback() {
		// Reverse playback on a looping clip wrapping below zero
		assert!(event_crossed(0.1, -0.2, 0.9, 1.0, true));
		assert!(event_crossed(0.5, 0.3, 0.4, 1.0, true));
		assert!(!event_crossed(0.5, 0.3, 0.5, 1.0, true));
		// Non-looping clip clamps at the end and does not wrap
		assert!(event_crossed(0.9, 1.3, 1.0, 1.0, false));
		assert!(!event_crossed(0.9, 1.3, 0.1, 1.0, false));
		// A step longer than the clip crosses every event
		assert!(event_crossed(0.2, 1.5, 0.1, 1.0, true));
	}
}
