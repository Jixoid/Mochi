/*
	This file is part of QAOS

	This file is licensed under the GNU General Public License version 3 (GPL3).

	You should have received a copy of the GNU General Public License
	along with QAOS. If not, see <https://www.gnu.org/licenses/>.

	Copyright (c) 2025-2026 by Kadir Aydın.
*/


use std::sync::{Arc, Mutex};
use mochi_ahi::{AhiResult, Device, DeviceBuilder};
use mochi_except::*;
use crate::{AudioClip, AudioSource, Listener, Mixer};


pub struct AudioSystem {
	device: Box<dyn Device>,
	mixer: Arc<Mutex<Mixer>>,
}

impl AudioSystem {
	pub fn new(builder: &dyn DeviceBuilder, app_name: &str, major: u16, minor: u16, patch: u16) -> AhiResult<Self> {
		let device = builder.new(app_name, major, minor, patch)?;
		Ok(Self::from_device(device))
	}

	pub fn from_device(mut device: Box<dyn Device>) -> Self {
		let mixer = Arc::new(Mutex::new(Mixer::new()));

		let mixer_cb = Arc::clone(&mixer);
		device.set_callback(Box::new(move |output, frame_count| {
			if let Ok(mut m) = mixer_cb.lock() {
				m.process(output, frame_count);
			}
		}));

		let started = device.start();
		if started {
			mochi_log!("Audio device started successfully");
		} else {
			mochi_error!("Failed to start audio device!");
		}

		Self { device, mixer }
	}

	pub fn device(&self) -> &dyn Device {
		self.device.as_ref()
	}

	pub fn device_mut(&mut self) -> &mut dyn Device {
		self.device.as_mut()
	}

	pub fn mixer(&self) -> &Arc<Mutex<Mixer>> {
		&self.mixer
	}

	pub fn set_master_volume(&self, volume: f32) {
		if let Ok(mut mixer) = self.mixer.lock() {
			mixer.set_master_volume(volume);
		}
	}

	pub fn master_volume(&self) -> f32 {
		self.mixer.lock().map_or(1.0, |m| m.master_volume())
	}

	pub fn set_listener(&self, listener: Listener) {
		if let Ok(mut mixer) = self.mixer.lock() {
			mixer.set_listener(listener);
		}
	}

	pub fn set_listener_transform(
		&self,
		position: impl Into<mochi_math::Vec3<f32>>,
		forward: impl Into<mochi_math::Vec3<f32>>,
		up: impl Into<mochi_math::Vec3<f32>>,
	) {
		if let Ok(mut mixer) = self.mixer.lock() {
			mixer.set_listener(Listener {
				position: position.into(),
				forward: forward.into(),
				up: up.into(),
			});
		}
	}

	pub fn create_source(&self, clip: Option<Arc<AudioClip>>) -> Arc<Mutex<AudioSource>> {
		let mut source = AudioSource::new();
		if let Some(c) = clip {
			source.bind_clip(c);
		}
		let source_arc = Arc::new(Mutex::new(source));

		if let Ok(mut mixer) = self.mixer.lock() {
			mixer.add_source(Arc::clone(&source_arc));
		}

		source_arc
	}

	pub fn play_one_shot(&self, clip: Arc<AudioClip>, volume: f32) -> Arc<Mutex<AudioSource>> {
		let mut source = AudioSource::new();
		source.bind_clip(clip);
		source.set_volume(volume);
		source.play();

		let source_arc = Arc::new(Mutex::new(source));

		if let Ok(mut mixer) = self.mixer.lock() {
			mixer.add_source(Arc::clone(&source_arc));
		}

		source_arc
	}

	pub fn play_one_shot_3d(&self, clip: Arc<AudioClip>, position: impl Into<mochi_math::Vec3<f32>>, volume: f32) -> Arc<Mutex<AudioSource>> {
		let mut source = AudioSource::new();
		source.bind_clip(clip);
		source.set_position(position.into());
		source.set_volume(volume);
		source.play();

		let source_arc = Arc::new(Mutex::new(source));

		if let Ok(mut mixer) = self.mixer.lock() {
			mixer.add_source(Arc::clone(&source_arc));
		}

		source_arc
	}

	pub fn update(&self) {
		if let Ok(mut mixer) = self.mixer.lock() {
			mixer.remove_stopped_sources();
		}
	}
}


#[cfg(test)]
mod tests {
	use super::*;
	use mochi_ahi::{AhiResult, AudioCallback, Device, DeviceBuilder};

	struct MockDevice {
		playing: bool,
		callback: Option<AudioCallback>,
	}

	impl MockDevice {
		fn new() -> Self {
			Self {
				playing: false,
				callback: None,
			}
		}

		fn render(&mut self, frames: u32) -> Vec<f32> {
			let mut buf = vec![0.0f32; frames as usize * 2];
			if self.playing
				&& let Some(cb) = self.callback.as_mut()
			{
				cb(&mut buf, frames);
			}
			buf
		}
	}

	impl Device for MockDevice {
		fn start(&mut self) -> bool {
			self.playing = true;
			true
		}

		fn stop(&mut self) {
			self.playing = false;
		}

		fn is_playing(&self) -> bool {
			self.playing
		}

		fn set_callback(&mut self, callback: AudioCallback) {
			self.callback = Some(callback);
		}

		fn sample_rate(&self) -> u32 {
			44100
		}

		fn channels(&self) -> u16 {
			2
		}
	}

	struct MockDeviceBuilder;

	impl DeviceBuilder for MockDeviceBuilder {
		fn name(&self) -> &'static str {
			"Mock"
		}

		fn new(&self, _app_name: &str, _major: u16, _minor: u16, _patch: u16) -> AhiResult<Box<dyn Device>> {
			Ok(Box::new(MockDevice::new()))
		}
	}

	#[test]
	fn test_dynamic_dispatch_audio_system_and_mixing() {
		let builder: &dyn DeviceBuilder = &MockDeviceBuilder;
		assert_eq!(builder.name(), "Mock");

		let mut audio = AudioSystem::new(builder, "Test", 0, 1, 0).expect("mock device init failed");
		assert!(audio.device().is_playing());
		assert_eq!(audio.device().sample_rate(), 44100);
		assert_eq!(audio.device().channels(), 2);

		let clip = Arc::new(AudioClip::sine_wave(440.0, 0.1, 44100));
		audio.play_one_shot(clip, 0.5);

		let mock = audio
			.device_mut()
			.as_any_mut()
			.downcast_mut::<MockDevice>()
			.expect("AsAny downcast should succeed");
		let samples = mock.render(64);
		assert!(samples.iter().any(|&s| s.abs() > 0.01), "mixer callback should produce non-zero PCM");
	}
}
