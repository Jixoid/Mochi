// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::sync::Arc;
use mochi_math::Mat4x4;
use crate::components::SkeletonComponent;
use super::{Pose, SkeletonRig, write_skin_matrices};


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
	// Per-frame scratch, kept to avoid reallocating every evaluation.
	pose: Pose,
	fade_pose: Pose,
	globals: Vec<Mat4x4<f32>>,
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
			pose: Pose::default(),
			fade_pose: Pose::default(),
			globals: Vec::new(),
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

		self.pose.reset_to_bind(&self.rig);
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
			self.pose.sample_clip(clip, self.time);
		}

		if let Some(mut fade) = self.fade.take() {
			fade.elapsed += dt.max(0.0);
			if fade.elapsed < fade.duration
				&& let Some(prev_clip) = self.rig.clips.get(fade.clip)
			{
				if prev_clip.duration > 0.0 {
					fade.time = advance_time(fade.time + dt * fade.speed, prev_clip.duration, fade.looping);
				}
				self.fade_pose.reset_to_bind(&self.rig);
				self.fade_pose.sample_clip(prev_clip, fade.time);

				// Smoothstep weight of the incoming clip
				let x = (fade.elapsed / fade.duration).clamp(0.0, 1.0);
				let w = x * x * (3.0 - 2.0 * x);
				self.fade_pose.blend(&self.pose, w);
				std::mem::swap(&mut self.pose, &mut self.fade_pose);
				self.fade = Some(fade);
			}
		}

		self.pose.compute_globals(&self.rig, &mut self.globals);
		if let Some(ik) = ik {
			crate::ik::apply_ik_constraints(
				&self.rig,
				&self.pose.translations,
				&mut self.pose.rotations,
				&self.pose.scales,
				&mut self.globals,
				ik,
			);
		}
		write_skin_matrices(skin, &self.globals, skeleton);
	}

	/// The local pose produced by the last evaluation, including IK corrections.
	pub fn pose(&self) -> &Pose {
		&self.pose
	}
}

fn advance_time(raw: f32, duration: f32, looping: bool) -> f32 {
	if looping {
		raw.rem_euclid(duration)
	} else {
		raw.clamp(0.0, duration)
	}
}

pub(super) fn event_crossed(t0: f32, raw: f32, ev: f32, duration: f32, looping: bool) -> bool {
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


#[cfg(test)]
mod tests {
	use mochi_math::{Quat, Vec3};
	use crate::animation::{AnimChannelPath, AnimInterpolation, AnimationChannel, AnimationClip, RigNode, RigSkin};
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
