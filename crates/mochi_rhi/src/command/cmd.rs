// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use crate::{
	AsAny, Buffer, CommandState, Image2, ImageBarrier, ImageBlitRegion, ImageCopyRegion, MemoryBarrier, PipelineStage, QueryPool,
	RecordCompute, RecordGraphics, RenderTarget, SamplerFilter,
};


pub trait Command: AsAny + Send {
	fn state(&self) -> CommandState;

	fn begin(&mut self);
	fn end(&mut self);

	fn begin_graphics(&mut self, target: &dyn RenderTarget) -> &mut dyn RecordGraphics;
	fn end_graphics(&mut self, target: &dyn RenderTarget);

	fn begin_compute(&mut self) -> &mut dyn RecordCompute;
	fn end_compute(&mut self);

	// Synchronization
	fn pipeline_barrier(&mut self, memory_barriers: &[MemoryBarrier], image_barriers: &[ImageBarrier<'_>]);

	// Transfers
	fn copy_buffer(&mut self, src: &dyn Buffer, dst: &dyn Buffer, src_offset: u64, dst_offset: u64, size: u64);
	fn copy_image(&mut self, src: &dyn Image2, dst: &dyn Image2, region: ImageCopyRegion);
	fn blit_image(&mut self, src: &dyn Image2, dst: &dyn Image2, region: ImageBlitRegion, filter: SamplerFilter);

	// Queries
	fn reset_query_pool(&mut self, pool: &dyn QueryPool, first: u32, count: u32);
	fn write_timestamp(&mut self, pool: &dyn QueryPool, stage: PipelineStage, query_index: u32);

	// Debug Labels
	fn begin_debug_label(&mut self, name: &str, color: [f32; 4]);
	fn end_debug_label(&mut self);
	fn insert_debug_label(&mut self, name: &str, color: [f32; 4]);
}

impl dyn Command + '_ {
	pub fn record<R>(&mut self, f: impl FnOnce(&mut dyn Command) -> R) -> R {
		self.begin();
		let res = f(self);
		self.end();
		res
	}

	pub fn record_graphics<R>(&mut self, target: &dyn RenderTarget, f: impl FnOnce(&mut dyn RecordGraphics) -> R) -> R {
		let res = {
			let rec = self.begin_graphics(target);
			f(rec)
		};
		self.end_graphics(target);
		res
	}

	pub fn record_compute<R>(&mut self, f: impl FnOnce(&mut dyn RecordCompute) -> R) -> R {
		let res = {
			let rec = self.begin_compute();
			f(rec)
		};
		self.end_compute();
		res
	}
}
