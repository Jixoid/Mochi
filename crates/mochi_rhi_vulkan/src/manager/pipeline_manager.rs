// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::sync::Arc;
use ash::vk;

use mochi_rhi::{
	PipelineCompute, PipelineComputeBuilder, PipelineGraphics, PipelineGraphicsBuilder, PipelineLayout, PipelineLayoutBuilder,
	PipelineManager, RhiError, RhiResult, Shader, ShaderBuilder,
};

use crate::manager::DeviceCompat;
use crate::pipeline::{VkPipelineCompute, VkPipelineGraphics, VkPipelineLayout, VkShader};


#[derive(Clone)]
pub(crate) struct VkPipelineManager {
	device: ash::Device,
	compat: Arc<DeviceCompat>,
	bindless_layout: Option<vk::DescriptorSetLayout>,
	bindless_set: Option<vk::DescriptorSet>,
}

unsafe impl Send for VkPipelineManager {}
unsafe impl Sync for VkPipelineManager {}

impl VkPipelineManager {
	pub(crate) fn new(
		device: &ash::Device,
		compat: Arc<DeviceCompat>,
		bindless_layout: Option<vk::DescriptorSetLayout>,
		bindless_set: Option<vk::DescriptorSet>,
	) -> Self {
		Self {
			device: device.clone(),
			compat,
			bindless_layout,
			bindless_set,
		}
	}
}

impl PipelineManager for VkPipelineManager {
	fn create_shader(&self, desc: ShaderBuilder) -> RhiResult<Box<dyn Shader>> {
		if desc.code.len() % 4 != 0 {
			return Err(RhiError::ShaderCompilation(
				"SPIR-V code length must be a multiple of 4 bytes".into(),
			));
		}

		let words: Vec<u32> = if (desc.code.as_ptr() as usize).is_multiple_of(std::mem::align_of::<u32>()) {
			unsafe { std::slice::from_raw_parts(desc.code.as_ptr() as *const u32, desc.code.len() / 4).to_vec() }
		} else {
			let mut words = vec![0u32; desc.code.len() / 4];
			unsafe {
				std::ptr::copy_nonoverlapping(desc.code.as_ptr(), words.as_mut_ptr() as *mut u8, desc.code.len());
			}
			words
		};

		let info = vk::ShaderModuleCreateInfo::default().code(&words);
		let module = unsafe {
			self
				.device
				.create_shader_module(&info, None)
				.map_err(|e| RhiError::ShaderCompilation(format!("Failed to create shader module: {e}")))?
		};

		Ok(Box::new(VkShader::new(&self.device, module, desc.stage, desc.entry)))
	}

	fn create_pipeline_layout(&self, desc: PipelineLayoutBuilder) -> RhiResult<Arc<dyn PipelineLayout>> {
		let layout = VkPipelineLayout::create(&self.device, self.bindless_layout, &desc.push)?;
		Ok(Arc::new(layout))
	}

	fn create_pipeline_graphics(&self, desc: PipelineGraphicsBuilder) -> RhiResult<Arc<dyn PipelineGraphics>> {
		let pipeline = VkPipelineGraphics::create(&self.device, &self.compat, self.bindless_set, desc)?;
		Ok(Arc::new(pipeline))
	}

	fn create_pipeline_compute(&self, desc: PipelineComputeBuilder) -> RhiResult<Arc<dyn PipelineCompute>> {
		let pipeline = VkPipelineCompute::create(&self.device, self.compat.pipeline_cache, self.bindless_set, desc)?;
		Ok(Arc::new(pipeline))
	}
}
