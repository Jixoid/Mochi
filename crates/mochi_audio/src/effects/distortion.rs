// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use super::{AudioEffect, EffectDesc};
use crate::db_to_linear;


/// `tanh` waveshaper with dry/wet mix.
pub struct Distortion {
	drive: f32,
	mix: f32,
	output: f32,
}

impl Distortion {
	pub fn new() -> Self {
		Self {
			drive: 1.0,
			mix: 0.0,
			output: 1.0,
		}
	}
}

impl Default for Distortion {
	fn default() -> Self {
		Self::new()
	}
}

impl AudioEffect for Distortion {
	fn process(&mut self, buffer: &mut [f32], _channels: usize) {
		let (wet, dry) = (self.mix, 1.0 - self.mix);
		for s in buffer.iter_mut() {
			let shaped = (*s * self.drive).tanh();
			*s = (*s * dry + shaped * wet) * self.output;
		}
	}

	fn configure(&mut self, desc: &EffectDesc) {
		if let EffectDesc::Distortion { drive_db, mix, output_db } = *desc {
			self.drive = db_to_linear(drive_db.clamp(0.0, 48.0));
			self.mix = mix.clamp(0.0, 1.0);
			self.output = db_to_linear(output_db.clamp(-48.0, 12.0));
		}
	}

	fn reset(&mut self) {}
}
