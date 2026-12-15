// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use super::{AudioEffect, EffectDesc, flush_denormal};


pub const MAX_DELAY_MS: f32 = 2000.0;


/// Feedback echo with a fixed-size line per channel, sized for [`MAX_DELAY_MS`] up front.
pub struct Delay {
	sample_rate: f32,
	lines: Vec<Vec<f32>>,
	write: usize,
	delay_samples: usize,
	feedback: f32,
	mix: f32,
}

impl Delay {
	pub fn new(sample_rate: f32, channels: usize) -> Self {
		let len = (MAX_DELAY_MS * 0.001 * sample_rate).ceil() as usize + 1;
		Self {
			sample_rate,
			lines: vec![vec![0.0; len]; channels.max(1)],
			write: 0,
			delay_samples: 1,
			feedback: 0.0,
			mix: 0.0,
		}
	}
}

impl AudioEffect for Delay {
	fn process(&mut self, buffer: &mut [f32], channels: usize) {
		let channels = channels.min(self.lines.len());
		if channels == 0 {
			return;
		}
		let len = self.lines[0].len();
		let (wet, dry) = (self.mix, 1.0 - self.mix);

		for frame in buffer.chunks_exact_mut(channels) {
			let read = (self.write + len - self.delay_samples) % len;
			for (s, line) in frame.iter_mut().zip(&mut self.lines) {
				let delayed = line[read];
				line[self.write] = flush_denormal(*s + delayed * self.feedback);
				*s = *s * dry + delayed * wet;
			}
			self.write = (self.write + 1) % len;
		}
	}

	fn configure(&mut self, desc: &EffectDesc) {
		if let EffectDesc::Delay { time_ms, feedback, mix } = *desc {
			let len = self.lines.first().map_or(1, Vec::len);
			let samples = (time_ms.clamp(1.0, MAX_DELAY_MS) * 0.001 * self.sample_rate).round() as usize;
			self.delay_samples = samples.clamp(1, len - 1);
			self.feedback = feedback.clamp(0.0, 0.95);
			self.mix = mix.clamp(0.0, 1.0);
		}
	}

	fn reset(&mut self) {
		for line in &mut self.lines {
			line.fill(0.0);
		}
		self.write = 0;
	}
}
