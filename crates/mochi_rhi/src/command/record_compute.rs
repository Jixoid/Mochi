/*
	This file is part of QAOS

	This file is licensed under the GNU General Public License version 3 (GPL3).

	You should have received a copy of the GNU General Public License
	along with QAOS. If not, see <https://www.gnu.org/licenses/>.

	Copyright (c) 2025-2026 by Kadir Aydın.
*/


use crate::{Buffer, PipelineCompute, ShaderStage};


pub trait RecordCompute {
	// Pipeline
	fn bind_pipeline(&mut self, pipeline: &dyn PipelineCompute);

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

	// Dispatch & Barrier
	fn dispatch(&mut self, group_count_x: u32, group_count_y: u32, group_count_z: u32);
	fn barrier(&mut self);
}

impl dyn RecordCompute + '_ {
	pub fn push_constant<T: Copy>(&mut self, stage: ShaderStage, offset: u32, value: &T) {
		let size = std::mem::size_of::<T>();
		let ptr = value as *const T as *const u8;
		let slice = unsafe { std::slice::from_raw_parts(ptr, size) };
		self.push_constant_bytes(stage, offset, slice);
	}
}
