// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use std::fs::File;
use std::io::Cursor;
use std::path::Path;
use symphonia::core::audio::{Audio, GenericAudioBufferRef};
use symphonia::core::codecs::audio::AudioDecoderOptions;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::{MediaSource, MediaSourceStream};
use symphonia::core::meta::MetadataOptions;
use mochi_except::*;


#[derive(Clone, Debug)]
pub struct AudioClip {
	pub sample_rate: u32,
	pub channels: u8,
	pub pcm_data: Vec<f32>,
}

impl AudioClip {
	pub fn new(sample_rate: u32, channels: u8, pcm_data: Vec<f32>) -> Self {
		Self {
			sample_rate,
			channels,
			pcm_data,
		}
	}

	pub fn from_file(path: impl AsRef<Path>) -> Result<Self, String> {
		let path = path.as_ref();
		let file = File::open(path).map_err(|e| format!("Failed to open audio file {}: {e}", path.display()))?;
		decode_media_source(file, Some(path))
	}

	pub fn from_memory(bytes: &[u8]) -> Result<Self, String> {
		decode_media_source(Cursor::new(bytes.to_vec()), None)
	}

	pub fn sine_wave(frequency: f32, duration_secs: f32, sample_rate: u32) -> Self {
		let total_frames = (sample_rate as f32 * duration_secs) as usize;
		let mut pcm_data = Vec::with_capacity(total_frames * 2);

		for frame in 0..total_frames {
			let t = frame as f32 / sample_rate as f32;
			let sample = (t * frequency * 2.0 * std::f32::consts::PI).sin();
			// Stereo (L + R)
			pcm_data.push(sample);
			pcm_data.push(sample);
		}

		Self {
			sample_rate,
			channels: 2,
			pcm_data,
		}
	}

	pub fn frame_count(&self) -> usize {
		if self.channels == 0 {
			0
		} else {
			self.pcm_data.len() / self.channels as usize
		}
	}

	pub fn duration_seconds(&self) -> f32 {
		if self.sample_rate == 0 {
			0.0
		} else {
			self.frame_count() as f32 / self.sample_rate as f32
		}
	}
}


fn decode_media_source<R: MediaSource + 'static>(source: R, hint_path: Option<&Path>) -> Result<AudioClip, String> {
	let mut hint = Hint::new();
	if let Some(path) = hint_path
		&& let Some(ext) = path.extension().and_then(|e| e.to_str())
	{
		hint.with_extension(ext);
	}

	let mss = MediaSourceStream::new(Box::new(source), Default::default());
	let format_opts = FormatOptions::default();
	let metadata_opts = MetadataOptions::default();

	let mut format = symphonia::default::get_probe()
		.probe(&hint, mss, format_opts, metadata_opts)
		.map_err(|e| format!("Failed to probe audio format: {e}"))?;

	let track = format
		.default_track(symphonia::core::formats::TrackType::Audio)
		.or_else(|| {
			format
				.tracks()
				.iter()
				.find(|t| t.codec_params.as_ref().is_some_and(|p| p.is_audio()))
		})
		.ok_or_else(|| "No supported audio tracks found".to_string())?;

	let track_id = track.id;
	let codec_params = track
		.codec_params
		.as_ref()
		.and_then(|p| p.audio())
		.ok_or_else(|| "Track does not contain audio codec parameters".to_string())?;

	let mut decoder = symphonia::default::get_codecs()
		.make_audio_decoder(codec_params, &AudioDecoderOptions::default())
		.map_err(|e| format!("Failed to create audio decoder: {e}"))?;

	let mut sample_rate = 0;
	let mut channels = 0;
	let mut pcm_data = Vec::new();

	while let Ok(Some(packet)) = format.next_packet() {
		if packet.track_id != track_id {
			continue;
		}

		match decoder.decode(&packet) {
			Ok(decoded) => match decoded {
				GenericAudioBufferRef::F32(buf) => {
					sample_rate = buf.spec().rate();
					channels = buf.spec().channels().count() as u8;
					for frame in 0..buf.frames() {
						for ch in 0..channels as usize {
							if let Some(plane) = buf.plane(ch) {
								pcm_data.push(plane[frame]);
							}
						}
					}
				}
				GenericAudioBufferRef::S16(buf) => {
					sample_rate = buf.spec().rate();
					channels = buf.spec().channels().count() as u8;
					for frame in 0..buf.frames() {
						for ch in 0..channels as usize {
							if let Some(plane) = buf.plane(ch) {
								pcm_data.push(plane[frame] as f32 / 32768.0);
							}
						}
					}
				}
				GenericAudioBufferRef::U8(buf) => {
					sample_rate = buf.spec().rate();
					channels = buf.spec().channels().count() as u8;
					for frame in 0..buf.frames() {
						for ch in 0..channels as usize {
							if let Some(plane) = buf.plane(ch) {
								pcm_data.push((plane[frame] as f32 - 128.0) / 128.0);
							}
						}
					}
				}
				GenericAudioBufferRef::S32(buf) => {
					sample_rate = buf.spec().rate();
					channels = buf.spec().channels().count() as u8;
					for frame in 0..buf.frames() {
						for ch in 0..channels as usize {
							if let Some(plane) = buf.plane(ch) {
								pcm_data.push(plane[frame] as f32 / 2147483648.0);
							}
						}
					}
				}
				GenericAudioBufferRef::F64(buf) => {
					sample_rate = buf.spec().rate();
					channels = buf.spec().channels().count() as u8;
					for frame in 0..buf.frames() {
						for ch in 0..channels as usize {
							if let Some(plane) = buf.plane(ch) {
								pcm_data.push(plane[frame] as f32);
							}
						}
					}
				}
				_ => {}
			},
			Err(symphonia::core::errors::Error::IoError(err)) => {
				if err.kind() == std::io::ErrorKind::UnexpectedEof {
					break;
				}
				return Err(format!("Audio decode IO error: {err}"));
			}
			Err(symphonia::core::errors::Error::DecodeError(err)) => {
				mochi_warn!("Corrupted audio packet ignored: {err}");
			}
			Err(err) => return Err(format!("Audio decode error: {err}")),
		}
	}

	Ok(AudioClip::new(sample_rate, channels, pcm_data))
}
