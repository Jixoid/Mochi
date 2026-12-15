// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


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
	fn dispatch_indirect(&mut self, buffer: &dyn Buffer, offset: u64);
	fn barrier(&mut self);
}

impl dyn RecordCompute + '_ {
	pub fn push_constant<T: bytemuck::NoUninit>(&mut self, stage: ShaderStage, offset: u32, value: &T) {
		self.push_constant_bytes(stage, offset, bytemuck::bytes_of(value));
	}
}
