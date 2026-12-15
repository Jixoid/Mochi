// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::f32::consts::PI;
use std::sync::Arc;
use mochi_audio::{
	AudioClip, AudioSystem, BusDesc, BusEffect, BusLayout, EffectDesc, EqBand, FilterKind, VoiceParams, default_eq_bands, linear_to_db,
};


const RATE: u32 = 48_000;


fn sine(freq: f32, amplitude: f32, frames: usize) -> Vec<f32> {
	(0..frames)
		.flat_map(|i| {
			let s = (2.0 * PI * freq * i as f32 / RATE as f32).sin() * amplitude;
			[s, s]
		})
		.collect()
}

/// RMS of the left channel over the second half (past filter/envelope settling), in dB.
fn tail_rms_db(buf: &[f32]) -> f32 {
	let left: Vec<f32> = buf.iter().step_by(2).copied().collect();
	let tail = &left[left.len() / 2..];
	let rms = (tail.iter().map(|s| s * s).sum::<f32>() / tail.len() as f32).sqrt();
	linear_to_db(rms)
}

fn run(desc: &EffectDesc, mut buf: Vec<f32>) -> Vec<f32> {
	let mut effect = desc.build(RATE, 2);
	for block in buf.chunks_mut(512) {
		effect.process(block, 2);
	}
	buf
}

fn all_effects() -> Vec<EffectDesc> {
	vec![
		EffectDesc::Filter {
			kind: FilterKind::LowPass,
			cutoff_hz: 800.0,
			q: 0.707,
			gain_db: 0.0,
		},
		EffectDesc::Eq {
			bands: default_eq_bands()
				.into_iter()
				.map(|b| EqBand { gain_db: 4.0, ..b })
				.collect(),
		},
		EffectDesc::Compressor {
			threshold_db: -20.0,
			ratio: 4.0,
			attack_ms: 5.0,
			release_ms: 80.0,
			knee_db: 6.0,
			makeup_db: 0.0,
		},
		EffectDesc::Limiter {
			ceiling_db: -1.0,
			release_ms: 50.0,
		},
		EffectDesc::Delay {
			time_ms: 120.0,
			feedback: 0.5,
			mix: 0.5,
		},
		EffectDesc::Reverb {
			room_size: 0.9,
			damping: 0.3,
			width: 1.0,
			mix: 0.5,
		},
		EffectDesc::Distortion {
			drive_db: 24.0,
			mix: 1.0,
			output_db: 0.0,
		},
	]
}


#[test]
fn low_pass_and_high_pass_separate_frequencies() {
	let lp = EffectDesc::Filter {
		kind: FilterKind::LowPass,
		cutoff_hz: 500.0,
		q: 0.707,
		gain_db: 0.0,
	};
	let hp = EffectDesc::Filter {
		kind: FilterKind::HighPass,
		cutoff_hz: 5000.0,
		q: 0.707,
		gain_db: 0.0,
	};
	let reference = tail_rms_db(&sine(100.0, 0.5, 9600));

	assert!((tail_rms_db(&run(&lp, sine(100.0, 0.5, 9600))) - reference).abs() < 1.0);
	assert!(tail_rms_db(&run(&lp, sine(10_000.0, 0.5, 9600))) < reference - 20.0);
	assert!((tail_rms_db(&run(&hp, sine(12_000.0, 0.5, 9600))) - reference).abs() < 1.0);
	assert!(tail_rms_db(&run(&hp, sine(200.0, 0.5, 9600))) < reference - 20.0);
}

#[test]
fn eq_band_boosts_its_center_frequency() {
	let eq = EffectDesc::Eq {
		bands: vec![EqBand {
			freq_hz: 1000.0,
			gain_db: 6.0,
			q: 1.0,
		}],
	};
	let dry = tail_rms_db(&sine(1000.0, 0.25, 9600));
	let wet = tail_rms_db(&run(&eq, sine(1000.0, 0.25, 9600)));
	assert!((wet - dry - 6.0).abs() < 0.5, "expected +6 dB, got {:+.2} dB", wet - dry);
}

#[test]
fn compressor_reduces_level_above_threshold_by_ratio() {
	// 0 dBFS peak sine, threshold -20, ratio 4 -> peak lands at -20 + 20/4 = -15 dBFS.
	let comp = EffectDesc::Compressor {
		threshold_db: -20.0,
		ratio: 4.0,
		attack_ms: 1.0,
		release_ms: 200.0,
		knee_db: 0.0,
		makeup_db: 0.0,
	};
	let out = run(&comp, sine(200.0, 1.0, 48_000));
	let peak = out[out.len() / 2..].iter().fold(0.0f32, |m, s| m.max(s.abs()));
	let peak_db = linear_to_db(peak);
	assert!((peak_db + 15.0).abs() < 1.5, "expected ~-15 dBFS peak, got {peak_db:.2}");
}

#[test]
fn limiter_never_exceeds_ceiling() {
	let lim = EffectDesc::Limiter {
		ceiling_db: -6.0,
		release_ms: 50.0,
	};
	let out = run(&lim, sine(300.0, 2.0, 9600));
	let ceiling = mochi_audio::db_to_linear(-6.0);
	assert!(out.iter().all(|s| s.abs() <= ceiling + 1e-6));
}

#[test]
fn delay_echoes_an_impulse_with_feedback() {
	let delay = EffectDesc::Delay {
		time_ms: 10.0,
		feedback: 0.5,
		mix: 1.0,
	};
	let mut input = vec![0.0f32; 2 * 2000];
	input[0] = 1.0;
	let out = run(&delay, input);
	let left: Vec<f32> = out.iter().step_by(2).copied().collect();
	assert_eq!(left[0], 0.0, "fully wet delay must not pass the dry impulse");
	assert!((left[480] - 1.0).abs() < 1e-6, "first echo at 10 ms");
	assert!((left[960] - 0.5).abs() < 1e-6, "second echo scaled by feedback");
}

#[test]
fn reverb_tail_decays() {
	let reverb = EffectDesc::Reverb {
		room_size: 0.5,
		damping: 0.5,
		width: 1.0,
		mix: 1.0,
	};
	let mut input = vec![0.0f32; 2 * RATE as usize * 2];
	input[0] = 1.0;
	input[1] = 1.0;
	let out = run(&reverb, input);
	let energy = |from: usize, to: usize| out[from * 2..to * 2].iter().map(|s| s * s).sum::<f32>();
	let early = energy(2_000, 12_000);
	let late = energy(60_000, 70_000);
	assert!(early > 1e-6, "reverb produced no tail");
	assert!(late < early * 0.1, "tail is not decaying: early {early}, late {late}");
}

#[test]
fn distortion_is_bounded() {
	let dist = EffectDesc::Distortion {
		drive_db: 40.0,
		mix: 1.0,
		output_db: 0.0,
	};
	let out = run(&dist, sine(100.0, 10.0, 4800));
	assert!(out.iter().all(|s| s.abs() <= 1.0));
}

#[test]
fn effects_are_silent_on_silence_and_never_produce_nan() {
	let mut seed = 0x2545_f491u32;
	let mut noise = || {
		seed ^= seed << 13;
		seed ^= seed >> 17;
		seed ^= seed << 5;
		seed as f32 / u32::MAX as f32 * 2.0 - 1.0
	};
	for desc in all_effects() {
		let silent = run(&desc, vec![0.0; 9600]);
		assert!(silent.iter().all(|s| *s == 0.0), "{} not silent on silence", desc.kind_name());

		let noisy = run(&desc, (0..48_000).map(|_| noise()).collect());
		assert!(noisy.iter().all(|s| s.is_finite()), "{} produced non-finite output", desc.kind_name());
	}
}

#[test]
fn effect_descriptors_round_trip_through_ron() {
	let bus = BusDesc {
		effects: all_effects().into_iter().map(BusEffect::new).collect(),
		..BusDesc::new("FX")
	};
	let text = ron::to_string(&bus).unwrap();
	let back: BusDesc = ron::from_str(&text).unwrap();
	assert_eq!(bus, back);

	let minimal: BusDesc = ron::from_str("(name: \"Echo\", effects: [(effect: Delay(time_ms: 300.0))])").unwrap();
	assert!(minimal.effects[0].enabled);
	assert!(matches!(minimal.effects[0].effect, EffectDesc::Delay { feedback, .. } if feedback > 0.0));
}

#[test]
fn bus_effects_apply_and_reconfigure_at_runtime() {
	let layout = BusLayout {
		buses: vec![
			BusDesc::new("Master"),
			BusDesc {
				effects: vec![BusEffect::new(EffectDesc::Distortion {
					drive_db: 0.0,
					mix: 0.0,
					output_db: -6.0206,
				})],
				..BusDesc::new("SFX")
			},
		],
	};
	let (mut system, mut mixer) = AudioSystem::headless(RATE, 2, layout);
	let sfx = system.bus_index("SFX").unwrap();
	let clip = Arc::new(AudioClip::new(RATE, 1, vec![0.8; 1024]));
	system.play(
		clip,
		VoiceParams {
			looping: true,
			bus: sfx,
			..Default::default()
		},
	);

	let mut settle = |system: &mut AudioSystem| {
		system.update();
		let mut buf = vec![0.0f32; 128];
		mixer.process(&mut buf, 64);
		mixer.process(&mut buf, 64);
		buf[126]
	};
	assert!((settle(&mut system) - 0.4).abs() < 1e-4);

	// Same kind: in-place reconfigure.
	let louder = BusEffect::new(EffectDesc::Distortion {
		drive_db: 0.0,
		mix: 0.0,
		output_db: 0.0,
	});
	assert!(system.set_bus_effect("SFX", 0, louder));
	assert!((settle(&mut system) - 0.8).abs() < 1e-4);

	// Disabled effects are bypassed; removal rebuilds the graph.
	let mut bypassed = system.bus_effects("SFX").unwrap()[0].clone();
	bypassed.enabled = false;
	bypassed.effect = EffectDesc::Distortion {
		drive_db: 0.0,
		mix: 0.0,
		output_db: -40.0,
	};
	assert!(system.set_bus_effect("SFX", 0, bypassed));
	assert!((settle(&mut system) - 0.8).abs() < 1e-4);

	assert!(system.remove_bus_effect("SFX", 0));
	assert!(system.bus_effects("SFX").unwrap().is_empty());
	assert!(system.add_bus_effect(
		"Master",
		BusEffect::new(EffectDesc::Limiter {
			ceiling_db: -6.0206,
			release_ms: 50.0,
		})
	));
	assert!(settle(&mut system) <= 0.5 + 1e-4);
}

#[test]
fn every_listed_param_can_be_set_by_name() {
	for kind in EffectDesc::KIND_NAMES {
		let mut desc = EffectDesc::default_for(kind).unwrap();
		assert_eq!(desc.kind_name(), kind);
		for p in desc.clone().params() {
			let target = (p.min + p.max) * 0.5;
			assert!(desc.set_param(&p.name, target), "{kind}.{} not settable", p.name);
			let now = desc.params().into_iter().find(|q| q.name == p.name).unwrap();
			assert_eq!(now.value, target, "{kind}.{} did not change", p.name);
		}
		assert!(!desc.set_param("no_such_param", 1.0));
		assert!(!desc.set_param(&desc.params()[0].name.clone(), f32::NAN));
	}

	let mut filter = EffectDesc::default_for("Filter").unwrap();
	assert!(filter.set_param("kind", FilterKind::HighShelf.index() as f32));
	assert!(matches!(filter, EffectDesc::Filter { kind: FilterKind::HighShelf, .. }));
	assert!(!filter.set_param("kind", 99.0));
}

#[test]
fn attenuation_models_are_monotonic_and_silent_past_max() {
	use mochi_audio::Attenuation;
	for model in [Attenuation::Linear, Attenuation::Inverse, Attenuation::InverseSquare] {
		assert_eq!(model.gain(0.5, 1.0, 50.0), 1.0);
		assert_eq!(model.gain(50.0, 1.0, 50.0), 0.0);
		let mut prev = 1.0;
		for d in 1..50 {
			let g = model.gain(d as f32, 1.0, 50.0);
			assert!(g <= prev + 1e-6, "{model:?} not monotonic at {d}");
			prev = g;
		}
	}
	assert!(Attenuation::Inverse.gain(10.0, 1.0, 50.0) > Attenuation::InverseSquare.gain(10.0, 1.0, 50.0));
	assert_eq!(Attenuation::None.gain(500.0, 1.0, 50.0), 1.0);
}
