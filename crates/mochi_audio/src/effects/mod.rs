// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


mod biquad;
mod compressor;
mod delay;
mod distortion;
mod reverb;

pub use biquad::*;
pub use compressor::*;
pub use delay::*;
pub use distortion::*;
pub use reverb::*;

use serde::{Deserialize, Serialize};


/// Upper bound for EQ bands; keeps the runtime EQ allocation-free when reconfigured.
pub const MAX_EQ_BANDS: usize = 10;


#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FilterKind {
	LowPass,
	HighPass,
	BandPass,
	Notch,
	Peak,
	LowShelf,
	HighShelf,
}

#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EqBand {
	pub freq_hz: f32,
	pub gain_db: f32,
	pub q: f32,
}

impl Default for EqBand {
	fn default() -> Self {
		Self {
			freq_hz: 1000.0,
			gain_db: 0.0,
			q: 1.0,
		}
	}
}

pub fn default_eq_bands() -> Vec<EqBand> {
	[32.0, 100.0, 320.0, 1000.0, 3200.0, 10000.0]
		.into_iter()
		.map(|freq_hz| EqBand {
			freq_hz,
			..Default::default()
		})
		.collect()
}


#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum EffectDesc {
	Filter {
		#[serde(default = "d_filter_kind")]
		kind: FilterKind,
		#[serde(default = "d_cutoff")]
		cutoff_hz: f32,
		#[serde(default = "d_q")]
		q: f32,
		#[serde(default)]
		gain_db: f32,
	},
	Eq {
		#[serde(default = "default_eq_bands")]
		bands: Vec<EqBand>,
	},
	Compressor {
		#[serde(default = "d_threshold")]
		threshold_db: f32,
		#[serde(default = "d_ratio")]
		ratio: f32,
		#[serde(default = "d_attack")]
		attack_ms: f32,
		#[serde(default = "d_release")]
		release_ms: f32,
		#[serde(default = "d_knee")]
		knee_db: f32,
		#[serde(default)]
		makeup_db: f32,
	},
	Limiter {
		#[serde(default = "d_ceiling")]
		ceiling_db: f32,
		#[serde(default = "d_release")]
		release_ms: f32,
	},
	Delay {
		#[serde(default = "d_delay_time")]
		time_ms: f32,
		#[serde(default = "d_feedback")]
		feedback: f32,
		#[serde(default = "d_mix")]
		mix: f32,
	},
	Reverb {
		#[serde(default = "d_room")]
		room_size: f32,
		#[serde(default = "d_damping")]
		damping: f32,
		#[serde(default = "d_full")]
		width: f32,
		#[serde(default = "d_mix")]
		mix: f32,
	},
	Distortion {
		#[serde(default = "d_drive")]
		drive_db: f32,
		#[serde(default = "d_full")]
		mix: f32,
		#[serde(default)]
		output_db: f32,
	},
}

fn d_filter_kind() -> FilterKind {
	FilterKind::LowPass
}
fn d_cutoff() -> f32 {
	1000.0
}
fn d_q() -> f32 {
	std::f32::consts::FRAC_1_SQRT_2
}
fn d_threshold() -> f32 {
	-18.0
}
fn d_ratio() -> f32 {
	4.0
}
fn d_attack() -> f32 {
	10.0
}
fn d_release() -> f32 {
	100.0
}
fn d_knee() -> f32 {
	6.0
}
fn d_ceiling() -> f32 {
	-0.3
}
fn d_delay_time() -> f32 {
	250.0
}
fn d_feedback() -> f32 {
	0.35
}
fn d_mix() -> f32 {
	0.3
}
fn d_room() -> f32 {
	0.6
}
fn d_damping() -> f32 {
	0.5
}
fn d_full() -> f32 {
	1.0
}
fn d_drive() -> f32 {
	12.0
}

impl EffectDesc {
	pub fn kind_name(&self) -> &'static str {
		match self {
			Self::Filter { .. } => "Filter",
			Self::Eq { .. } => "Eq",
			Self::Compressor { .. } => "Compressor",
			Self::Limiter { .. } => "Limiter",
			Self::Delay { .. } => "Delay",
			Self::Reverb { .. } => "Reverb",
			Self::Distortion { .. } => "Distortion",
		}
	}

	pub fn same_kind(&self, other: &Self) -> bool {
		std::mem::discriminant(self) == std::mem::discriminant(other)
	}

	/// Builds the runtime effect. Allocates; call off the audio thread.
	pub fn build(&self, sample_rate: u32, channels: usize) -> Box<dyn AudioEffect> {
		let sample_rate = sample_rate.max(8000) as f32;
		let channels = channels.max(1);
		let mut effect: Box<dyn AudioEffect> = match self {
			Self::Filter { .. } => Box::new(FilterEffect::new(sample_rate, channels)),
			Self::Eq { .. } => Box::new(EqEffect::new(sample_rate, channels)),
			Self::Compressor { .. } | Self::Limiter { .. } => Box::new(Compressor::new(sample_rate)),
			Self::Delay { .. } => Box::new(Delay::new(sample_rate, channels)),
			Self::Reverb { .. } => Box::new(Reverb::new(sample_rate)),
			Self::Distortion { .. } => Box::new(Distortion::new()),
		};
		effect.configure(self);
		effect
	}
}


#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BusEffect {
	pub effect: EffectDesc,
	#[serde(default = "d_enabled")]
	pub enabled: bool,
}

fn d_enabled() -> bool {
	true
}

impl BusEffect {
	pub fn new(effect: EffectDesc) -> Self {
		Self { effect, enabled: true }
	}
}


/// A DSP stage on a bus. `process` and `configure` run on the audio thread and must not allocate.
pub trait AudioEffect: Send {
	/// Processes interleaved samples in place.
	fn process(&mut self, buffer: &mut [f32], channels: usize);

	/// Applies new parameters without clearing internal state. Ignores descriptors of another kind.
	fn configure(&mut self, desc: &EffectDesc);

	/// Clears internal state (filter history, delay lines, envelopes).
	fn reset(&mut self);
}


#[inline]
pub(crate) fn flush_denormal(x: f32) -> f32 {
	if x.abs() < 1e-20 { 0.0 } else { x }
}

/// Per-sample coefficient of a one-pole smoother reaching ~63% of a step in `ms`.
#[inline]
pub(crate) fn one_pole_coeff(ms: f32, sample_rate: f32) -> f32 {
	if ms <= 0.0 {
		0.0
	} else {
		(-1.0 / (ms * 0.001 * sample_rate)).exp()
	}
}
