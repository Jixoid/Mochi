// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::sync::Arc;
use mochi_audio::{AudioClip, AudioSystem, BusDesc, BusLayout, Listener, Mixer, Voice, VoiceParams, VoiceState};
use mochi_math::Vec3;


fn constant_clip(value: f32, frames: usize) -> Arc<AudioClip> {
	Arc::new(AudioClip::new(48_000, 1, vec![value; frames]))
}

fn looping(bus: usize) -> VoiceParams {
	VoiceParams {
		looping: true,
		bus,
		..Default::default()
	}
}

fn layout(buses: &[(&str, Option<&str>)]) -> BusLayout {
	BusLayout {
		buses: buses
			.iter()
			.map(|(name, parent)| BusDesc {
				parent: parent.map(str::to_string),
				..BusDesc::new(*name)
			})
			.collect(),
	}
}

/// Runs two blocks so gain ramps settle, returns the left sample of the last frame.
fn settled_left(system: &mut AudioSystem, mixer: &mut Mixer) -> f32 {
	system.update();
	let mut buf = vec![0.0f32; 64];
	mixer.process(&mut buf, 32);
	mixer.process(&mut buf, 32);
	system.update();
	buf[62]
}


#[test]
fn voice_pitch_and_sample_rate_resampling() {
	// 24 kHz clip on a 48 kHz device at pitch 1.0 -> step = 0.5 source frames per output frame.
	let samples: Vec<f32> = (0..100).map(|i| i as f32 / 100.0).collect();
	let clip = Arc::new(AudioClip::new(24_000, 1, samples));
	let mut voice = Voice::new(clip, VoiceParams::default());
	voice.play();

	let mut out = vec![0.0f32; 20];
	voice.mix_frames_resampled(&mut out, 10, 48_000, 2, 1.0, 1.0);
	assert!((out[0] - 0.0).abs() < 1e-5);
	assert!((out[2] - 0.005).abs() < 1e-5);
	assert!((out[4] - 0.01).abs() < 1e-5);
	assert!((out[2] - out[3]).abs() < 1e-6);

	voice.stop();
	voice.params.pitch = 2.0;
	voice.play();
	out.fill(0.0);
	voice.mix_frames_resampled(&mut out, 10, 48_000, 2, 1.0, 1.0);
	assert!((out[2] - 0.01).abs() < 1e-5);
	assert!((out[4] - 0.02).abs() < 1e-5);
}

#[test]
fn voice_downmixes_5_1_surround_instead_of_silence() {
	let mut samples = Vec::new();
	for _ in 0..4 {
		samples.extend_from_slice(&[0.4, 0.2, 0.6, 0.0, 0.2, 0.2]);
	}
	let clip = Arc::new(AudioClip::new(48_000, 6, samples));
	let mut voice = Voice::new(clip, VoiceParams::default());
	voice.play();

	let mut out = vec![0.0f32; 8];
	voice.mix_frames_resampled(&mut out, 4, 48_000, 2, 1.0, 1.0);
	assert!(out[0] > 0.5, "expected audible left downmix, got {}", out[0]);
	assert!(out[1] > 0.3, "expected audible right downmix, got {}", out[1]);
	assert!(out[0] > out[1]);
}

#[test]
fn mixer_sums_voices_and_clamps_output() {
	let (mut system, mut mixer) = AudioSystem::headless(48_000, 2, BusLayout::default());
	let clip = constant_clip(0.9, 16);
	system.play(clip.clone(), VoiceParams::default());
	system.play(clip, VoiceParams::default());
	system.update();

	let mut buf = vec![0.0f32; 8];
	mixer.process(&mut buf, 4);
	for &v in &buf {
		assert!((v - 1.0).abs() < 1e-6, "expected clamped 1.0, got {v}");
	}
}

#[test]
fn non_spatial_voice_ignores_listener_distance() {
	let (mut system, mut mixer) = AudioSystem::headless(48_000, 2, BusLayout::default());
	system.set_listener(Listener {
		position: Vec3::new(500.0, 0.0, 0.0),
		..Listener::new()
	});
	system.play(constant_clip(0.5, 256), looping(0));
	assert!((settled_left(&mut system, &mut mixer) - 0.5).abs() < 1e-5);
}

#[test]
fn spatial_voice_beyond_max_distance_is_silent() {
	let (mut system, mut mixer) = AudioSystem::headless(48_000, 2, BusLayout::default());
	let params = VoiceParams {
		spatial: true,
		position: Vec3::new(0.0, 0.0, -500.0),
		..looping(0)
	};
	system.play(constant_clip(0.5, 256), params);
	assert_eq!(settled_left(&mut system, &mut mixer), 0.0);
}

#[test]
fn bus_volume_applies_through_nested_buses() {
	let l = layout(&[("Master", None), ("World", None), ("Steps", Some("World"))]);
	let (mut system, mut mixer) = AudioSystem::headless(48_000, 2, l);
	let steps = system.bus_index("Steps").unwrap();
	system.play(constant_clip(0.8, 256), looping(steps));

	let half_db = -6.020_6;
	assert!(system.set_bus_volume_db("World", half_db));
	assert!(system.set_bus_volume_db("Steps", half_db));
	assert!((settled_left(&mut system, &mut mixer) - 0.2).abs() < 1e-4);

	let (peak_l, peak_r) = system.bus_peak("Steps").unwrap();
	assert!(peak_l > 0.39 && peak_r > 0.39, "Steps meter should read ~0.4, got {peak_l}/{peak_r}");
}

#[test]
fn bus_mute_silences_and_solo_isolates() {
	let (mut system, mut mixer) = AudioSystem::headless(48_000, 2, BusLayout::default());
	let music = system.bus_index("Music").unwrap();
	let sfx = system.bus_index("SFX").unwrap();
	system.play(constant_clip(0.2, 256), looping(music));
	system.play(constant_clip(0.3, 256), looping(sfx));
	assert!((settled_left(&mut system, &mut mixer) - 0.5).abs() < 1e-5);

	system.set_bus_solo("SFX", true);
	assert!((settled_left(&mut system, &mut mixer) - 0.3).abs() < 1e-5);

	system.set_bus_solo("SFX", false);
	system.set_bus_mute("Music", true);
	assert!((settled_left(&mut system, &mut mixer) - 0.3).abs() < 1e-5);

	system.set_bus_mute("Master", true);
	assert_eq!(settled_left(&mut system, &mut mixer), 0.0);
}

#[test]
fn finished_voices_free_their_slot_and_stale_handles_stay_stopped() {
	let (mut system, mut mixer) = AudioSystem::headless(48_000, 2, BusLayout::default());
	let first = system.play(constant_clip(0.5, 4), VoiceParams::default());
	assert_eq!(system.voice_state(first), VoiceState::Playing);
	system.update();

	let mut buf = vec![0.0f32; 16];
	mixer.process(&mut buf, 8);
	system.update();
	assert_eq!(system.voice_state(first), VoiceState::Stopped);
	assert_eq!(system.voice_count(), 0);
	assert_eq!(mixer.voice_count(), 0);

	let second = system.play(constant_clip(0.5, 64), VoiceParams::default());
	assert_ne!(first, second);
	system.stop(first);
	system.update();
	mixer.process(&mut buf, 8);
	assert_eq!(system.voice_state(second), VoiceState::Playing);
	assert_eq!(mixer.voice_count(), 1);
}

#[test]
fn pause_and_resume_keep_the_voice() {
	let (mut system, mut mixer) = AudioSystem::headless(48_000, 2, BusLayout::default());
	let h = system.play(constant_clip(0.5, 256), looping(0));
	system.pause(h);
	assert_eq!(settled_left(&mut system, &mut mixer), 0.0);
	assert_eq!(system.voice_state(h), VoiceState::Paused);

	system.resume(h);
	assert!((settled_left(&mut system, &mut mixer) - 0.5).abs() < 1e-5);
}

#[test]
fn bus_layout_change_keeps_voices_on_their_bus_by_name() {
	let (mut system, mut mixer) = AudioSystem::headless(48_000, 2, BusLayout::default());
	let sfx = system.bus_index("SFX").unwrap();
	let h = system.play(constant_clip(0.5, 256), looping(sfx));

	system.set_bus_layout(layout(&[("Master", None), ("SFX", None), ("Ambience", None)]));
	let new_sfx = system.bus_index("SFX").unwrap();
	assert_ne!(sfx, new_sfx);
	assert_eq!(system.voice_params(h).unwrap().bus, new_sfx);

	system.set_bus_mute("SFX", true);
	assert_eq!(settled_left(&mut system, &mut mixer), 0.0);
}

#[test]
fn bus_layout_resolves_master_duplicates_and_cycles() {
	let l = layout(&[("A", Some("B")), ("B", Some("A")), ("Master", None), ("A", None), ("C", Some("Missing"))]);
	let resolved = l.resolve();
	let names: Vec<&str> = resolved.buses.iter().map(|b| b.name.as_str()).collect();
	assert_eq!(names, ["Master", "A", "B", "C"]);
	assert_eq!(resolved.parents[0], None);
	assert_eq!(resolved.parents[3], Some(0));

	// Every bus must reach Master in a bounded number of steps.
	for start in 0..resolved.len() {
		let mut cur = Some(start);
		let mut steps = 0;
		while let Some(c) = cur {
			cur = resolved.parents[c];
			steps += 1;
			assert!(steps <= resolved.len(), "cycle left in resolved layout");
		}
	}
}
