// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use super::{AudioEffect, EffectDesc, flush_denormal};


// Freeverb tunings at 44.1 kHz.
const COMB_TUNINGS: [usize; 8] = [1116, 1188, 1277, 1356, 1422, 1491, 1557, 1617];
const ALLPASS_TUNINGS: [usize; 4] = [556, 441, 341, 225];
const STEREO_SPREAD: usize = 23;
const FIXED_GAIN: f32 = 0.015;
const SCALE_WET: f32 = 3.0;
const SCALE_DAMP: f32 = 0.4;
const SCALE_ROOM: f32 = 0.28;
const OFFSET_ROOM: f32 = 0.7;
const ALLPASS_FEEDBACK: f32 = 0.5;


struct Comb {
	buffer: Vec<f32>,
	index: usize,
	store: f32,
}

impl Comb {
	fn new(len: usize) -> Self {
		Self {
			buffer: vec![0.0; len.max(1)],
			index: 0,
			store: 0.0,
		}
	}

	#[inline]
	fn tick(&mut self, input: f32, feedback: f32, damp: f32) -> f32 {
		let out = self.buffer[self.index];
		self.store = flush_denormal(out * (1.0 - damp) + self.store * damp);
		self.buffer[self.index] = flush_denormal(input + self.store * feedback);
		self.index = (self.index + 1) % self.buffer.len();
		out
	}

	fn clear(&mut self) {
		self.buffer.fill(0.0);
		self.store = 0.0;
	}
}


struct Allpass {
	buffer: Vec<f32>,
	index: usize,
}

impl Allpass {
	fn new(len: usize) -> Self {
		Self {
			buffer: vec![0.0; len.max(1)],
			index: 0,
		}
	}

	#[inline]
	fn tick(&mut self, input: f32) -> f32 {
		let buffered = self.buffer[self.index];
		self.buffer[self.index] = flush_denormal(input + buffered * ALLPASS_FEEDBACK);
		self.index = (self.index + 1) % self.buffer.len();
		buffered - input
	}

	fn clear(&mut self) {
		self.buffer.fill(0.0);
	}
}


/// Freeverb (Schroeder/Moorer): 8 damped combs + 4 allpasses per side, mono in, stereo out.
pub struct Reverb {
	combs: [Vec<Comb>; 2],
	allpasses: [Vec<Allpass>; 2],
	feedback: f32,
	damp: f32,
	wet1: f32,
	wet2: f32,
	dry: f32,
}

impl Reverb {
	pub fn new(sample_rate: f32) -> Self {
		let scale = sample_rate / 44_100.0;
		let len = |base: usize, spread: usize| ((base + spread) as f32 * scale).round() as usize;
		let combs = |spread| COMB_TUNINGS.iter().map(|&t| Comb::new(len(t, spread))).collect();
		let allpasses = |spread| ALLPASS_TUNINGS.iter().map(|&t| Allpass::new(len(t, spread))).collect();
		Self {
			combs: [combs(0), combs(STEREO_SPREAD)],
			allpasses: [allpasses(0), allpasses(STEREO_SPREAD)],
			feedback: 0.0,
			damp: 0.0,
			wet1: 0.0,
			wet2: 0.0,
			dry: 1.0,
		}
	}

	#[inline]
	fn side(&mut self, side: usize, input: f32) -> f32 {
		let mut out = 0.0;
		for comb in &mut self.combs[side] {
			out += comb.tick(input, self.feedback, self.damp);
		}
		for ap in &mut self.allpasses[side] {
			out = ap.tick(out);
		}
		out
	}
}

impl AudioEffect for Reverb {
	fn process(&mut self, buffer: &mut [f32], channels: usize) {
		if channels == 0 {
			return;
		}
		for frame in buffer.chunks_exact_mut(channels) {
			let (in_l, in_r) = if channels == 1 { (frame[0], frame[0]) } else { (frame[0], frame[1]) };
			let input = (in_l + in_r) * FIXED_GAIN;
			let out_l = self.side(0, input);
			let out_r = self.side(1, input);

			let wet_l = out_l * self.wet1 + out_r * self.wet2;
			let wet_r = out_r * self.wet1 + out_l * self.wet2;
			if channels == 1 {
				frame[0] = in_l * self.dry + (wet_l + wet_r) * 0.5;
			} else {
				frame[0] = in_l * self.dry + wet_l;
				frame[1] = in_r * self.dry + wet_r;
			}
		}
	}

	fn configure(&mut self, desc: &EffectDesc) {
		if let EffectDesc::Reverb {
			room_size,
			damping,
			width,
			mix,
		} = *desc
		{
			let mix = mix.clamp(0.0, 1.0);
			let width = width.clamp(0.0, 1.0);
			let wet = mix * SCALE_WET;
			self.feedback = room_size.clamp(0.0, 1.0) * SCALE_ROOM + OFFSET_ROOM;
			self.damp = damping.clamp(0.0, 1.0) * SCALE_DAMP;
			self.wet1 = wet * (width * 0.5 + 0.5);
			self.wet2 = wet * ((1.0 - width) * 0.5);
			self.dry = 1.0 - mix;
		}
	}

	fn reset(&mut self) {
		for side in &mut self.combs {
			side.iter_mut().for_each(Comb::clear);
		}
		for side in &mut self.allpasses {
			side.iter_mut().for_each(Allpass::clear);
		}
	}
}
