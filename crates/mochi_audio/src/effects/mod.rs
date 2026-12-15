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

impl FilterKind {
	pub const ALL: [Self; 7] = [
		Self::LowPass,
		Self::HighPass,
		Self::BandPass,
		Self::Notch,
		Self::Peak,
		Self::LowShelf,
		Self::HighShelf,
	];

	pub fn name(self) -> &'static str {
		match self {
			Self::LowPass => "LowPass",
			Self::HighPass => "HighPass",
			Self::BandPass => "BandPass",
			Self::Notch => "Notch",
			Self::Peak => "Peak",
			Self::LowShelf => "LowShelf",
			Self::HighShelf => "HighShelf",
		}
	}

	pub fn index(self) -> usize {
		Self::ALL.iter().position(|k| *k == self).unwrap_or(0)
	}
}


/// A numeric effect parameter, for generic editors and scripting.
#[derive(Clone, Debug, PartialEq)]
pub struct EffectParam {
	pub name: String,
	pub value: f32,
	pub min: f32,
	pub max: f32,
	pub step: f32,
	pub suffix: &'static str,
}

fn param(name: impl Into<String>, value: f32, (min, max, step): (f32, f32, f32), suffix: &'static str) -> EffectParam {
	EffectParam {
		name: name.into(),
		value,
		min,
		max,
		step,
		suffix,
	}
}

const R_FREQ: (f32, f32, f32) = (20.0, 20_000.0, 10.0);
const R_Q: (f32, f32, f32) = (0.1, 10.0, 0.05);
const R_GAIN: (f32, f32, f32) = (-24.0, 24.0, 0.5);
const R_UNIT: (f32, f32, f32) = (0.0, 1.0, 0.01);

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
	pub const KIND_NAMES: [&'static str; 7] = ["Filter", "Eq", "Compressor", "Limiter", "Delay", "Reverb", "Distortion"];

	/// The effect with its serde defaults (same as an empty `Kind()` in RON).
	pub fn default_for(kind_name: &str) -> Option<Self> {
		Some(match kind_name {
			"Filter" => Self::Filter {
				kind: d_filter_kind(),
				cutoff_hz: d_cutoff(),
				q: d_q(),
				gain_db: 0.0,
			},
			"Eq" => Self::Eq { bands: default_eq_bands() },
			"Compressor" => Self::Compressor {
				threshold_db: d_threshold(),
				ratio: d_ratio(),
				attack_ms: d_attack(),
				release_ms: d_release(),
				knee_db: d_knee(),
				makeup_db: 0.0,
			},
			"Limiter" => Self::Limiter {
				ceiling_db: d_ceiling(),
				release_ms: d_release(),
			},
			"Delay" => Self::Delay {
				time_ms: d_delay_time(),
				feedback: d_feedback(),
				mix: d_mix(),
			},
			"Reverb" => Self::Reverb {
				room_size: d_room(),
				damping: d_damping(),
				width: d_full(),
				mix: d_mix(),
			},
			"Distortion" => Self::Distortion {
				drive_db: d_drive(),
				mix: d_full(),
				output_db: 0.0,
			},
			_ => return None,
		})
	}

	/// Numeric parameters. A filter's `kind` is not listed; set it with `set_param("kind", FilterKind index)`.
	pub fn params(&self) -> Vec<EffectParam> {
		match self {
			Self::Filter { cutoff_hz, q, gain_db, .. } => vec![
				param("cutoff_hz", *cutoff_hz, R_FREQ, " Hz"),
				param("q", *q, R_Q, ""),
				param("gain_db", *gain_db, R_GAIN, " dB"),
			],
			Self::Eq { bands } => bands
				.iter()
				.enumerate()
				.flat_map(|(i, b)| {
					[
						param(format!("band{i}.freq_hz"), b.freq_hz, R_FREQ, " Hz"),
						param(format!("band{i}.gain_db"), b.gain_db, R_GAIN, " dB"),
						param(format!("band{i}.q"), b.q, R_Q, ""),
					]
				})
				.collect(),
			Self::Compressor {
				threshold_db,
				ratio,
				attack_ms,
				release_ms,
				knee_db,
				makeup_db,
			} => vec![
				param("threshold_db", *threshold_db, (-80.0, 0.0, 0.5), " dB"),
				param("ratio", *ratio, (1.0, 20.0, 0.1), ":1"),
				param("attack_ms", *attack_ms, (0.0, 200.0, 0.5), " ms"),
				param("release_ms", *release_ms, (1.0, 2000.0, 5.0), " ms"),
				param("knee_db", *knee_db, (0.0, 24.0, 0.5), " dB"),
				param("makeup_db", *makeup_db, R_GAIN, " dB"),
			],
			Self::Limiter { ceiling_db, release_ms } => vec![
				param("ceiling_db", *ceiling_db, (-24.0, 0.0, 0.1), " dB"),
				param("release_ms", *release_ms, (1.0, 2000.0, 5.0), " ms"),
			],
			Self::Delay { time_ms, feedback, mix } => vec![
				param("time_ms", *time_ms, (1.0, delay::MAX_DELAY_MS, 1.0), " ms"),
				param("feedback", *feedback, (0.0, 0.95, 0.01), ""),
				param("mix", *mix, R_UNIT, ""),
			],
			Self::Reverb {
				room_size,
				damping,
				width,
				mix,
			} => vec![
				param("room_size", *room_size, R_UNIT, ""),
				param("damping", *damping, R_UNIT, ""),
				param("width", *width, R_UNIT, ""),
				param("mix", *mix, R_UNIT, ""),
			],
			Self::Distortion { drive_db, mix, output_db } => vec![
				param("drive_db", *drive_db, (0.0, 48.0, 0.5), " dB"),
				param("mix", *mix, R_UNIT, ""),
				param("output_db", *output_db, (-48.0, 12.0, 0.5), " dB"),
			],
		}
	}

	/// Sets a parameter by the name `params()` reports. Returns false for unknown names.
	pub fn set_param(&mut self, name: &str, value: f32) -> bool {
		if !value.is_finite() {
			return false;
		}
		let slot: &mut f32 = match (self, name) {
			(Self::Filter { kind, .. }, "kind") => {
				let Some(k) = FilterKind::ALL.get(value.max(0.0) as usize) else {
					return false;
				};
				*kind = *k;
				return true;
			}
			(Self::Filter { cutoff_hz, .. }, "cutoff_hz") => cutoff_hz,
			(Self::Filter { q, .. }, "q") => q,
			(Self::Filter { gain_db, .. }, "gain_db") => gain_db,
			(Self::Eq { bands }, name) => {
				let Some((band, field)) = name.strip_prefix("band").and_then(|r| r.split_once('.')) else {
					return false;
				};
				let Some(b) = band.parse::<usize>().ok().and_then(|i| bands.get_mut(i)) else {
					return false;
				};
				match field {
					"freq_hz" => &mut b.freq_hz,
					"gain_db" => &mut b.gain_db,
					"q" => &mut b.q,
					_ => return false,
				}
			}
			(Self::Compressor { threshold_db, .. }, "threshold_db") => threshold_db,
			(Self::Compressor { ratio, .. }, "ratio") => ratio,
			(Self::Compressor { attack_ms, .. }, "attack_ms") => attack_ms,
			(Self::Compressor { release_ms, .. }, "release_ms") => release_ms,
			(Self::Compressor { knee_db, .. }, "knee_db") => knee_db,
			(Self::Compressor { makeup_db, .. }, "makeup_db") => makeup_db,
			(Self::Limiter { ceiling_db, .. }, "ceiling_db") => ceiling_db,
			(Self::Limiter { release_ms, .. }, "release_ms") => release_ms,
			(Self::Delay { time_ms, .. }, "time_ms") => time_ms,
			(Self::Delay { feedback, .. }, "feedback") => feedback,
			(Self::Delay { mix, .. }, "mix") => mix,
			(Self::Reverb { room_size, .. }, "room_size") => room_size,
			(Self::Reverb { damping, .. }, "damping") => damping,
			(Self::Reverb { width, .. }, "width") => width,
			(Self::Reverb { mix, .. }, "mix") => mix,
			(Self::Distortion { drive_db, .. }, "drive_db") => drive_db,
			(Self::Distortion { mix, .. }, "mix") => mix,
			(Self::Distortion { output_db, .. }, "output_db") => output_db,
			_ => return false,
		};
		*slot = value;
		true
	}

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
