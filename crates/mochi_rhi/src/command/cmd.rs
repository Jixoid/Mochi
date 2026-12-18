// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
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
	/// Copies mip 0 / layer 0 of a 4-byte-per-pixel color image, which must be in the shader-read state every render
	/// target ends in, into `dst` with rows `row_pitch` bytes apart (a multiple of 256). The image is left shader-readable.
	fn copy_image_to_buffer(&mut self, src: &dyn Image2, dst: &dyn Buffer, row_pitch: u32);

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
