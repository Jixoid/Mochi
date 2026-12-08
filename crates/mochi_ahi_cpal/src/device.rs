// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{SampleFormat, Stream, StreamConfig};
use mochi_ahi::{AhiResult, AudioCallback, Device};
use mochi_except::{mochi_error, mochi_log, mochi_warn};


const PREALLOC_AUDIO_SAMPLES: usize = 8192;

pub struct CpalDevice {
	device: Option<cpal::Device>,
	stream: Option<Stream>,
	callback: Arc<Mutex<Option<AudioCallback>>>,
	is_playing: Arc<AtomicBool>,
	sample_rate: u32,
	channels: u16,
}

unsafe impl Send for CpalDevice {}
unsafe impl Sync for CpalDevice {}

impl CpalDevice {
	pub fn new(app_name: &str, _major: u16, _minor: u16, _patch: u16) -> AhiResult<Self> {
		let host = cpal::default_host();
		let device = host.default_output_device();

		let (sample_rate, channels) = if let Some(dev) = &device {
			let dev_name = dev
				.description()
				.map(|d| d.name().to_string())
				.unwrap_or_else(|_| "Default".to_string());
			let (sr, ch) = match dev.default_output_config() {
				Ok(cfg) => (cfg.sample_rate(), cfg.channels()),
				Err(err) => {
					mochi_warn!("Could not query default audio config for {dev_name}: {err}");
					(48000, 2)
				}
			};
			mochi_log!("CPAL audio device initialized for {app_name}: {dev_name} ({sr} Hz, {ch} ch)");
			(sr, ch)
		} else {
			mochi_warn!("No audio output device available for {app_name}");
			(48000, 2)
		};

		Ok(Self {
			device,
			stream: None,
			callback: Arc::new(Mutex::new(None)),
			is_playing: Arc::new(AtomicBool::new(false)),
			sample_rate,
			channels,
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
			channels: default_config.channels().max(1),
			sample_rate: default_config.sample_rate(),
			buffer_size: cpal::BufferSize::Default,
		};
		let ch_count = config.channels as usize;

		let callback_clone = Arc::clone(&self.callback);
		let is_playing_clone = Arc::clone(&self.is_playing);
		let err_fn = |err| mochi_error!("Stream error: {err}");

		let stream_res = match fmt {
			SampleFormat::F32 => {
				let cfg = config;
				device.build_output_stream(
					cfg,
					move |data: &mut [f32], _| {
						if is_playing_clone.load(Ordering::Relaxed) {
							let frame_count = (data.len() / ch_count) as u32;
							if let Ok(mut cb) = callback_clone.try_lock()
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
				let mut temp_buf = vec![0.0f32; PREALLOC_AUDIO_SAMPLES];
				device.build_output_stream(
					cfg,
					move |data: &mut [i16], _| {
						let len = data.len();
						if temp_buf.len() < len {
							temp_buf.resize(len, 0.0f32);
						}
						let slice = &mut temp_buf[..len];
						if is_playing_clone.load(Ordering::Relaxed) {
							let frame_count = (len / ch_count) as u32;
							if let Ok(mut cb) = callback_clone.try_lock()
								&& let Some(f) = cb.as_mut()
							{
								f(slice, frame_count);
								for (out, &sample) in data.iter_mut().zip(slice.iter()) {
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
				let mut temp_buf = vec![0.0f32; PREALLOC_AUDIO_SAMPLES];
				device.build_output_stream(
					cfg,
					move |data: &mut [u16], _| {
						let len = data.len();
						if temp_buf.len() < len {
							temp_buf.resize(len, 0.0f32);
						}
						let slice = &mut temp_buf[..len];
						if is_playing_clone.load(Ordering::Relaxed) {
							let frame_count = (len / ch_count) as u32;
							if let Ok(mut cb) = callback_clone.try_lock()
								&& let Some(f) = cb.as_mut()
							{
								f(slice, frame_count);
								for (out, &sample) in data.iter_mut().zip(slice.iter()) {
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
			self.is_playing.store(true, Ordering::Release);
			return true;
		}
		false
	}

	fn stop(&mut self) {
		self.is_playing.store(false, Ordering::Release);
		if let Some(stream) = &self.stream {
			let _ = stream.pause();
		}
	}

	fn is_playing(&self) -> bool {
		self.is_playing.load(Ordering::Acquire)
	}
}
