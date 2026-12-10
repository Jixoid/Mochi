// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use mochi_except::mochi_warn;
use mochi_rhi::{self as rhi, PipelineStage};


#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum GpuPass {
	Shadows,
	LightingSetup,
	DepthPrepass,
	Ssao,
	Forward,
	Particles,
	AaUpscale,
	Bloom,
	PostUi,
}

pub const GPU_PASS_COUNT: usize = 9;

impl GpuPass {
	pub const ALL: [GpuPass; GPU_PASS_COUNT] = [
		GpuPass::Shadows,
		GpuPass::LightingSetup,
		GpuPass::DepthPrepass,
		GpuPass::Ssao,
		GpuPass::Forward,
		GpuPass::Particles,
		GpuPass::AaUpscale,
		GpuPass::Bloom,
		GpuPass::PostUi,
	];

	pub fn label(self) -> &'static str {
		match self {
			GpuPass::Shadows => "Shadows",
			GpuPass::LightingSetup => "Clusters & Sky/IBL",
			GpuPass::DepthPrepass => "Depth Prepass",
			GpuPass::Ssao => "SSAO",
			GpuPass::Forward => "Forward & Sky",
			GpuPass::Particles => "Particles",
			GpuPass::AaUpscale => "AA / Upscale",
			GpuPass::Bloom => "Exposure & Bloom",
			GpuPass::PostUi => "Tonemap, Post & HUD",
		}
	}
}

#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct GpuPassTimings {
	pub pass_ms: [f32; GPU_PASS_COUNT],
	pub total_ms: f32,
}

impl GpuPassTimings {
	pub fn get(&self, pass: GpuPass) -> f32 {
		self.pass_ms[pass as usize]
	}

	pub fn from_ticks(ticks: &[u64], period_ns: f32) -> Self {
		let mut out = Self::default();
		if ticks.len() < GPU_PASS_COUNT + 1 {
			return out;
		}
		let to_ms = |a: u64, b: u64| (b.saturating_sub(a) as f64 * period_ns as f64 / 1_000_000.0) as f32;
		for i in 0..GPU_PASS_COUNT {
			out.pass_ms[i] = to_ms(ticks[i], ticks[i + 1]);
		}
		out.total_ms = to_ms(ticks[0], ticks[GPU_PASS_COUNT]);
		out
	}
}

const QUERY_COUNT: u32 = GPU_PASS_COUNT as u32 + 1;

#[derive(Default)]
struct Slot {
	pool: Option<Box<dyn rhi::QueryPool>>,
	pending: bool,
}

/// Timestamp per pass boundary: query 0 opens the frame, query `1 + i` closes pass `i`.
/// Skipped passes are still stamped so every query of a frame becomes available.
pub struct GpuProfiler {
	slots: Vec<Slot>,
	next_mark: usize,
	recording: Option<usize>,
	latest: GpuPassTimings,
	disabled: bool,
}

impl GpuProfiler {
	pub fn new(frames: usize) -> Self {
		Self {
			slots: (0..frames).map(|_| Slot::default()).collect(),
			next_mark: 0,
			recording: None,
			latest: GpuPassTimings::default(),
			disabled: false,
		}
	}

	pub fn latest(&self) -> GpuPassTimings {
		self.latest
	}

	pub fn collect(&mut self, frame: usize) {
		let Some(slot) = self.slots.get_mut(frame) else {
			return;
		};
		let Some(pool) = slot.pool.as_ref().filter(|_| slot.pending) else {
			return;
		};
		match pool.try_get_results(0, QUERY_COUNT) {
			Ok(Some(ticks)) => {
				self.latest = GpuPassTimings::from_ticks(&ticks, pool.timestamp_period_ns());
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
		cmd.reset_query_pool(pool.as_ref(), 0, QUERY_COUNT);
		cmd.write_timestamp(pool.as_ref(), PipelineStage::BottomOfPipe, 0);
		self.next_mark = 0;
		self.recording = Some(frame);
	}

	pub fn mark(&mut self, cmd: &mut dyn rhi::Command, pass: GpuPass) {
		let Some(frame) = self.recording else {
			return;
		};
		let Some(pool) = self.slots[frame].pool.as_ref() else {
			return;
		};
		let end = pass as usize;
		while self.next_mark <= end {
			cmd.write_timestamp(pool.as_ref(), PipelineStage::BottomOfPipe, 1 + self.next_mark as u32);
			self.next_mark += 1;
		}
	}

	pub fn finish(&mut self, cmd: &mut dyn rhi::Command) {
		self.mark(cmd, GpuPass::PostUi);
		if let Some(frame) = self.recording.take() {
			self.slots[frame].pending = true;
		}
	}
}


#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn timings_from_ticks_split_passes_and_total() {
		let ticks = [100, 300, 300, 400, 700, 1700, 1750, 1800, 2000, 2100];
		let t = GpuPassTimings::from_ticks(&ticks, 1_000_000.0);
		assert_eq!(t.get(GpuPass::Shadows), 200.0);
		assert_eq!(t.get(GpuPass::LightingSetup), 0.0);
		assert_eq!(t.get(GpuPass::DepthPrepass), 100.0);
		assert_eq!(t.get(GpuPass::Forward), 1000.0);
		assert_eq!(t.get(GpuPass::Particles), 50.0);
		assert_eq!(t.get(GpuPass::PostUi), 100.0);
		assert_eq!(t.total_ms, 2000.0);
		assert_eq!(t.pass_ms.iter().sum::<f32>(), t.total_ms);
	}
}
