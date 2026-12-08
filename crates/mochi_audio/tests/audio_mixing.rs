// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use std::sync::{Arc, Mutex};
use mochi_audio::{AudioClip, AudioSource, Mixer};


#[test]
fn audio_source_pitch_and_sample_rate_resampling() {
	// 100-frame ramp at 24000 Hz, played on a 48000 Hz device at pitch 1.0 -> step = 0.5 frames/output frame
	let samples: Vec<f32> = (0..100).map(|i| i as f32 / 100.0).collect();
	let clip = Arc::new(AudioClip::new(24_000, 1, samples));
	let mut src = AudioSource::with_clip(clip);
	src.play();

	let mut out = vec![0.0f32; 20]; // 10 stereo frames
	src.mix_frames_resampled(&mut out, 10, 48_000, 2, 1.0, 1.0);

	// Frame 0 reads sample 0.0, Frame 1 reads sample 0.5 -> linear interp 0.005, Frame 2 reads sample 1.0 -> 0.01
	assert!((out[0] - 0.0).abs() < 1e-5);
	assert!((out[2] - 0.005).abs() < 1e-5);
	assert!((out[4] - 0.01).abs() < 1e-5);
	// Both L and R equal for centered mono
	assert!((out[2] - out[3]).abs() < 1e-6);

	// Now double pitch (2.0): on 48kHz device with 24kHz clip, effective step = 1.0
	src.stop();
	src.set_pitch(2.0);
	src.play();
	out.fill(0.0);
	src.mix_frames_resampled(&mut out, 10, 48_000, 2, 1.0, 1.0);
	assert!((out[0] - 0.0).abs() < 1e-5);
	assert!((out[2] - 0.01).abs() < 1e-5);
	assert!((out[4] - 0.02).abs() < 1e-5);
}

#[test]
fn audio_source_downmixes_5_1_surround_instead_of_silence() {
	// 6 channels (FL, FR, C, LFE, RL, RR) for 4 frames
	let mut samples = Vec::new();
	for _ in 0..4 {
		samples.extend_from_slice(&[0.4, 0.2, 0.6, 0.0, 0.2, 0.2]);
	}
	let clip = Arc::new(AudioClip::new(48_000, 6, samples));
	let mut src = AudioSource::with_clip(clip);
	src.play();

	let mut out = vec![0.0f32; 8]; // 4 stereo frames
	src.mix_frames_resampled(&mut out, 4, 48_000, 2, 1.0, 1.0);

	// Must produce audible non-zero stereo output with L > R (since FL=0.4 > FR=0.2)
	assert!(out[0] > 0.5, "expected audible left downmix, got {}", out[0]);
	assert!(out[1] > 0.3, "expected audible right downmix, got {}", out[1]);
	assert!(out[0] > out[1], "left channel should be louder than right");
}

#[test]
fn mixer_processes_active_sources_and_clamps_output() {
	let mut mixer = Mixer::with_output_format(48_000, 2);
	let clip = Arc::new(AudioClip::new(48_000, 1, vec![0.9; 16]));
	let s1 = Arc::new(Mutex::new(AudioSource::with_clip(clip.clone())));
	let s2 = Arc::new(Mutex::new(AudioSource::with_clip(clip)));
	s1.lock().unwrap().play();
	s2.lock().unwrap().play();
	mixer.add_source(s1);
	mixer.add_source(s2);

	let mut buf = vec![0.0f32; 8];
	mixer.process(&mut buf, 4);
	// 0.9 + 0.9 = 1.8 -> clamped to 1.0
	for &v in &buf {
		assert!((v - 1.0).abs() < 1e-6, "expected clamped 1.0, got {v}");
	}
}
