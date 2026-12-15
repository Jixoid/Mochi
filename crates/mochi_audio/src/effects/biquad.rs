// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::f32::consts::PI;
use super::{AudioEffect, EffectDesc, FilterKind, MAX_EQ_BANDS, flush_denormal};


/// Normalized biquad coefficients (RBJ Audio EQ Cookbook), `a0 == 1`.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct BiquadCoeffs {
	pub b0: f32,
	pub b1: f32,
	pub b2: f32,
	pub a1: f32,
	pub a2: f32,
}

impl BiquadCoeffs {
	pub const IDENTITY: Self = Self {
		b0: 1.0,
		b1: 0.0,
		b2: 0.0,
		a1: 0.0,
		a2: 0.0,
	};

	pub fn new(kind: FilterKind, sample_rate: f32, freq_hz: f32, q: f32, gain_db: f32) -> Self {
		let freq = freq_hz.clamp(10.0, sample_rate * 0.49);
		let q = q.max(0.05);
		let w0 = 2.0 * PI * freq / sample_rate;
		let (sin_w, cos_w) = w0.sin_cos();
		let alpha = sin_w / (2.0 * q);
		let a = 10f32.powf(gain_db / 40.0);

		let (b0, b1, b2, a0, a1, a2) = match kind {
			FilterKind::LowPass => {
				let b1 = 1.0 - cos_w;
				(b1 * 0.5, b1, b1 * 0.5, 1.0 + alpha, -2.0 * cos_w, 1.0 - alpha)
			}
			FilterKind::HighPass => {
				let b1 = -(1.0 + cos_w);
				(-b1 * 0.5, b1, -b1 * 0.5, 1.0 + alpha, -2.0 * cos_w, 1.0 - alpha)
			}
			FilterKind::BandPass => (alpha, 0.0, -alpha, 1.0 + alpha, -2.0 * cos_w, 1.0 - alpha),
			FilterKind::Notch => (1.0, -2.0 * cos_w, 1.0, 1.0 + alpha, -2.0 * cos_w, 1.0 - alpha),
			FilterKind::Peak => (
				1.0 + alpha * a,
				-2.0 * cos_w,
				1.0 - alpha * a,
				1.0 + alpha / a,
				-2.0 * cos_w,
				1.0 - alpha / a,
			),
			FilterKind::LowShelf => {
				let sq = 2.0 * a.sqrt() * alpha;
				(
					a * ((a + 1.0) - (a - 1.0) * cos_w + sq),
					2.0 * a * ((a - 1.0) - (a + 1.0) * cos_w),
					a * ((a + 1.0) - (a - 1.0) * cos_w - sq),
					(a + 1.0) + (a - 1.0) * cos_w + sq,
					-2.0 * ((a - 1.0) + (a + 1.0) * cos_w),
					(a + 1.0) + (a - 1.0) * cos_w - sq,
				)
			}
			FilterKind::HighShelf => {
				let sq = 2.0 * a.sqrt() * alpha;
				(
					a * ((a + 1.0) + (a - 1.0) * cos_w + sq),
					-2.0 * a * ((a - 1.0) + (a + 1.0) * cos_w),
					a * ((a + 1.0) + (a - 1.0) * cos_w - sq),
					(a + 1.0) - (a - 1.0) * cos_w + sq,
					2.0 * ((a - 1.0) - (a + 1.0) * cos_w),
					(a + 1.0) - (a - 1.0) * cos_w - sq,
				)
			}
		};

		let inv = 1.0 / a0;
		Self {
			b0: b0 * inv,
			b1: b1 * inv,
			b2: b2 * inv,
			a1: a1 * inv,
			a2: a2 * inv,
		}
	}
}


/// Transposed direct form II state for one channel.
#[derive(Copy, Clone, Debug, Default)]
struct BiquadState {
	z1: f32,
	z2: f32,
}

impl BiquadState {
	#[inline]
	fn tick(&mut self, c: &BiquadCoeffs, x: f32) -> f32 {
		let y = c.b0 * x + self.z1;
		self.z1 = flush_denormal(c.b1 * x - c.a1 * y + self.z2);
		self.z2 = flush_denormal(c.b2 * x - c.a2 * y);
		y
	}
}


/// One biquad stage applied to every channel.
pub struct Biquad {
	coeffs: BiquadCoeffs,
	states: Vec<BiquadState>,
}

impl Biquad {
	pub fn new(channels: usize) -> Self {
		Self {
			coeffs: BiquadCoeffs::IDENTITY,
			states: vec![BiquadState::default(); channels.max(1)],
		}
	}

	pub fn set_coeffs(&mut self, coeffs: BiquadCoeffs) {
		self.coeffs = coeffs;
	}

	pub fn process(&mut self, buffer: &mut [f32], channels: usize) {
		let channels = channels.min(self.states.len());
		if channels == 0 {
			return;
		}
		for frame in buffer.chunks_exact_mut(channels) {
			for (s, state) in frame.iter_mut().zip(&mut self.states) {
				*s = state.tick(&self.coeffs, *s);
			}
		}
	}

	pub fn reset(&mut self) {
		self.states.fill(BiquadState::default());
	}
}


pub struct FilterEffect {
	sample_rate: f32,
	biquad: Biquad,
}

impl FilterEffect {
	pub fn new(sample_rate: f32, channels: usize) -> Self {
		Self {
			sample_rate,
			biquad: Biquad::new(channels),
		}
	}
}

impl AudioEffect for FilterEffect {
	fn process(&mut self, buffer: &mut [f32], channels: usize) {
		self.biquad.process(buffer, channels);
	}

	fn configure(&mut self, desc: &EffectDesc) {
		if let EffectDesc::Filter {
			kind,
			cutoff_hz,
			q,
			gain_db,
		} = *desc
		{
			self.biquad
				.set_coeffs(BiquadCoeffs::new(kind, self.sample_rate, cutoff_hz, q, gain_db));
		}
	}

	fn reset(&mut self) {
		self.biquad.reset();
	}
}


/// Parametric EQ: a cascade of peaking filters; bands at 0 dB are skipped.
pub struct EqEffect {
	sample_rate: f32,
	bands: Vec<Biquad>,
	active: [bool; MAX_EQ_BANDS],
}

impl EqEffect {
	pub fn new(sample_rate: f32, channels: usize) -> Self {
		Self {
			sample_rate,
			bands: (0..MAX_EQ_BANDS).map(|_| Biquad::new(channels)).collect(),
			active: [false; MAX_EQ_BANDS],
		}
	}
}

impl AudioEffect for EqEffect {
	fn process(&mut self, buffer: &mut [f32], channels: usize) {
		for (band, &active) in self.bands.iter_mut().zip(&self.active) {
			if active {
				band.process(buffer, channels);
			}
		}
	}

	fn configure(&mut self, desc: &EffectDesc) {
		let EffectDesc::Eq { bands } = desc else {
			return;
		};
		for i in 0..MAX_EQ_BANDS {
			match bands.get(i) {
				Some(b) if b.gain_db.abs() > 1e-3 => {
					let coeffs = BiquadCoeffs::new(FilterKind::Peak, self.sample_rate, b.freq_hz, b.q, b.gain_db);
					self.bands[i].set_coeffs(coeffs);
					if !self.active[i] {
						self.bands[i].reset();
					}
					self.active[i] = true;
				}
				_ => self.active[i] = false,
			}
		}
	}

	fn reset(&mut self) {
		for band in &mut self.bands {
			band.reset();
		}
	}
}
