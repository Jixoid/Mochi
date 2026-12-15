// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::sync::Arc;
use serde::{Deserialize, Serialize};
use mochi_math::Vec3;
use crate::AudioClip;


/// Distance attenuation model for spatial voices. All models reach silence at `max_distance`.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Attenuation {
	/// Panning only, no distance falloff.
	None,
	/// Linear from full volume at `min_distance` to silence at `max_distance`.
	#[default]
	Linear,
	/// Physically motivated `min / d` falloff, faded out over the last 10% of the range.
	Inverse,
	/// Steeper `(min / d)²` falloff, faded out over the last 10% of the range.
	InverseSquare,
}

impl Attenuation {
	pub fn gain(self, distance: f32, min_distance: f32, max_distance: f32) -> f32 {
		if distance >= max_distance && self != Self::None {
			return 0.0;
		}
		if distance <= min_distance {
			return 1.0;
		}
		let edge_fade = || {
			let fade_len = (max_distance * 0.1).max(1e-4);
			((max_distance - distance) / fade_len).clamp(0.0, 1.0)
		};
		match self {
			Self::None => 1.0,
			Self::Linear => {
				let range = max_distance - min_distance;
				if range > 1e-4 { (1.0 - (distance - min_distance) / range).clamp(0.0, 1.0) } else { 1.0 }
			}
			Self::Inverse => min_distance.max(1e-4) / distance * edge_fade(),
			Self::InverseSquare => (min_distance.max(1e-4) / distance).powi(2) * edge_fade(),
		}
	}
}


#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum VoiceState {
	Stopped,
	Playing,
	Paused,
}

/// Playback parameters of a voice, set from the game thread.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct VoiceParams {
	pub volume: f32,
	pub pitch: f32,
	pub looping: bool,
	/// When false the voice ignores position/listener and plays centered at full volume.
	pub spatial: bool,
	pub position: Vec3<f32>,
	pub min_distance: f32,
	pub max_distance: f32,
	pub attenuation: Attenuation,
	pub bus: usize,
}

impl Default for VoiceParams {
	fn default() -> Self {
		Self {
			volume: 1.0,
			pitch: 1.0,
			looping: false,
			spatial: false,
			position: Vec3::ZERO,
			min_distance: 1.0,
			max_distance: 100.0,
			attenuation: Attenuation::Linear,
			bus: 0,
		}
	}
}

impl VoiceParams {
	pub fn sanitized(mut self) -> Self {
		self.volume = self.volume.max(0.0);
		self.pitch = self.pitch.clamp(0.05, 8.0);
		self.min_distance = self.min_distance.max(0.0);
		self.max_distance = self.max_distance.max(self.min_distance);
		self
	}
}


/// A playing instance of a clip. Lives on the audio thread once submitted to the mixer.
pub struct Voice {
	clip: Arc<AudioClip>,
	cursor: f64,
	state: VoiceState,
	pub params: VoiceParams,
	last_gain: Option<(f32, f32)>,
}

impl Voice {
	pub fn new(clip: Arc<AudioClip>, params: VoiceParams) -> Self {
		Self {
			clip,
			cursor: 0.0,
			state: VoiceState::Stopped,
			params: params.sanitized(),
			last_gain: None,
		}
	}

	pub fn clip(&self) -> &Arc<AudioClip> {
		&self.clip
	}

	pub fn state(&self) -> VoiceState {
		self.state
	}

	pub fn is_playing(&self) -> bool {
		self.state == VoiceState::Playing
	}

	pub fn play(&mut self) {
		self.state = VoiceState::Playing;
	}

	pub fn pause(&mut self) {
		self.state = VoiceState::Paused;
	}

	pub fn stop(&mut self) {
		self.state = VoiceState::Stopped;
		self.cursor = 0.0;
		self.last_gain = None;
	}

	/// Advances playback without producing output.
	pub fn advance(&mut self, frame_count: u32, output_sample_rate: u32) {
		self.last_gain = None;
		let total_frames = self.clip.frame_count();
		if self.state != VoiceState::Playing || output_sample_rate == 0 {
			return;
		}
		if total_frames == 0 {
			self.stop();
			return;
		}
		let rate_ratio = self.clip.sample_rate.max(1) as f64 / output_sample_rate as f64;
		self.cursor += rate_ratio * self.params.pitch.clamp(0.05, 8.0) as f64 * frame_count as f64;
		let total_f = total_frames as f64;
		if self.cursor >= total_f {
			if self.params.looping {
				self.cursor %= total_f;
			} else {
				self.stop();
			}
		}
	}

	/// Mixes with a constant per-channel gain.
	pub fn mix_frames_resampled(
		&mut self,
		mix_buffer: &mut [f32],
		frame_count: u32,
		output_sample_rate: u32,
		output_channels: u16,
		vol_l: f32,
		vol_r: f32,
	) -> u32 {
		self.last_gain = Some((vol_l, vol_r));
		self.mix_ramped(mix_buffer, frame_count, output_sample_rate, output_channels, (vol_l, vol_r))
	}

	/// Mixes while ramping linearly from the previous block's gain to `target`, so gain changes do not click.
	pub fn mix_ramped(
		&mut self,
		mix_buffer: &mut [f32],
		frame_count: u32,
		output_sample_rate: u32,
		output_channels: u16,
		target: (f32, f32),
	) -> u32 {
		let start = self.last_gain.unwrap_or(target);
		self.last_gain = Some(target);

		if self.state != VoiceState::Playing {
			return 0;
		}

		let clip = Arc::clone(&self.clip);
		let total_frames = clip.frame_count();
		let src_channels = clip.channels as usize;
		let out_channels = (output_channels as usize).max(1);
		if total_frames == 0 || src_channels == 0 || output_sample_rate == 0 {
			self.stop();
			return 0;
		}

		let rate_ratio = if clip.sample_rate > 0 {
			clip.sample_rate as f64 / output_sample_rate as f64
		} else {
			1.0
		};
		let step = (rate_ratio * self.params.pitch.clamp(0.05, 8.0) as f64).max(1e-4);

		let target_frames = (frame_count as usize).min(mix_buffer.len() / out_channels);
		let inv_frames = if target_frames > 0 { 1.0 / target_frames as f32 } else { 0.0 };
		let total_f = total_frames as f64;
		let looping = self.params.looping;
		let mut frames_mixed = 0usize;

		for out_frame in 0..target_frames {
			if self.cursor >= total_f {
				if looping {
					self.cursor %= total_f;
				} else {
					self.stop();
					break;
				}
			}

			let idx0 = (self.cursor as usize).min(total_frames - 1);
			let idx1 = if idx0 + 1 < total_frames {
				idx0 + 1
			} else if looping {
				0
			} else {
				idx0
			};
			let frac = (self.cursor - idx0 as f64) as f32;

			let (l0, r0) = sample_stereo_downmix(&clip.pcm_data, idx0, src_channels);
			let (l1, r1) = sample_stereo_downmix(&clip.pcm_data, idx1, src_channels);
			let sample_l = l0 + (l1 - l0) * frac;
			let sample_r = r0 + (r1 - r0) * frac;

			let t = out_frame as f32 * inv_frames;
			let gain_l = start.0 + (target.0 - start.0) * t;
			let gain_r = start.1 + (target.1 - start.1) * t;

			let out_base = out_frame * out_channels;
			if out_channels == 1 {
				mix_buffer[out_base] += (sample_l * gain_l + sample_r * gain_r) * 0.5;
			} else {
				mix_buffer[out_base] += sample_l * gain_l;
				mix_buffer[out_base + 1] += sample_r * gain_r;
			}

			self.cursor += step;
			frames_mixed += 1;
		}

		if !looping && self.cursor >= total_f {
			self.stop();
		}

		frames_mixed as u32
	}
}

/// Extracts or downmixes a single frame of an arbitrary channel count (mono, stereo, 5.1, 7.1, ...) into `(L, R)`.
#[inline]
fn sample_stereo_downmix(pcm: &[f32], frame_idx: usize, channels: usize) -> (f32, f32) {
	let base = frame_idx * channels;
	match channels {
		1 => {
			let s = pcm[base];
			(s, s)
		}
		2 => (pcm[base], pcm[base + 1]),
		// Standard surround layout: FL(0), FR(1), C(2), LFE(3), RL(4), RR(5), ...
		ch => {
			let mut left = pcm[base];
			let mut right = pcm[base + 1];
			if ch >= 3 {
				let center = pcm[base + 2] * std::f32::consts::FRAC_1_SQRT_2;
				left += center;
				right += center;
			}
			// Remaining surround pairs, skipping LFE at index 3.
			let mut c = 4;
			while c < ch {
				if c + 1 < ch {
					left += pcm[base + c] * 0.5;
					right += pcm[base + c + 1] * 0.5;
					c += 2;
				} else {
					let mono = pcm[base + c] * 0.5;
					left += mono;
					right += mono;
					c += 1;
				}
			}
			(left, right)
		}
	}
}
