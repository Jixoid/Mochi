// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use mochi_except::mochi_warn;
use mochi_rhi::{self as rhi, PipelineStage};


/// Passes timed per frame; later ones are counted in the last.
pub const MAX_GPU_PASSES: usize = 63;

#[derive(Clone, Debug, PartialEq)]
pub struct GpuPassTime {
	pub name: String,
	pub ms: f32,
}

/// GPU time of each render graph pass that ran, in order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GpuPassTimings {
	pub passes: Vec<GpuPassTime>,
	pub total_ms: f32,
}

impl GpuPassTimings {
	pub fn get(&self, name: &str) -> Option<f32> {
		self.passes.iter().find(|p| p.name == name).map(|p| p.ms)
	}

	/// `ticks[0]` opens the frame, `ticks[i + 1]` closes pass `i`.
	pub fn from_ticks(names: &[String], ticks: &[u64], period_ns: f32) -> Self {
		if names.is_empty() || ticks.len() < names.len() + 1 {
			return Self::default();
		}
		let to_ms = |a: u64, b: u64| (b.saturating_sub(a) as f64 * period_ns as f64 / 1_000_000.0) as f32;
		Self {
			passes: names.iter().enumerate().map(|(i, name)| GpuPassTime { name: name.clone(), ms: to_ms(ticks[i], ticks[i + 1]) }).collect(),
			total_ms: to_ms(ticks[0], ticks[names.len()]),
		}
	}
}

const QUERY_COUNT: u32 = MAX_GPU_PASSES as u32 + 1;

#[derive(Default)]
struct Slot {
	pool: Option<Box<dyn rhi::QueryPool>>,
	names: Vec<String>,
	pending: bool,
}

/// One timestamp per pass boundary: query 0 opens the frame, query `1 + i` closes pass `i`.
pub struct GpuProfiler {
	slots: Vec<Slot>,
	recording: Option<usize>,
	latest: GpuPassTimings,
	disabled: bool,
}

impl GpuProfiler {
	pub fn new(frames: usize) -> Self {
		Self {
			slots: (0..frames).map(|_| Slot::default()).collect(),
			recording: None,
			latest: GpuPassTimings::default(),
			disabled: false,
		}
	}

	pub fn latest(&self) -> &GpuPassTimings {
		&self.latest
	}

	pub fn collect(&mut self, frame: usize) {
		let Some(slot) = self.slots.get_mut(frame) else {
			return;
		};
		let Some(pool) = slot.pool.as_ref().filter(|_| slot.pending) else {
			return;
		};
		match pool.try_get_results(0, slot.names.len() as u32 + 1) {
			Ok(Some(ticks)) => {
				self.latest = GpuPassTimings::from_ticks(&slot.names, &ticks, pool.timestamp_period_ns());
				slot.pending = false;
			}
			Ok(None) => {}
			Err(e) => {
				mochi_warn!("GPU profiler: {e}");
				slot.pending = false;
			}
		}
	}

	pub fn begin(&mut self, device: &dyn rhi::Device, cmd: &mut dyn rhi::Command, frame: usize) {
		self.recording = None;
		if self.disabled || frame >= self.slots.len() {
			return;
		}
		self.collect(frame);

		let slot = &mut self.slots[frame];
		if slot.pool.is_none() {
			match device.create_timestamp_query_pool(QUERY_COUNT) {
				Ok(pool) if pool.timestamp_period_ns() > 0.0 => slot.pool = Some(pool),
				Ok(_) => {
					self.disabled = true;
					return;
				}
				Err(e) => {
					mochi_warn!("GPU profiler disabled: {e}");
					self.disabled = true;
					return;
				}
			}
		}
		let Some(pool) = slot.pool.as_ref() else {
			return;
		};
		// A frame that was never collected would leave stale results behind the reset.
		slot.pending = false;
		slot.names.clear();
		cmd.reset_query_pool(pool.as_ref(), 0, QUERY_COUNT);
		cmd.write_timestamp(pool.as_ref(), PipelineStage::BottomOfPipe, 0);
		self.recording = Some(frame);
	}

	/// Closes the pass `name`.
	pub fn mark(&mut self, cmd: &mut dyn rhi::Command, name: &str) {
		let Some(frame) = self.recording else {
			return;
		};
		let slot = &mut self.slots[frame];
		let Some(pool) = slot.pool.as_ref() else {
			return;
		};
		if slot.names.len() == MAX_GPU_PASSES {
			return;
		}
		slot.names.push(name.to_string());
		cmd.write_timestamp(pool.as_ref(), PipelineStage::BottomOfPipe, slot.names.len() as u32);
	}

	pub fn finish(&mut self) {
		if let Some(frame) = self.recording.take() {
			self.slots[frame].pending = !self.slots[frame].names.is_empty();
		}
	}
}


#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn timings_from_ticks_split_passes_and_total() {
		let names: Vec<String> = ["shadows", "forward", "tonemap"].iter().map(|s| s.to_string()).collect();
		let ticks = [100, 300, 1300, 1400];
		let t = GpuPassTimings::from_ticks(&names, &ticks, 1_000_000.0);
		assert_eq!(t.get("shadows"), Some(200.0));
		assert_eq!(t.get("forward"), Some(1000.0));
		assert_eq!(t.get("tonemap"), Some(100.0));
		assert_eq!(t.total_ms, 1300.0);
		assert_eq!(t.passes.iter().map(|p| p.ms).sum::<f32>(), t.total_ms);
	}
}
