// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use crate::{Buffer, IndexType, PipelineGraphics, ShaderStage};


pub trait RecordGraphics {
	// Viewport & Scissor
	fn set_viewport(&mut self, x: f32, y: f32, width: f32, height: f32, min_depth: f32, max_depth: f32);
	fn set_scissor(&mut self, x: i32, y: i32, width: u32, height: u32);

	fn set_viewport_and_scissor(&mut self, width: u32, height: u32) {
		self.set_viewport(0.0, 0.0, width as f32, height as f32, 0.0, 1.0);
		self.set_scissor(0, 0, width, height);
	}

	// Pipeline
	fn bind_pipeline(&mut self, pipeline: &dyn PipelineGraphics);

	// Descriptor Heap
	fn bind_descriptor_heap(
		&mut self,
		resource_heap: Option<&dyn Buffer>,
		sampler_heap: Option<&dyn Buffer>,
		resource_size: u64,
		sampler_size: u64,
	);

	// Push Constant
	fn push_constant_bytes(&mut self, stage: ShaderStage, offset: u32, bytes: &[u8]);

	// Index Buffer
	fn bind_index_buffer(&mut self, buffer: &dyn Buffer, offset: u64, index_type: IndexType);

	// Draw
	fn draw(&mut self, vertex_count: u32, instance_count: u32, first_vertex: u32, first_instance: u32);
	fn draw_indexed(&mut self, index_count: u32, instance_count: u32, first_index: u32, vertex_offset: i32, first_instance: u32);
	fn draw_indirect(&mut self, buffer: &dyn Buffer, offset: u64, draw_count: u32, stride: u32);
	fn draw_indexed_indirect(&mut self, buffer: &dyn Buffer, offset: u64, draw_count: u32, stride: u32);
	fn draw_indexed_indirect_count(
		&mut self,
		buffer: &dyn Buffer,
		offset: u64,
		count_buffer: &dyn Buffer,
		count_offset: u64,
		max_draw_count: u32,
		stride: u32,
	);
}

impl dyn RecordGraphics + '_ {
	pub fn push_constant<T: bytemuck::NoUninit>(&mut self, stage: ShaderStage, offset: u32, value: &T) {
		self.push_constant_bytes(stage, offset, bytemuck::bytes_of(value));
	}
}
