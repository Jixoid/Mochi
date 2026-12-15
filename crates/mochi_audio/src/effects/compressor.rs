// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use super::{AudioEffect, EffectDesc, one_pole_coeff};
use crate::{db_to_linear, linear_to_db};


const LIMITER_RATIO: f32 = 1000.0;
const LIMITER_ATTACK_MS: f32 = 0.5;


/// Feed-forward, stereo-linked peak compressor with a soft knee. Also serves as the limiter.
pub struct Compressor {
	sample_rate: f32,
	threshold_db: f32,
	ratio: f32,
	knee_db: f32,
	makeup: f32,
	attack: f32,
	release: f32,
	/// Current gain reduction in dB (>= 0).
	reduction_db: f32,
	hard_ceiling: Option<f32>,
}

impl Compressor {
	pub fn new(sample_rate: f32) -> Self {
		Self {
			sample_rate,
			threshold_db: 0.0,
			ratio: 1.0,
			knee_db: 0.0,
			makeup: 1.0,
			attack: 0.0,
			release: 0.0,
			reduction_db: 0.0,
			hard_ceiling: None,
		}
	}

	pub fn gain_reduction_db(&self) -> f32 {
		self.reduction_db
	}

	/// Static curve: how many dB to reduce a signal at `level_db`.
	fn target_reduction(&self, level_db: f32) -> f32 {
		let over = level_db - self.threshold_db;
		let slope = 1.0 - 1.0 / self.ratio;
		let half_knee = self.knee_db * 0.5;
		if self.knee_db > 0.0 && over.abs() <= half_knee {
			slope * (over + half_knee).powi(2) / (2.0 * self.knee_db)
		} else if over > 0.0 {
			slope * over
		} else {
			0.0
		}
	}
}

impl AudioEffect for Compressor {
	fn process(&mut self, buffer: &mut [f32], channels: usize) {
		if channels == 0 {
			return;
		}
		for frame in buffer.chunks_exact_mut(channels) {
			let peak = frame.iter().fold(0.0f32, |m, s| m.max(s.abs()));
			let target = self.target_reduction(linear_to_db(peak));
			let coeff = if target > self.reduction_db { self.attack } else { self.release };
			self.reduction_db = target + (self.reduction_db - target) * coeff;

			let gain = db_to_linear(-self.reduction_db) * self.makeup;
			for s in frame.iter_mut() {
				*s *= gain;
				if let Some(ceiling) = self.hard_ceiling {
					*s = s.clamp(-ceiling, ceiling);
				}
			}
		}
	}

	fn configure(&mut self, desc: &EffectDesc) {
		match *desc {
			EffectDesc::Compressor {
				threshold_db,
				ratio,
				attack_ms,
				release_ms,
				knee_db,
				makeup_db,
			} => {
				self.threshold_db = threshold_db.clamp(-80.0, 0.0);
				self.ratio = ratio.max(1.0);
				self.knee_db = knee_db.clamp(0.0, 24.0);
				self.makeup = db_to_linear(makeup_db.clamp(-24.0, 24.0));
				self.attack = one_pole_coeff(attack_ms.max(0.0), self.sample_rate);
				self.release = one_pole_coeff(release_ms.max(1.0), self.sample_rate);
				self.hard_ceiling = None;
			}
			EffectDesc::Limiter { ceiling_db, release_ms } => {
				let ceiling_db = ceiling_db.clamp(-24.0, 0.0);
				self.threshold_db = ceiling_db;
				self.ratio = LIMITER_RATIO;
				self.knee_db = 0.0;
				self.makeup = 1.0;
				self.attack = one_pole_coeff(LIMITER_ATTACK_MS, self.sample_rate);
				self.release = one_pole_coeff(release_ms.max(1.0), self.sample_rate);
				// No look-ahead: the clamp catches what the fast attack lets through.
				self.hard_ceiling = Some(db_to_linear(ceiling_db));
			}
			_ => {}
		}
	}

	fn reset(&mut self) {
		self.reduction_db = 0.0;
	}
}
