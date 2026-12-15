// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::sync::Arc;
use std::time::{Duration, Instant};
use mochi_audio::{AudioClip, AudioSystem, BusLayout, Mixer, StreamSource, VoiceHandle, VoiceParams, VoiceState};


const RATE: u32 = 48_000;


/// 16-bit PCM WAV with the given per-channel samples.
fn wav(sample_rate: u32, channels: u16, samples: &[i16]) -> Vec<u8> {
	let data_len = (samples.len() * 2) as u32;
	let mut out = Vec::new();
	out.extend_from_slice(b"RIFF");
	out.extend_from_slice(&(36 + data_len).to_le_bytes());
	out.extend_from_slice(b"WAVEfmt ");
	out.extend_from_slice(&16u32.to_le_bytes());
	out.extend_from_slice(&1u16.to_le_bytes());
	out.extend_from_slice(&channels.to_le_bytes());
	out.extend_from_slice(&sample_rate.to_le_bytes());
	out.extend_from_slice(&(sample_rate * channels as u32 * 2).to_le_bytes());
	out.extend_from_slice(&(channels * 2).to_le_bytes());
	out.extend_from_slice(&16u16.to_le_bytes());
	out.extend_from_slice(b"data");
	out.extend_from_slice(&data_len.to_le_bytes());
	for s in samples {
		out.extend_from_slice(&s.to_le_bytes());
	}
	out
}

fn memory(bytes: Vec<u8>) -> StreamSource {
	StreamSource::Memory {
		bytes: Arc::from(bytes),
		extension: Some("wav".into()),
	}
}

/// Mixes in small blocks (letting the decoder thread run) until `done` or a timeout; returns the left channel.
fn run_until(
	system: &mut AudioSystem,
	mixer: &mut Mixer,
	max_frames: usize,
	mut done: impl FnMut(&AudioSystem) -> bool,
) -> Vec<f32> {
	let deadline = Instant::now() + Duration::from_secs(5);
	let mut left = Vec::new();
	let mut buf = vec![0.0f32; 512];
	while left.len() < max_frames && Instant::now() < deadline {
		system.update();
		if done(system) {
			break;
		}
		mixer.process(&mut buf, 256);
		left.extend(buf.iter().step_by(2).copied());
		std::thread::sleep(Duration::from_micros(200));
	}
	left
}

fn audible(left: &[f32]) -> usize {
	left.iter().filter(|s| s.abs() > 1e-4).count()
}


#[test]
fn streamed_wav_plays_every_frame_then_releases_the_voice() {
	let (mut system, mut mixer) = AudioSystem::headless(RATE, 2, BusLayout::default());
	let h = system.play_stream(memory(wav(RATE, 1, &[16384; 4800])), VoiceParams::default());

	let left = run_until(&mut system, &mut mixer, RATE as usize * 2, |s| s.voice_state(h) == VoiceState::Stopped);
	assert_eq!(system.voice_state(h), VoiceState::Stopped, "stream never finished");
	let n = audible(&left);
	assert!((4798..=4800).contains(&n), "expected ~4800 audible frames, got {n}");
	assert!(left.iter().filter(|s| s.abs() > 1e-4).all(|s| (s - 0.5).abs() < 1e-3));
	assert_eq!(mixer.voice_count(), 0);
}

#[test]
fn streamed_audio_matches_the_decoded_clip() {
	let samples: Vec<i16> = (0..2000).map(|i| ((i as f32 * 0.05).sin() * 12000.0) as i16).collect();
	let bytes = wav(RATE, 1, &samples);
	let clip = Arc::new(AudioClip::from_memory(&bytes).unwrap());

	let (mut a, mut ma) = AudioSystem::headless(RATE, 2, BusLayout::default());
	let ha = a.play(clip, VoiceParams::default());
	let clip_out = run_until(&mut a, &mut ma, 4000, |s| s.voice_state(ha) == VoiceState::Stopped);

	let (mut b, mut mb) = AudioSystem::headless(RATE, 2, BusLayout::default());
	let hb = b.play_stream(memory(bytes), VoiceParams::default());
	let stream_out = run_until(&mut b, &mut mb, RATE as usize, |s| s.voice_state(hb) == VoiceState::Stopped);

	// The stream may start a few blocks later; compare from the first audible sample.
	let first = |v: &[f32]| v.iter().position(|s| s.abs() > 1e-4).unwrap();
	let (ca, sb) = (&clip_out[first(&clip_out)..], &stream_out[first(&stream_out)..]);
	for i in 0..1900 {
		assert!((ca[i] - sb[i]).abs() < 1e-4, "frame {i}: clip {} vs stream {}", ca[i], sb[i]);
	}
}

#[test]
fn looping_stream_keeps_playing_and_stops_on_request() {
	let (mut system, mut mixer) = AudioSystem::headless(RATE, 2, BusLayout::default());
	let params = VoiceParams {
		looping: true,
		..Default::default()
	};
	let h = system.play_stream(memory(wav(RATE, 1, &[8192; 480])), params);

	let left = run_until(&mut system, &mut mixer, 9600, |_| false);
	assert_eq!(system.voice_state(h), VoiceState::Playing);
	assert!(audible(&left) > 4800, "looping 10 ms clip should cover most of 200 ms");

	system.stop(h);
	system.update();
	let mut buf = vec![0.0f32; 512];
	mixer.process(&mut buf, 256);
	assert!(buf.iter().all(|s| *s == 0.0));
	assert_eq!(mixer.voice_count(), 0);
}

#[test]
fn stereo_stream_at_other_rate_is_resampled() {
	// 24 kHz stereo, L = 0.25, R = -0.25: twice as many output frames, channels preserved.
	let samples: Vec<i16> = (0..2400).flat_map(|_| [8192i16, -8192]).collect();
	let (mut system, mut mixer) = AudioSystem::headless(RATE, 2, BusLayout::default());
	let h = system.play_stream(memory(wav(24_000, 2, &samples)), VoiceParams::default());

	let deadline = Instant::now() + Duration::from_secs(5);
	let (mut audible_frames, mut buf) = (0usize, vec![0.0f32; 512]);
	while system.voice_state(h) != VoiceState::Stopped && Instant::now() < deadline {
		system.update();
		mixer.process(&mut buf, 256);
		for frame in buf.as_chunks::<2>().0 {
			if frame[0].abs() > 1e-4 {
				assert!((frame[0] - 0.25).abs() < 1e-3 && (frame[1] + 0.25).abs() < 1e-3);
				audible_frames += 1;
			}
		}
		std::thread::sleep(Duration::from_micros(200));
	}
	assert!((4796..=4800).contains(&audible_frames), "expected ~4800 frames at 48 kHz, got {audible_frames}");
}

#[test]
fn unreadable_streams_end_quietly() {
	let (mut system, mut mixer) = AudioSystem::headless(RATE, 2, BusLayout::default());
	let garbage = system.play_stream(memory(b"definitely not audio".to_vec()), VoiceParams::default());
	let missing = system.play_stream(StreamSource::File("/nonexistent/mochi/music.ogg".into()), VoiceParams::default());

	let finished = |s: &AudioSystem, h: VoiceHandle| s.voice_state(h) == VoiceState::Stopped;
	let left = run_until(&mut system, &mut mixer, RATE as usize, |s| finished(s, garbage) && finished(s, missing));
	assert!(finished(&system, garbage) && finished(&system, missing));
	assert_eq!(audible(&left), 0);
}

#[test]
fn file_stream_reads_from_disk() {
	let dir = std::env::temp_dir().join(format!("mochi_stream_test_{}", std::process::id()));
	std::fs::create_dir_all(&dir).unwrap();
	let path = dir.join("tone.wav");
	std::fs::write(&path, wav(RATE, 1, &[16384; 960])).unwrap();

	let (mut system, mut mixer) = AudioSystem::headless(RATE, 2, BusLayout::default());
	let h = system.play_stream(StreamSource::File(path), VoiceParams::default());
	let left = run_until(&mut system, &mut mixer, RATE as usize, |s| s.voice_state(h) == VoiceState::Stopped);
	assert!((958..=960).contains(&audible(&left)));
	let _ = std::fs::remove_dir_all(dir);
}
