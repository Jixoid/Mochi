// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::fs::File;
use std::io::Cursor;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;
use symphonia::core::audio::{Audio, GenericAudioBufferRef};
use symphonia::core::codecs::audio::{AudioDecoder, AudioDecoderOptions};
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo, TrackType};
use symphonia::core::io::{MediaSource, MediaSourceStream};
use symphonia::core::meta::MetadataOptions;
use mochi_except::*;
use crate::voice::sample_stereo_downmix;


/// Buffered audio per stream, in seconds of stereo frames.
const BUFFER_SECONDS: f32 = 0.5;
const WORKER_IDLE: Duration = Duration::from_millis(5);


/// Where a stream reads its encoded bytes from.
#[derive(Clone, Debug)]
pub enum StreamSource {
	File(PathBuf),
	/// Encoded bytes kept in memory (e.g. an `.mpak` entry); still far smaller than decoded PCM.
	Memory { bytes: Arc<[u8]>, extension: Option<String> },
}

impl StreamSource {
	fn open(&self) -> Result<(Box<dyn MediaSource>, Hint), String> {
		let mut hint = Hint::new();
		match self {
			Self::File(path) => {
				if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
					hint.with_extension(ext);
				}
				let file = File::open(path).map_err(|e| format!("cannot open '{}': {e}", path.display()))?;
				Ok((Box::new(file), hint))
			}
			Self::Memory { bytes, extension } => {
				if let Some(ext) = extension {
					hint.with_extension(ext);
				}
				Ok((Box::new(Cursor::new(SharedBytes(Arc::clone(bytes)))), hint))
			}
		}
	}

	fn describe(&self) -> String {
		match self {
			Self::File(path) => path.display().to_string(),
			Self::Memory { extension, bytes } => format!("<memory {} bytes, {}>", bytes.len(), extension.as_deref().unwrap_or("?")),
		}
	}
}

struct SharedBytes(Arc<[u8]>);

impl AsRef<[u8]> for SharedBytes {
	fn as_ref(&self) -> &[u8] {
		&self.0
	}
}


/// State shared between a stream's reader (audio thread) and the decoder worker.
struct StreamShared {
	sample_rate: AtomicU32,
	looping: AtomicBool,
	/// The decoder reached the end (or failed) and will produce nothing more.
	finished: AtomicBool,
}


/// Audio-thread end of a stream: interleaved stereo frames decoded ahead by the worker.
pub struct StreamReader {
	frames: rtrb::Consumer<f32>,
	shared: Arc<StreamShared>,
	underruns: u32,
}

impl StreamReader {
	pub fn sample_rate(&self) -> u32 {
		self.shared.sample_rate.load(Ordering::Acquire)
	}

	/// 0 until the worker has opened the source.
	pub fn is_ready(&self) -> bool {
		self.sample_rate() > 0
	}

	pub fn set_looping(&self, looping: bool) {
		self.shared.looping.store(looping, Ordering::Release);
	}

	pub fn next_frame(&mut self) -> Option<(f32, f32)> {
		if self.frames.slots() < 2 {
			return None;
		}
		let l = self.frames.pop().ok()?;
		let r = self.frames.pop().ok()?;
		Some((l, r))
	}

	/// True once every decoded frame has been consumed and no more will come.
	pub fn is_exhausted(&self) -> bool {
		self.shared.finished.load(Ordering::Acquire) && self.frames.slots() < 2
	}

	pub fn underruns(&self) -> u32 {
		self.underruns
	}

	pub(crate) fn note_underrun(&mut self) {
		self.underruns = self.underruns.saturating_add(1);
	}
}


struct ActiveStream {
	source: StreamSource,
	producer: rtrb::Producer<f32>,
	shared: Arc<StreamShared>,
	decoder: Option<Decoding>,
	/// Decoded frames not yet pushed because the ring was full.
	pending: Vec<f32>,
	pending_pos: usize,
}

struct Decoding {
	format: Box<dyn FormatReader>,
	decoder: Box<dyn AudioDecoder>,
	track_id: u32,
	channels: usize,
}

impl Decoding {
	fn open(source: &StreamSource) -> Result<(Self, u32), String> {
		let (media, hint) = source.open()?;
		let mss = MediaSourceStream::new(media, Default::default());
		let format = symphonia::default::get_probe()
			.probe(&hint, mss, FormatOptions::default(), MetadataOptions::default())
			.map_err(|e| format!("probe failed: {e}"))?;
		let track = format
			.default_track(TrackType::Audio)
			.ok_or_else(|| "no audio track".to_string())?;
		let track_id = track.id;
		let params = track
			.codec_params
			.as_ref()
			.and_then(|p| p.audio())
			.ok_or_else(|| "track has no audio codec parameters".to_string())?;
		let sample_rate = params.sample_rate.ok_or_else(|| "unknown sample rate".to_string())?;
		let channels = params.channels.as_ref().map_or(2, |c| c.count()).max(1);
		let decoder = symphonia::default::get_codecs()
			.make_audio_decoder(params, &AudioDecoderOptions::default())
			.map_err(|e| format!("no decoder: {e}"))?;
		Ok((
			Self {
				format,
				decoder,
				track_id,
				channels,
			},
			sample_rate,
		))
	}

	fn rewind(&mut self) -> bool {
		let ok = self
			.format
			.seek(
				SeekMode::Accurate,
				SeekTo::Timestamp {
					ts: symphonia::core::units::Timestamp::ZERO,
					track_id: self.track_id,
				},
			)
			.is_ok();
		self.decoder.reset();
		ok
	}

	/// Decodes the next packet as interleaved stereo into `out`. `Ok(false)` = end of stream.
	fn decode_next(&mut self, out: &mut Vec<f32>) -> Result<bool, String> {
		loop {
			let packet = match self.format.next_packet() {
				Ok(Some(p)) => p,
				Ok(None) => return Ok(false),
				Err(symphonia::core::errors::Error::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(false),
				Err(e) => return Err(format!("read error: {e}")),
			};
			if packet.track_id != self.track_id {
				continue;
			}
			match self.decoder.decode(&packet) {
				Ok(buf) => {
					append_stereo(&buf, self.channels, out);
					return Ok(true);
				}
				Err(symphonia::core::errors::Error::DecodeError(e)) => {
					mochi_warn!("Corrupted audio packet skipped: {e}");
				}
				Err(e) => return Err(format!("decode error: {e}")),
			}
		}
	}
}

fn append_stereo(buf: &GenericAudioBufferRef, channels: usize, out: &mut Vec<f32>) {
	let mut frame = vec![0.0f32; channels];
	macro_rules! push_frames {
		($b:expr, $conv:expr) => {{
			let b = $b;
			let chans = b.spec().channels().count().min(channels);
			for i in 0..b.frames() {
				for (c, slot) in frame.iter_mut().enumerate().take(chans) {
					*slot = b.plane(c).map_or(0.0, |p| $conv(p[i]));
				}
				let (l, r) = sample_stereo_downmix(&frame, 0, channels);
				out.push(l);
				out.push(r);
			}
		}};
	}
	match buf {
		GenericAudioBufferRef::F32(b) => push_frames!(b, |s: f32| s),
		GenericAudioBufferRef::F64(b) => push_frames!(b, |s: f64| s as f32),
		GenericAudioBufferRef::S16(b) => push_frames!(b, |s: i16| s as f32 / 32768.0),
		GenericAudioBufferRef::S32(b) => push_frames!(b, |s: i32| s as f32 / 2_147_483_648.0),
		GenericAudioBufferRef::U8(b) => push_frames!(b, |s: u8| (s as f32 - 128.0) / 128.0),
		_ => {}
	}
}

impl ActiveStream {
	/// Fills the ring as far as possible. Returns false once the stream can be dropped.
	fn pump(&mut self) -> bool {
		if self.producer.is_abandoned() {
			return false;
		}
		if self.shared.finished.load(Ordering::Acquire) {
			return true;
		}

		if self.decoder.is_none() {
			match Decoding::open(&self.source) {
				Ok((d, rate)) => {
					self.shared.sample_rate.store(rate, Ordering::Release);
					self.decoder = Some(d);
				}
				Err(e) => {
					mochi_warn!("Audio stream {}: {e}", self.source.describe());
					self.shared.finished.store(true, Ordering::Release);
					return true;
				}
			}
		}

		loop {
			// Push whatever is already decoded.
			while self.pending_pos < self.pending.len() {
				let free = self.producer.slots() & !1;
				if free == 0 {
					return true;
				}
				let n = free.min(self.pending.len() - self.pending_pos);
				if let Ok(chunk) = self.producer.write_chunk_uninit(n) {
					let written = chunk.fill_from_iter(self.pending[self.pending_pos..self.pending_pos + n].iter().copied());
					self.pending_pos += written;
				} else {
					return true;
				}
			}
			self.pending.clear();
			self.pending_pos = 0;

			let decoder = self.decoder.as_mut().expect("opened above");
			match decoder.decode_next(&mut self.pending) {
				Ok(true) => {}
				Ok(false) => {
					if !(self.shared.looping.load(Ordering::Acquire) && decoder.rewind()) {
						self.shared.finished.store(true, Ordering::Release);
						return true;
					}
				}
				Err(e) => {
					mochi_warn!("Audio stream {}: {e}", self.source.describe());
					self.shared.finished.store(true, Ordering::Release);
					return true;
				}
			}
		}
	}
}


/// Background thread that decodes every active stream ahead of playback.
pub(crate) struct StreamWorker {
	new_streams: Option<Sender<ActiveStream>>,
	thread: Option<JoinHandle<()>>,
}

impl StreamWorker {
	pub(crate) fn new() -> Self {
		Self {
			new_streams: None,
			thread: None,
		}
	}

	/// Creates a stream and hands its decoding side to the worker (started lazily on first use).
	pub(crate) fn open(&mut self, source: StreamSource, looping: bool, output_rate: u32) -> StreamReader {
		let capacity = ((output_rate.max(8000) as f32 * BUFFER_SECONDS) as usize).max(1024) * 2;
		let (producer, frames) = rtrb::RingBuffer::new(capacity);
		let shared = Arc::new(StreamShared {
			sample_rate: AtomicU32::new(0),
			looping: AtomicBool::new(looping),
			finished: AtomicBool::new(false),
		});
		let stream = ActiveStream {
			source,
			producer,
			shared: Arc::clone(&shared),
			decoder: None,
			pending: Vec::new(),
			pending_pos: 0,
		};

		let sent = self.sender().send(stream).is_ok();
		if !sent {
			mochi_error!("Audio stream worker is not running");
			shared.finished.store(true, Ordering::Release);
		}
		StreamReader {
			frames,
			shared,
			underruns: 0,
		}
	}

	fn sender(&mut self) -> &Sender<ActiveStream> {
		if self.new_streams.is_none() {
			let (tx, rx) = channel();
			let thread = std::thread::Builder::new()
				.name("mochi-audio-stream".into())
				.spawn(move || worker_loop(rx))
				.expect("failed to spawn audio stream worker");
			self.new_streams = Some(tx);
			self.thread = Some(thread);
		}
		self.new_streams.as_ref().unwrap()
	}
}

impl Drop for StreamWorker {
	fn drop(&mut self) {
		self.new_streams = None;
		if let Some(t) = self.thread.take() {
			let _ = t.join();
		}
	}
}

fn worker_loop(rx: Receiver<ActiveStream>) {
	let mut streams: Vec<ActiveStream> = Vec::new();
	loop {
		loop {
			match rx.try_recv() {
				Ok(s) => streams.push(s),
				Err(TryRecvError::Empty) => break,
				Err(TryRecvError::Disconnected) => return,
			}
		}
		streams.retain_mut(ActiveStream::pump);
		std::thread::sleep(WORKER_IDLE);
	}
}
