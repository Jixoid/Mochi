// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use std::sync::Arc;
use mochi_math::Vec3;
use crate::AudioClip;


#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum SourceState {
	Stopped,
	Playing,
	Paused,
}

pub struct AudioSource {
	clip: Option<Arc<AudioClip>>,
	cursor: f64,
	state: SourceState,
	looping: bool,
	pub position: Vec3<f32>,
	pub volume: f32,
	pub pitch: f32,
	pub min_distance: f32,
	pub max_distance: f32,
}

impl AudioSource {
	pub fn new() -> Self {
		Self {
			clip: None,
			cursor: 0.0,
			state: SourceState::Stopped,
			looping: false,
			position: Vec3::ZERO,
			volume: 1.0,
			pitch: 1.0,
			min_distance: 1.0,
			max_distance: 100.0,
		}
	}

	pub fn with_clip(clip: Arc<AudioClip>) -> Self {
		let mut source = Self::new();
		source.bind_clip(clip);
		source
	}

	pub fn bind_clip(&mut self, clip: Arc<AudioClip>) {
		self.clip = Some(clip);
		self.cursor = 0.0;
	}

	pub fn clip(&self) -> Option<&Arc<AudioClip>> {
		self.clip.as_ref()
	}

	pub fn state(&self) -> SourceState {
		self.state
	}

	pub fn is_playing(&self) -> bool {
		self.state == SourceState::Playing
	}

	pub fn is_paused(&self) -> bool {
		self.state == SourceState::Paused
	}

	pub fn is_stopped(&self) -> bool {
		self.state == SourceState::Stopped
	}

	pub fn play(&mut self) {
		self.state = SourceState::Playing;
	}

	pub fn pause(&mut self) {
		self.state = SourceState::Paused;
	}

	pub fn stop(&mut self) {
		self.state = SourceState::Stopped;
		self.cursor = 0.0;
	}

	pub fn set_looping(&mut self, looping: bool) {
		self.looping = looping;
	}

	pub fn is_looping(&self) -> bool {
		self.looping
	}

	pub fn set_volume(&mut self, volume: f32) {
		self.volume = volume.max(0.0);
	}

	pub fn set_pitch(&mut self, pitch: f32) {
		self.pitch = pitch.clamp(0.05, 8.0);
	}

	pub fn set_position(&mut self, position: impl Into<Vec3<f32>>) {
		self.position = position.into();
	}

	pub fn set_distance_range(&mut self, min: f32, max: f32) {
		self.min_distance = min.max(0.0);
		self.max_distance = max.max(self.min_distance);
	}

	pub fn mix_frames(&mut self, mix_buffer: &mut [f32], frame_count: u32, vol_l: f32, vol_r: f32) -> u32 {
		self.mix_frames_resampled(mix_buffer, frame_count, 48000, 2, vol_l, vol_r)
	}

	pub fn mix_frames_resampled(
		&mut self,
		mix_buffer: &mut [f32],
		frame_count: u32,
		output_sample_rate: u32,
		output_channels: u16,
		vol_l: f32,
		vol_r: f32,
	) -> u32 {
		if self.state != SourceState::Playing {
			return 0;
		}

		let clip = match &self.clip {
			Some(c) => c,
			None => return 0,
		};

		let total_frames = clip.frame_count();
		let src_channels = clip.channels as usize;
		let out_channels = (output_channels as usize).max(1);
		if total_frames == 0 || src_channels == 0 || output_sample_rate == 0 {
			return 0;
		}

		let rate_ratio = if clip.sample_rate > 0 {
			clip.sample_rate as f64 / output_sample_rate as f64
		} else {
			1.0
		};
		let step = (rate_ratio * (self.pitch.clamp(0.05, 8.0) as f64)).max(1e-4);

		let max_buffer_frames = mix_buffer.len() / out_channels;
		let target_frames = (frame_count as usize).min(max_buffer_frames);
		let total_f = total_frames as f64;
		let mut frames_mixed = 0usize;

		for out_frame in 0..target_frames {
			if self.cursor >= total_f {
				if self.looping {
					self.cursor %= total_f;
				} else {
					self.stop();
					break;
				}
			}

			let idx0 = (self.cursor as usize).min(total_frames - 1);
			let idx1 = if idx0 + 1 < total_frames {
				idx0 + 1
			} else if self.looping {
				0
			} else {
				idx0
			};
			let frac = (self.cursor - idx0 as f64) as f32;

			let (l0, r0) = sample_stereo_downmix(&clip.pcm_data, idx0, src_channels);
			let (l1, r1) = sample_stereo_downmix(&clip.pcm_data, idx1, src_channels);
			let sample_l = l0 + (l1 - l0) * frac;
			let sample_r = r0 + (r1 - r0) * frac;

			let out_base = out_frame * out_channels;
			if out_channels == 1 {
				mix_buffer[out_base] += (sample_l * vol_l + sample_r * vol_r) * 0.5;
			} else {
				mix_buffer[out_base] += sample_l * vol_l;
				mix_buffer[out_base + 1] += sample_r * vol_r;
			}

			self.cursor += step;
			frames_mixed += 1;

			if self.cursor >= total_f {
				if self.looping {
					self.cursor %= total_f;
				} else {
					self.stop();
					break;
				}
			}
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
			// Center channel (index 2) mixes equally into L and R at -3 dB (~0.707)
			if ch >= 3 {
				let center = pcm[base + 2] * std::f32::consts::FRAC_1_SQRT_2;
				left += center;
				right += center;
			}
			// Additional surround pairs (skip LFE at index 3)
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

impl Default for AudioSource {
	fn default() -> Self {
		Self::new()
	}
}
