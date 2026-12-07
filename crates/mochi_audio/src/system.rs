// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with QW. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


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
		let device = builder.build(app_name, major, minor, patch)?;
		Ok(Self::from_device(device))
	}

	pub fn from_device(mut device: Box<dyn Device>) -> Self {
		let mixer = Arc::new(Mutex::new(Mixer::with_output_format(
			device.sample_rate(),
			device.channels(),
		)));

		let mixer_cb = Arc::clone(&mixer);
		device.set_callback(Box::new(move |output, frame_count| {
			if let Ok(mut m) = mixer_cb.try_lock() {
				m.process(output, frame_count);
			} else {
				output.fill(0.0);
			}
		}));

		if let Ok(mut m) = mixer.lock() {
			m.set_output_format(device.sample_rate(), device.channels());
		}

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
