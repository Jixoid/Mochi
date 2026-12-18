// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::sync::Arc;
use ash::vk;

use mochi_rhi::{PipelineLayout, PushConstantSlot, RhiError, RhiResult};

use crate::convert::to_vk_shader_stage;


pub(crate) struct PipelineLayoutInner {
	device: ash::Device,
	handle: vk::PipelineLayout,
}

unsafe impl Send for PipelineLayoutInner {}
unsafe impl Sync for PipelineLayoutInner {}

impl Drop for PipelineLayoutInner {
	fn drop(&mut self) {
		if self.handle != vk::PipelineLayout::null() {
			unsafe {
				self.device.destroy_pipeline_layout(self.handle, None);
			}
			self.handle = vk::PipelineLayout::null();
		}
	}
}

#[derive(Clone)]
pub(crate) struct VkPipelineLayout {
	inner: Arc<PipelineLayoutInner>,
}

unsafe impl Send for VkPipelineLayout {}
unsafe impl Sync for VkPipelineLayout {}

impl VkPipelineLayout {
	pub(crate) fn new(device: &ash::Device, handle: vk::PipelineLayout) -> Self {
		Self {
			inner: Arc::new(PipelineLayoutInner {
				device: device.clone(),
				handle,
			}),
		}
	}

	pub(crate) fn create(device: &ash::Device, set_layout: Option<vk::DescriptorSetLayout>, slots: &[PushConstantSlot]) -> RhiResult<Self> {
		let mut ranges = Vec::with_capacity(slots.len());
		let mut offset: u32 = 0;

		for slot in slots {
			let mut size: u32 = 0;
			for vt in &slot.types {
				let align = (vt.align() as u32).max(1);
				size = (size + align - 1) & !(align - 1);
				size += (vt.size() as u32) * (vt.count().max(1) as u32);
			}
			size = (size + 3) & !3;

			if size > 0 {
				ranges.push(vk::PushConstantRange {
					stage_flags: to_vk_shader_stage(slot.stage),
					offset,
					size,
				});
				offset += size;
			}
		}

		let mut set_layouts = Vec::new();
		if let Some(sl) = set_layout {
			set_layouts.push(sl);
		}

		let layout_info = vk::PipelineLayoutCreateInfo::default()
			.set_layouts(&set_layouts)
			.push_constant_ranges(&ranges);

		let handle = unsafe {
			device
				.create_pipeline_layout(&layout_info, None)
				.map_err(|e| RhiError::PipelineCreation(format!("Failed to create pipeline layout: {e}")))?
		};

		Ok(Self::new(device, handle))
	}

	pub(crate) fn handle(&self) -> vk::PipelineLayout {
		self.inner.handle
	}
}

impl PipelineLayout for VkPipelineLayout {}
