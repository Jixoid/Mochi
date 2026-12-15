// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::collections::VecDeque;
use std::sync::Arc;
use mochi_ahi::{AhiResult, Device, DeviceBuilder};
use mochi_except::*;
use mochi_math::Vec3;
use crate::mixer::MAX_BLOCK_FRAMES;
use crate::stream::StreamWorker;
use crate::{
	AudioClip, BusDesc, BusEffect, BusGraph, BusLayout, StreamSource, BusMeters, BusState, Command, Event, Listener, MASTER_BUS_INDEX, Mixer, ResolvedLayout, Voice,
	VoiceHandle, VoiceParams, VoiceState,
};


const COMMAND_CAPACITY: usize = 4096;
const EVENT_CAPACITY: usize = 4096;


struct SlotMirror {
	generation: u32,
	live: bool,
	state: VoiceState,
	params: VoiceParams,
}


/// Game-thread front end of the audio engine. The [`Mixer`] runs on the device callback and is controlled
/// through a lock-free command queue; finished voices come back through an event queue.
pub struct AudioSystem {
	device: Option<Box<dyn Device>>,
	commands: rtrb::Producer<Command>,
	events: rtrb::Consumer<Event>,
	pending: VecDeque<Command>,
	slots: Vec<SlotMirror>,
	free_slots: Vec<u32>,
	layout: BusLayout,
	resolved: ResolvedLayout,
	meters: Arc<BusMeters>,
	sample_rate: u32,
	channels: u16,
	streams: StreamWorker,
}

impl AudioSystem {
	pub fn new(builder: &dyn DeviceBuilder, app_name: &str, major: u16, minor: u16, patch: u16, layout: BusLayout) -> AhiResult<Self> {
		let device = builder.build(app_name, major, minor, patch)?;
		Ok(Self::from_device(device, layout))
	}

	pub fn from_device(mut device: Box<dyn Device>, layout: BusLayout) -> Self {
		let (mut system, mut mixer) = Self::headless(device.sample_rate(), device.channels(), layout);
		device.set_callback(Box::new(move |output, frame_count| mixer.process(output, frame_count)));

		// The stream may settle on a different format than first reported.
		if (device.sample_rate(), device.channels()) != (system.sample_rate, system.channels) {
			system.sample_rate = device.sample_rate();
			system.channels = device.channels().max(1);
			system.send(Command::SetOutputFormat {
				sample_rate: system.sample_rate,
				channels: system.channels,
			});
			let layout = system.layout.clone();
			system.set_bus_layout(layout);
		}

		if device.start() {
			mochi_log!("Audio device started ({} Hz, {} ch)", system.sample_rate, system.channels);
		} else {
			mochi_error!("Failed to start audio device!");
		}
		system.device = Some(device);
		system
	}

	/// A system without a device; the caller drives the returned mixer (tests, offline rendering).
	pub fn headless(sample_rate: u32, channels: u16, layout: BusLayout) -> (Self, Mixer) {
		let channels = channels.max(1);
		let resolved = layout.resolve();
		let graph = BusGraph::new(&resolved, sample_rate, channels as usize, MAX_BLOCK_FRAMES * channels as usize);
		let meters = Arc::clone(graph.meters());

		let (cmd_tx, cmd_rx) = rtrb::RingBuffer::new(COMMAND_CAPACITY);
		let (evt_tx, evt_rx) = rtrb::RingBuffer::new(EVENT_CAPACITY);
		let mut mixer = Mixer::with_graph(sample_rate, channels, Box::new(graph));
		mixer.connect(cmd_rx, evt_tx);

		let system = Self {
			device: None,
			commands: cmd_tx,
			events: evt_rx,
			pending: VecDeque::new(),
			slots: Vec::new(),
			free_slots: Vec::new(),
			layout,
			resolved,
			meters,
			sample_rate,
			channels,
			streams: StreamWorker::new(),
		};
		(system, mixer)
	}

	pub fn device(&self) -> Option<&dyn Device> {
		self.device.as_deref()
	}

	pub fn sample_rate(&self) -> u32 {
		self.sample_rate
	}

	pub fn channels(&self) -> u16 {
		self.channels
	}

	fn send(&mut self, cmd: Command) {
		let cmd = if self.pending.is_empty() {
			match self.commands.push(cmd) {
				Ok(()) => return,
				Err(rtrb::PushError::Full(cmd)) => cmd,
			}
		} else {
			cmd
		};
		self.pending.push_back(cmd);
	}

	fn flush_pending(&mut self) {
		while let Some(cmd) = self.pending.pop_front() {
			if let Err(rtrb::PushError::Full(cmd)) = self.commands.push(cmd) {
				self.pending.push_front(cmd);
				break;
			}
		}
	}

	/// Flushes queued commands and collects voices the mixer has finished. Call once per frame.
	pub fn update(&mut self) {
		self.flush_pending();
		while let Ok(event) = self.events.pop() {
			match event {
				Event::VoiceEnded(handle, _voice) => {
					if let Some(slot) = self.slots.get_mut(handle.slot as usize)
						&& slot.live && slot.generation == handle.generation
					{
						slot.live = false;
						slot.state = VoiceState::Stopped;
						self.free_slots.push(handle.slot);
					}
				}
				Event::GraphRetired(_) | Event::EffectRetired(_) => {}
			}
		}
	}

	// Listener

	pub fn set_listener(&mut self, listener: Listener) {
		self.send(Command::SetListener(listener));
	}

	pub fn set_listener_transform(&mut self, position: impl Into<Vec3<f32>>, forward: impl Into<Vec3<f32>>, up: impl Into<Vec3<f32>>) {
		self.set_listener(Listener {
			position: position.into(),
			forward: forward.into(),
			up: up.into(),
		});
	}

	// Voices

	pub fn play(&mut self, clip: Arc<AudioClip>, params: VoiceParams) -> VoiceHandle {
		let params = params.sanitized();
		let handle = self.allocate_voice(params);
		let mut voice = Box::new(Voice::new(clip, params));
		voice.play();
		self.send(Command::AddVoice { handle, voice });
		handle
	}

	fn allocate_voice(&mut self, params: VoiceParams) -> VoiceHandle {
		let slot = match self.free_slots.pop() {
			Some(s) => s,
			None => {
				self.slots.push(SlotMirror {
					generation: 0,
					live: false,
					state: VoiceState::Stopped,
					params,
				});
				(self.slots.len() - 1) as u32
			}
		};
		let mirror = &mut self.slots[slot as usize];
		mirror.generation = mirror.generation.wrapping_add(1);
		mirror.live = true;
		mirror.state = VoiceState::Playing;
		mirror.params = params;
		VoiceHandle {
			slot,
			generation: mirror.generation,
		}
	}

	/// Plays a source decoded incrementally on a background thread instead of loaded whole.
	pub fn play_stream(&mut self, source: StreamSource, params: VoiceParams) -> VoiceHandle {
		let params = params.sanitized();
		let handle = self.allocate_voice(params);
		let reader = self.streams.open(source, params.looping, self.sample_rate);
		let mut voice = Box::new(Voice::new_stream(reader, params));
		voice.play();
		self.send(Command::AddVoice { handle, voice });
		handle
	}

	pub fn play_one_shot(&mut self, clip: Arc<AudioClip>, volume: f32, bus: &str) -> VoiceHandle {
		let params = VoiceParams {
			volume,
			bus: self.bus_index_or_master(bus),
			..Default::default()
		};
		self.play(clip, params)
	}

	pub fn play_one_shot_3d(&mut self, clip: Arc<AudioClip>, position: impl Into<Vec3<f32>>, volume: f32, bus: &str) -> VoiceHandle {
		let params = VoiceParams {
			volume,
			spatial: true,
			position: position.into(),
			bus: self.bus_index_or_master(bus),
			..Default::default()
		};
		self.play(clip, params)
	}

	fn mirror_mut(&mut self, h: VoiceHandle) -> Option<&mut SlotMirror> {
		self.slots
			.get_mut(h.slot as usize)
			.filter(|s| s.live && s.generation == h.generation)
	}

	pub fn voice_state(&self, h: VoiceHandle) -> VoiceState {
		self.slots
			.get(h.slot as usize)
			.filter(|s| s.live && s.generation == h.generation)
			.map_or(VoiceState::Stopped, |s| s.state)
	}

	pub fn voice_params(&self, h: VoiceHandle) -> Option<VoiceParams> {
		self.slots
			.get(h.slot as usize)
			.filter(|s| s.live && s.generation == h.generation)
			.map(|s| s.params)
	}

	pub fn pause(&mut self, h: VoiceHandle) {
		if let Some(m) = self.mirror_mut(h) {
			m.state = VoiceState::Paused;
			self.send(Command::Pause(h));
		}
	}

	pub fn resume(&mut self, h: VoiceHandle) {
		if let Some(m) = self.mirror_mut(h) {
			m.state = VoiceState::Playing;
			self.send(Command::Resume(h));
		}
	}

	pub fn stop(&mut self, h: VoiceHandle) {
		if let Some(m) = self.mirror_mut(h) {
			m.live = false;
			m.state = VoiceState::Stopped;
			self.free_slots.push(h.slot);
			self.send(Command::Stop(h));
		}
	}

	pub fn set_params(&mut self, h: VoiceHandle, params: VoiceParams) {
		let params = params.sanitized();
		if let Some(m) = self.mirror_mut(h) {
			m.params = params;
			self.send(Command::SetParams(h, params));
		}
	}

	pub fn stop_all(&mut self) {
		for (i, slot) in self.slots.iter_mut().enumerate() {
			if slot.live {
				slot.live = false;
				slot.state = VoiceState::Stopped;
				self.free_slots.push(i as u32);
			}
		}
		self.send(Command::StopAll);
	}

	pub fn voice_count(&self) -> usize {
		self.slots.iter().filter(|s| s.live).count()
	}

	// Buses

	pub fn bus_layout(&self) -> &BusLayout {
		&self.layout
	}

	pub fn bus_names(&self) -> impl Iterator<Item = &str> {
		self.resolved.buses.iter().map(|b| b.name.as_str())
	}

	pub fn bus_index(&self, name: &str) -> Option<usize> {
		self.resolved.index_of(name)
	}

	fn bus_index_or_master(&self, name: &str) -> usize {
		self.bus_index(name).unwrap_or(MASTER_BUS_INDEX)
	}

	/// Replaces the whole bus layout. Live voices keep their bus by name (or fall back to `Master`).
	pub fn set_bus_layout(&mut self, layout: BusLayout) {
		let resolved = layout.resolve();
		let channels = self.channels as usize;
		let graph = BusGraph::new(&resolved, self.sample_rate, channels, MAX_BLOCK_FRAMES * channels);
		self.meters = Arc::clone(graph.meters());
		self.send(Command::ReplaceGraph(Box::new(graph)));

		let old = std::mem::replace(&mut self.resolved, resolved);
		self.layout = layout;

		let mut remapped = Vec::new();
		for (i, slot) in self.slots.iter_mut().enumerate() {
			if !slot.live {
				continue;
			}
			let name = old.buses.get(slot.params.bus).map(|b| b.name.as_str());
			let bus = name.and_then(|n| self.resolved.index_of(n)).unwrap_or(MASTER_BUS_INDEX);
			if bus != slot.params.bus {
				slot.params.bus = bus;
				remapped.push((
					VoiceHandle {
						slot: i as u32,
						generation: slot.generation,
					},
					slot.params,
				));
			}
		}
		for (h, params) in remapped {
			self.send(Command::SetParams(h, params));
		}
	}

	/// The bus' entry in `self.layout`, created from the resolved bus if the layout omitted it (e.g. implicit `Master`).
	fn layout_entry_mut(&mut self, idx: usize) -> &mut BusDesc {
		let name = &self.resolved.buses[idx].name;
		match self.layout.buses.iter().position(|b| &b.name == name) {
			Some(i) => &mut self.layout.buses[i],
			None => {
				self.layout.buses.push(self.resolved.buses[idx].clone());
				self.layout.buses.last_mut().unwrap()
			}
		}
	}

	fn update_bus(&mut self, name: &str, f: impl Fn(&mut BusDesc)) -> bool {
		let Some(idx) = self.bus_index(name) else {
			return false;
		};
		f(&mut self.resolved.buses[idx]);
		f(self.layout_entry_mut(idx));
		let state = BusState::from(&self.resolved.buses[idx]);
		self.send(Command::SetBusState(idx, state));
		true
	}

	pub fn set_bus_volume_db(&mut self, name: &str, volume_db: f32) -> bool {
		self.update_bus(name, |b| b.volume_db = volume_db.clamp(-80.0, 24.0))
	}

	pub fn set_bus_mute(&mut self, name: &str, mute: bool) -> bool {
		self.update_bus(name, |b| b.mute = mute)
	}

	pub fn set_bus_solo(&mut self, name: &str, solo: bool) -> bool {
		self.update_bus(name, |b| b.solo = solo)
	}

	pub fn bus_effects(&self, name: &str) -> Option<&[BusEffect]> {
		self.bus_index(name).map(|i| self.resolved.buses[i].effects.as_slice())
	}

	/// Replaces the effect at `index`. Same-kind changes are applied in place (tails keep ringing);
	/// a different kind rebuilds the bus graph.
	pub fn set_bus_effect(&mut self, name: &str, index: usize, effect: BusEffect) -> bool {
		let Some(idx) = self.bus_index(name) else {
			return false;
		};
		let Some(current) = self.resolved.buses[idx].effects.get(index) else {
			return false;
		};
		let in_place = current.effect.same_kind(&effect.effect);

		self.resolved.buses[idx].effects[index] = effect.clone();
		self.layout_entry_mut(idx).effects = self.resolved.buses[idx].effects.clone();
		if in_place {
			self.send(Command::ConfigureEffect { bus: idx, index, effect });
		} else {
			self.set_bus_layout(self.layout.clone());
		}
		true
	}

	pub fn set_bus_effect_param(&mut self, name: &str, index: usize, param: &str, value: f32) -> bool {
		let Some(mut effect) = self.bus_effects(name).and_then(|e| e.get(index)).cloned() else {
			return false;
		};
		effect.effect.set_param(param, value) && self.set_bus_effect(name, index, effect)
	}

	pub fn set_bus_effect_enabled(&mut self, name: &str, index: usize, enabled: bool) -> bool {
		let Some(mut effect) = self.bus_effects(name).and_then(|e| e.get(index)).cloned() else {
			return false;
		};
		effect.enabled = enabled;
		self.set_bus_effect(name, index, effect)
	}

	pub fn bus_volume_db(&self, name: &str) -> Option<f32> {
		self.bus_index(name).map(|i| self.resolved.buses[i].volume_db)
	}

	pub fn add_bus_effect(&mut self, name: &str, effect: BusEffect) -> bool {
		self.edit_bus_effects(name, |effects| {
			effects.push(effect);
			true
		})
	}

	pub fn remove_bus_effect(&mut self, name: &str, index: usize) -> bool {
		self.edit_bus_effects(name, |effects| {
			if index < effects.len() {
				effects.remove(index);
				true
			} else {
				false
			}
		})
	}

	fn edit_bus_effects(&mut self, name: &str, f: impl FnOnce(&mut Vec<BusEffect>) -> bool) -> bool {
		let Some(idx) = self.bus_index(name) else {
			return false;
		};
		let entry = self.layout_entry_mut(idx);
		if !f(&mut entry.effects) {
			return false;
		}
		self.set_bus_layout(self.layout.clone());
		true
	}

	/// Post-fader peak level `(left, right)` with a short release, linear scale.
	pub fn bus_peak(&self, name: &str) -> Option<(f32, f32)> {
		self.bus_index(name).map(|i| self.meters.peak(i))
	}
}

impl Drop for AudioSystem {
	fn drop(&mut self) {
		if let Some(device) = &mut self.device {
			device.stop();
		}
	}
}
