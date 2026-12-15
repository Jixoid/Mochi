// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use mochi_math::Vec3;
use crate::{BusGraph, BusLayout, Command, Event, Voice, VoiceHandle, VoiceState};


pub(crate) const MAX_BLOCK_FRAMES: usize = 4096;
const VOICE_SLOT_RESERVE: usize = 256;


#[derive(Copy, Clone, Debug)]
pub struct Listener {
	pub position: Vec3<f32>,
	pub forward: Vec3<f32>,
	pub up: Vec3<f32>,
}

impl Listener {
	pub fn new() -> Self {
		Self {
			position: Vec3::ZERO,
			forward: Vec3::FORWARD,
			up: Vec3::UP,
		}
	}
}

impl Default for Listener {
	fn default() -> Self {
		Self::new()
	}
}


struct VoiceSlot {
	generation: u32,
	voice: Box<Voice>,
}


/// Audio-thread mixer. Owns all voices and the bus graph; driven only through [`Command`]s.
pub struct Mixer {
	voices: Vec<Option<VoiceSlot>>,
	graph: Box<BusGraph>,
	listener: Listener,
	sample_rate: u32,
	channels: u16,
	commands: Option<rtrb::Consumer<Command>>,
	events: Option<rtrb::Producer<Event>>,
}

impl Mixer {
	pub fn with_output_format(sample_rate: u32, channels: u16) -> Self {
		let channels = channels.max(1);
		let graph = BusGraph::new(
			&BusLayout::default().resolve(),
			sample_rate,
			channels as usize,
			MAX_BLOCK_FRAMES * channels as usize,
		);
		Self::with_graph(sample_rate, channels, Box::new(graph))
	}

	pub(crate) fn with_graph(sample_rate: u32, channels: u16, graph: Box<BusGraph>) -> Self {
		Self {
			voices: Vec::with_capacity(VOICE_SLOT_RESERVE),
			graph,
			listener: Listener::new(),
			sample_rate: sample_rate.max(8000),
			channels: channels.max(1),
			commands: None,
			events: None,
		}
	}

	pub(crate) fn connect(&mut self, commands: rtrb::Consumer<Command>, events: rtrb::Producer<Event>) {
		self.commands = Some(commands);
		self.events = Some(events);
	}

	pub fn sample_rate(&self) -> u32 {
		self.sample_rate
	}

	pub fn channels(&self) -> u16 {
		self.channels
	}

	pub fn voice_count(&self) -> usize {
		self.voices.iter().filter(|v| v.is_some()).count()
	}

	pub fn apply(&mut self, command: Command) {
		match command {
			Command::AddVoice { handle, voice } => {
				let slot = handle.slot as usize;
				if self.voices.len() <= slot {
					self.voices.resize_with(slot + 1, || None);
				}
				if let Some(old) = self.voices[slot].take() {
					self.retire_voice(VoiceHandle { slot: handle.slot, generation: old.generation }, old.voice);
				}
				self.voices[slot] = Some(VoiceSlot { generation: handle.generation, voice });
			}
			Command::Pause(h) => {
				if let Some(v) = self.voice_mut(h)
					&& v.is_playing()
				{
					v.pause();
				}
			}
			Command::Resume(h) => {
				if let Some(v) = self.voice_mut(h)
					&& v.state() == VoiceState::Paused
				{
					v.play();
				}
			}
			Command::Stop(h) => {
				if self.voice_mut(h).is_some()
					&& let Some(slot) = self.voices[h.slot as usize].take()
				{
					self.retire_voice(h, slot.voice);
				}
			}
			Command::SetParams(h, params) => {
				if let Some(v) = self.voice_mut(h) {
					v.params = params.sanitized();
				}
			}
			Command::StopAll => {
				for i in 0..self.voices.len() {
					if let Some(slot) = self.voices[i].take() {
						self.retire_voice(VoiceHandle { slot: i as u32, generation: slot.generation }, slot.voice);
					}
				}
			}
			Command::SetListener(listener) => self.listener = listener,
			Command::SetBusState(bus, state) => self.graph.set_state(bus, state),
			Command::ConfigureEffect { bus, index, effect } => {
				self.graph.configure_effect(bus, index, &effect);
				if let Some(events) = &mut self.events {
					let _ = events.push(Event::EffectRetired(effect));
				}
			}
			Command::SetOutputFormat { sample_rate, channels } => {
				self.sample_rate = sample_rate.max(8000);
				self.channels = channels.max(1);
			}
			Command::ReplaceGraph(graph) => {
				let old = std::mem::replace(&mut self.graph, graph);
				if let Some(events) = &mut self.events {
					let _ = events.push(Event::GraphRetired(old));
				}
			}
		}
	}

	fn voice_mut(&mut self, h: VoiceHandle) -> Option<&mut Voice> {
		match self.voices.get_mut(h.slot as usize) {
			Some(Some(slot)) if slot.generation == h.generation => Some(&mut slot.voice),
			_ => None,
		}
	}

	fn retire_voice(&mut self, handle: VoiceHandle, voice: Box<Voice>) {
		if let Some(events) = &mut self.events {
			let _ = events.push(Event::VoiceEnded(handle, voice));
		}
	}

	fn spatial_gain(&self, voice: &Voice, right: Vec3<f32>) -> (f32, f32) {
		let p = &voice.params;
		if !p.spatial {
			return (p.volume, p.volume);
		}

		let rel = p.position - self.listener.position;
		let dist = rel.length();

		let attenuation = if dist <= p.min_distance {
			1.0
		} else if dist >= p.max_distance {
			0.0
		} else {
			let range = p.max_distance - p.min_distance;
			if range > 1e-4 { (1.0 - (dist - p.min_distance) / range).clamp(0.0, 1.0) } else { 1.0 }
		};

		let pan = if dist > 1e-4 { (rel / dist).dot(&right).clamp(-1.0, 1.0) } else { 0.0 };
		let gain = p.volume * attenuation;
		(gain * (1.0 - pan).clamp(0.0, 1.0), gain * (1.0 + pan).clamp(0.0, 1.0))
	}

	pub fn process(&mut self, output: &mut [f32], frame_count: u32) {
		while let Some(cmd) = self.commands.as_mut().and_then(|c| c.pop().ok()) {
			self.apply(cmd);
		}

		let channels = self.channels as usize;
		let frames = (frame_count as usize).min(output.len() / channels);
		output.fill(0.0);

		let right = self.listener.forward.cross(&self.listener.up).normalize();

		let mut start = 0;
		while start < frames {
			let block = (frames - start).min(MAX_BLOCK_FRAMES);
			let samples = block * channels;
			self.graph.begin(samples);

			for i in 0..self.voices.len() {
				let Some(slot) = &self.voices[i] else {
					continue;
				};
				if !slot.voice.is_playing() {
					continue;
				}
				let gain = self.spatial_gain(&slot.voice, right);
				let bus = slot.voice.params.bus;
				let (rate, ch) = (self.sample_rate, self.channels);

				let Some(slot) = &mut self.voices[i] else {
					continue;
				};
				match self.graph.input(bus, samples) {
					Some(buf) => {
						slot.voice.mix_ramped(buf, block as u32, rate, ch, gain);
					}
					// Inaudible due to solo: keep the timeline advancing silently.
					None => slot.voice.advance(block as u32, rate),
				}

				if slot.voice.state() == VoiceState::Stopped
					&& let Some(slot) = self.voices[i].take()
				{
					self.retire_voice(VoiceHandle { slot: i as u32, generation: slot.generation }, slot.voice);
				}
			}

			self.graph.finish(&mut output[start * channels..], block, channels, self.sample_rate);
			start += block;
		}
	}
}
