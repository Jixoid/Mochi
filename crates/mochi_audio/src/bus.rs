// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use serde::{Deserialize, Serialize};
use mochi_except::*;
use crate::{AudioEffect, BusEffect};


pub const MASTER_BUS: &str = "Master";
pub const MASTER_BUS_INDEX: usize = 0;

const METER_RELEASE_SECS: f32 = 0.25;


pub fn db_to_linear(db: f32) -> f32 {
	if db <= -80.0 { 0.0 } else { 10f32.powf(db / 20.0) }
}

pub fn linear_to_db(linear: f32) -> f32 {
	if linear <= 1e-4 { -80.0 } else { 20.0 * linear.log10() }
}


#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BusDesc {
	pub name: String,
	/// Bus this one sums into; `None` (or an unknown name) routes to `Master`.
	pub parent: Option<String>,
	pub volume_db: f32,
	pub mute: bool,
	pub solo: bool,
	/// Insert effects, applied in order before the bus fader.
	pub effects: Vec<BusEffect>,
}

impl Default for BusDesc {
	fn default() -> Self {
		Self {
			name: String::new(),
			parent: None,
			volume_db: 0.0,
			mute: false,
			solo: false,
			effects: Vec::new(),
		}
	}
}

impl BusDesc {
	pub fn new(name: impl Into<String>) -> Self {
		Self {
			name: name.into(),
			..Default::default()
		}
	}
}


#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BusLayout {
	pub buses: Vec<BusDesc>,
}

impl Default for BusLayout {
	fn default() -> Self {
		Self {
			buses: vec![BusDesc::new(MASTER_BUS), BusDesc::new("Music"), BusDesc::new("SFX")],
		}
	}
}

impl BusLayout {
	/// Normalizes the layout: `Master` first, unique names, every parent valid and acyclic.
	pub fn resolve(&self) -> ResolvedLayout {
		let master = self
			.buses
			.iter()
			.find(|b| b.name == MASTER_BUS)
			.cloned()
			.unwrap_or_else(|| BusDesc::new(MASTER_BUS));
		let mut buses = vec![BusDesc { parent: None, ..master }];

		for bus in &self.buses {
			if bus.name == MASTER_BUS {
				continue;
			}
			if bus.name.is_empty() {
				mochi_warn!("Audio bus with an empty name ignored");
				continue;
			}
			if buses.iter().any(|b| b.name == bus.name) {
				mochi_warn!("Duplicate audio bus '{}' ignored", bus.name);
				continue;
			}
			buses.push(bus.clone());
		}

		let index_of = |name: &str| buses.iter().position(|b| b.name == name);
		let mut parents: Vec<Option<usize>> = buses
			.iter()
			.enumerate()
			.map(|(i, b)| {
				if i == MASTER_BUS_INDEX {
					return None;
				}
				let parent = b.parent.as_deref().map_or(Some(MASTER_BUS_INDEX), index_of);
				match parent {
					Some(p) if p != i => Some(p),
					_ => {
						mochi_warn!("Audio bus '{}' has an invalid parent, routing to Master", b.name);
						Some(MASTER_BUS_INDEX)
					}
				}
			})
			.collect();

		for i in 1..parents.len() {
			let mut cur = parents[i];
			let mut steps = 0;
			while let Some(p) = cur {
				steps += 1;
				if steps > parents.len() {
					mochi_warn!("Audio bus '{}' is part of a routing cycle, routing to Master", buses[i].name);
					parents[i] = Some(MASTER_BUS_INDEX);
					break;
				}
				cur = parents[p];
			}
		}

		let names: Vec<String> = buses.iter().map(|b| b.name.clone()).collect();
		for (bus, parent) in buses.iter_mut().zip(&parents) {
			bus.parent = parent.map(|p| names[p].clone());
		}

		ResolvedLayout { buses, parents }
	}
}

/// A validated bus layout; index 0 is always `Master`.
#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedLayout {
	pub buses: Vec<BusDesc>,
	pub parents: Vec<Option<usize>>,
}

impl ResolvedLayout {
	pub fn index_of(&self, name: &str) -> Option<usize> {
		self.buses.iter().position(|b| b.name == name)
	}

	pub fn len(&self) -> usize {
		self.buses.len()
	}

	pub fn is_empty(&self) -> bool {
		self.buses.is_empty()
	}
}


/// Post-gain peak levels per bus, written by the audio thread.
pub struct BusMeters {
	peaks: Vec<AtomicU32>,
}

impl BusMeters {
	fn new(bus_count: usize) -> Self {
		Self {
			peaks: (0..bus_count * 2).map(|_| AtomicU32::new(0)).collect(),
		}
	}

	pub fn peak(&self, bus: usize) -> (f32, f32) {
		let load = |i: usize| self.peaks.get(i).map_or(0.0, |a| f32::from_bits(a.load(Ordering::Relaxed)));
		(load(bus * 2), load(bus * 2 + 1))
	}

	fn store(&self, bus: usize, l: f32, r: f32) {
		if let Some(a) = self.peaks.get(bus * 2) {
			a.store(l.to_bits(), Ordering::Relaxed);
		}
		if let Some(a) = self.peaks.get(bus * 2 + 1) {
			a.store(r.to_bits(), Ordering::Relaxed);
		}
	}
}


#[derive(Copy, Clone, Debug, PartialEq)]
pub struct BusState {
	pub volume_db: f32,
	pub mute: bool,
	pub solo: bool,
}

impl From<&BusDesc> for BusState {
	fn from(d: &BusDesc) -> Self {
		Self {
			volume_db: d.volume_db,
			mute: d.mute,
			solo: d.solo,
		}
	}
}


struct EffectSlot {
	effect: Box<dyn AudioEffect>,
	enabled: bool,
}

struct BusRuntime {
	parent: Option<usize>,
	effects: Vec<EffectSlot>,
	state: BusState,
	gain_current: f32,
	direct_audible: bool,
	buffer: Vec<f32>,
}

impl BusRuntime {
	fn target_gain(&self) -> f32 {
		if self.state.mute { 0.0 } else { db_to_linear(self.state.volume_db) }
	}
}


/// Audio-thread side of the bus layout: per-bus buffers summed child-to-parent into `Master`.
pub struct BusGraph {
	buses: Vec<BusRuntime>,
	/// Children before parents; `Master` last.
	order: Vec<usize>,
	meters: Arc<BusMeters>,
}

impl BusGraph {
	/// Allocates on the calling (game) thread so the audio thread never has to.
	pub fn new(layout: &ResolvedLayout, sample_rate: u32, channels: usize, max_samples: usize) -> Self {
		let buses: Vec<BusRuntime> = layout
			.buses
			.iter()
			.zip(&layout.parents)
			.map(|(desc, &parent)| {
				let state = BusState::from(desc);
				let effects = desc
					.effects
					.iter()
					.map(|e| EffectSlot {
						effect: e.effect.build(sample_rate, channels),
						enabled: e.enabled,
					})
					.collect();
				let mut bus = BusRuntime {
					parent,
					effects,
					state,
					gain_current: 0.0,
					direct_audible: true,
					buffer: vec![0.0; max_samples],
				};
				bus.gain_current = bus.target_gain();
				bus
			})
			.collect();

		let depth = |mut i: usize| {
			let mut d = 0usize;
			while let Some(p) = layout.parents[i] {
				d += 1;
				i = p;
			}
			d
		};
		let mut order: Vec<usize> = (0..buses.len()).collect();
		order.sort_by_key(|&i| std::cmp::Reverse(depth(i)));

		let mut graph = Self {
			meters: Arc::new(BusMeters::new(buses.len())),
			buses,
			order,
		};
		graph.update_audibility();
		graph
	}

	pub fn meters(&self) -> &Arc<BusMeters> {
		&self.meters
	}

	pub fn bus_count(&self) -> usize {
		self.buses.len()
	}

	pub fn set_state(&mut self, bus: usize, state: BusState) {
		if let Some(b) = self.buses.get_mut(bus) {
			b.state = state;
			self.update_audibility();
		}
	}

	/// Reconfigures an existing effect in place. Returns false if the slot is missing or holds another kind.
	pub fn configure_effect(&mut self, bus: usize, index: usize, effect: &BusEffect) -> bool {
		let Some(slot) = self.buses.get_mut(bus).and_then(|b| b.effects.get_mut(index)) else {
			return false;
		};
		slot.effect.configure(&effect.effect);
		if slot.enabled != effect.enabled {
			slot.enabled = effect.enabled;
			slot.effect.reset();
		}
		true
	}

	/// With any bus soloed, only sources routed into a soloed bus (or a descendant of one) are heard.
	fn update_audibility(&mut self) {
		let any_solo = self.buses.iter().any(|b| b.state.solo);
		for i in 0..self.buses.len() {
			let mut audible = !any_solo;
			let mut cur = Some(i);
			while let Some(c) = cur
				&& !audible
			{
				audible = self.buses[c].state.solo;
				cur = self.buses[c].parent;
			}
			self.buses[i].direct_audible = audible;
		}
	}

	pub(crate) fn begin(&mut self, samples: usize) {
		for bus in &mut self.buses {
			if bus.buffer.len() < samples {
				bus.buffer.resize(samples, 0.0);
			}
			bus.buffer[..samples].fill(0.0);
		}
	}

	/// Input buffer for sources routed to `bus`, or `None` if solo makes it inaudible.
	pub(crate) fn input(&mut self, bus: usize, samples: usize) -> Option<&mut [f32]> {
		let idx = if bus < self.buses.len() { bus } else { MASTER_BUS_INDEX };
		let b = &mut self.buses[idx];
		b.direct_audible.then(|| &mut b.buffer[..samples])
	}

	pub(crate) fn finish(&mut self, output: &mut [f32], frames: usize, channels: usize, sample_rate: u32) {
		let samples = frames * channels;
		let decay = if sample_rate > 0 {
			(-(frames as f32 / sample_rate as f32) / METER_RELEASE_SECS).exp()
		} else {
			0.0
		};
		let inv_frames = if frames > 0 { 1.0 / frames as f32 } else { 0.0 };

		for oi in 0..self.order.len() {
			let i = self.order[oi];
			let mut buffer = std::mem::take(&mut self.buses[i].buffer);
			let bus = &mut self.buses[i];
			let (start, target, parent) = (bus.gain_current, bus.target_gain(), bus.parent);
			bus.gain_current = target;

			for slot in &mut bus.effects {
				if slot.enabled {
					slot.effect.process(&mut buffer[..samples], channels);
				}
			}

			let (mut peak_l, mut peak_r) = (0.0f32, 0.0f32);
			for f in 0..frames {
				let g = start + (target - start) * (f as f32 * inv_frames);
				let base = f * channels;
				for c in 0..channels {
					let s = &mut buffer[base + c];
					*s *= g;
					if c % 2 == 0 {
						peak_l = peak_l.max(s.abs());
					} else {
						peak_r = peak_r.max(s.abs());
					}
				}
			}
			if channels == 1 {
				peak_r = peak_l;
			}
			let (prev_l, prev_r) = self.meters.peak(i);
			self.meters.store(i, peak_l.max(prev_l * decay), peak_r.max(prev_r * decay));

			match parent {
				Some(p) => {
					for (dst, src) in self.buses[p].buffer[..samples].iter_mut().zip(&buffer[..samples]) {
						*dst += *src;
					}
				}
				None => {
					for (dst, src) in output[..samples].iter_mut().zip(&buffer[..samples]) {
						*dst = src.clamp(-1.0, 1.0);
					}
				}
			}
			self.buses[i].buffer = buffer;
		}
	}
}
