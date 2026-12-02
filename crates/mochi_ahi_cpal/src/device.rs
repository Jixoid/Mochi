/*
	This file is part of QAOS

	This file is licensed under the GNU General Public License version 3 (GPL3).

	You should have received a copy of the GNU General Public License
	along with QAOS. If not, see <https://www.gnu.org/licenses/>.

	Copyright (c) 2025-2026 by Kadir Aydın.
*/


use std::sync::{Arc, Mutex};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{SampleFormat, Stream, StreamConfig};
use mochi_ahi::{AhiResult, AudioCallback, Device};
use mochi_except::{mochi_error, mochi_log, mochi_warn};


pub struct CpalDevice {
	device: Option<cpal::Device>,
	stream: Option<Stream>,
	callback: Arc<Mutex<Option<AudioCallback>>>,
	is_playing: Arc<Mutex<bool>>,
	sample_rate: u32,
	channels: u16,
}

unsafe impl Send for CpalDevice {}
unsafe impl Sync for CpalDevice {}

impl CpalDevice {
	pub fn new(app_name: &str, _major: u16, _minor: u16, _patch: u16) -> AhiResult<Self> {
		let host = cpal::default_host();
		let device = host.default_output_device();

		if let Some(dev) = &device {
			let dev_name = dev
				.description()
				.map(|d| d.name().to_string())
				.unwrap_or_else(|_| "Default".to_string());
			mochi_log!("CPAL audio device initialized for {app_name}: {dev_name}");
		} else {
			mochi_warn
			!("No audio output device available for {app_name}");
		}

		Ok(Self {
			device,
			stream: None,
			callback: Arc::new(Mutex::new(None)),
			is_playing: Arc::new(Mutex::new(false)),
			sample_rate: 44100,
			channels: 2,
		})
	}
}


impl Device for CpalDevice {
	fn sample_rate(&self) -> u32 {
		self.sample_rate
	}

	fn channels(&self) -> u16 {
		self.channels
	}

	fn set_callback(&mut self, callback: AudioCallback) {
		*self.callback.lock().unwrap() = Some(callback);

		let Some(device) = &self.device else {
			return;
		};

		let default_config = match device.default_output_config() {
			Ok(cfg) => cfg,
			Err(err) => {
				mochi_warn!("Could not query default audio config: {err}");
				return;
			}
		};

		let fmt = default_config.sample_format();
		let config = StreamConfig {
			channels: 2,
			sample_rate: 44100,
			buffer_size: cpal::BufferSize::Default,
		};

		let callback_clone = Arc::clone(&self.callback);
		let is_playing_clone = Arc::clone(&self.is_playing);
		let err_fn = |err| mochi_error!("Stream error: {err}");

		let stream_res = match fmt {
			SampleFormat::F32 => {
				let cfg = config;
				device.build_output_stream(
					cfg,
					move |data: &mut [f32], _| {
						if *is_playing_clone.lock().unwrap() {
							let frame_count = (data.len() / 2) as u32;
							if let Ok(mut cb) = callback_clone.lock()
								&& let Some(f) = cb.as_mut()
							{
								f(data, frame_count);
								return;
							}
						}
						data.fill(0.0);
					},
					err_fn,
					None,
				)
			}
			SampleFormat::I16 => {
				let cfg = config;
				let mut temp_buf = Vec::new();
				device.build_output_stream(
					cfg,
					move |data: &mut [i16], _| {
						let len = data.len();
						temp_buf.resize(len, 0.0f32);
						if *is_playing_clone.lock().unwrap() {
							let frame_count = (len / 2) as u32;
							if let Ok(mut cb) = callback_clone.lock()
								&& let Some(f) = cb.as_mut()
							{
								f(&mut temp_buf, frame_count);
								for (out, &sample) in data.iter_mut().zip(&temp_buf) {
									*out = (sample.clamp(-1.0, 1.0) * 32767.0) as i16;
								}
								return;
							}
						}
						data.fill(0);
					},
					err_fn,
					None,
				)
			}
			SampleFormat::U16 => {
				let cfg = config;
				let mut temp_buf = Vec::new();
				device.build_output_stream(
					cfg,
					move |data: &mut [u16], _| {
						let len = data.len();
						temp_buf.resize(len, 0.0f32);
						if *is_playing_clone.lock().unwrap() {
							let frame_count = (len / 2) as u32;
							if let Ok(mut cb) = callback_clone.lock()
								&& let Some(f) = cb.as_mut()
							{
								f(&mut temp_buf, frame_count);
								for (out, &sample) in data.iter_mut().zip(&temp_buf) {
									*out = ((sample.clamp(-1.0, 1.0) * 32767.0) + 32768.0) as u16;
								}
								return;
							}
						}
						data.fill(32768);
					},
					err_fn,
					None,
				)
			}
			_ => {
				mochi_error!("Unsupported audio sample format: {fmt:?}");
				return;
			}
		};

		match stream_res {
			Ok(stream) => {
				self.sample_rate = config.sample_rate;
				self.channels = config.channels;
				self.stream = Some(stream);
			}
			Err(err) => {
				mochi_error!("Failed to build audio output stream: {err}");
			}
		}
	}

	fn start(&mut self) -> bool {
		if let Some(stream) = &self.stream
			&& stream.play().is_ok()
		{
			*self.is_playing.lock().unwrap() = true;
			return true;
		}
		false
	}

	fn stop(&mut self) {
		*self.is_playing.lock().unwrap() = false;
		if let Some(stream) = &self.stream {
			let _ = stream.pause();
		}
	}

	fn is_playing(&self) -> bool {
		*self.is_playing.lock().unwrap()
	}
}


impl Drop for CpalDevice {
	fn drop(&mut self) {
		self.stop();
		self.stream = None;
	}
}
