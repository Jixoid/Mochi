// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use std::ffi::CString;
use std::sync::Arc;
use ash::vk;

use mochi_rhi::{PipelineCompute, PipelineComputeBuilder, RhiError, RhiResult};

use crate::pipeline::{VkPipelineLayout, VkShader};


pub struct PipelineComputeInner {
	device: ash::Device,
	handle: vk::Pipeline,
	layout: VkPipelineLayout,
	descriptor_set: Option<vk::DescriptorSet>,
}

unsafe impl Send for PipelineComputeInner {}
unsafe impl Sync for PipelineComputeInner {}

impl Drop for PipelineComputeInner {
	fn drop(&mut self) {
		if self.handle != vk::Pipeline::null() {
			unsafe {
				self.device.destroy_pipeline(self.handle, None);
			}
			self.handle = vk::Pipeline::null();
		}
	}
}

#[derive(Clone)]
pub struct VkPipelineCompute {
	inner: Arc<PipelineComputeInner>,
}

unsafe impl Send for VkPipelineCompute {}
unsafe impl Sync for VkPipelineCompute {}

impl VkPipelineCompute {
	pub fn create(device: &ash::Device, descriptor_set: Option<vk::DescriptorSet>, desc: PipelineComputeBuilder<'_>) -> RhiResult<Self> {
		let layout = desc
			.layout
			.as_any()
			.downcast_ref::<VkPipelineLayout>()
			.ok_or_else(|| RhiError::PipelineCreation("Invalid PipelineLayout backend type".into()))?
			.clone();

		let shader = desc
			.shader
			.as_any()
			.downcast_ref::<VkShader>()
			.ok_or_else(|| RhiError::PipelineCreation("Invalid Shader backend type".into()))?;

		let entry_point = CString::new(shader.entry()).unwrap_or_else(|_| CString::new("main").unwrap());
		let stage_info = vk::PipelineShaderStageCreateInfo::default()
			.stage(vk::ShaderStageFlags::COMPUTE)
			.module(shader.handle())
			.name(&entry_point);

		let pipeline_info = vk::ComputePipelineCreateInfo::default().stage(stage_info).layout(layout.handle());

		let pipelines = unsafe {
			device
				.create_compute_pipelines(vk::PipelineCache::null(), &[pipeline_info], None)
				.map_err(|(_, e)| RhiError::PipelineCreation(format!("Failed to create compute pipeline: {e}")))?
		};

		Ok(Self {
			inner: Arc::new(PipelineComputeInner {
				device: device.clone(),
				handle: pipelines[0],
				layout,
				descriptor_set,
			}),
		})
	}

	pub fn handle(&self) -> vk::Pipeline {
		self.inner.handle
	}

	pub fn layout(&self) -> vk::PipelineLayout {
		self.inner.layout.handle()
	}

	pub fn descriptor_set(&self) -> Option<vk::DescriptorSet> {
		self.inner.descriptor_set
	}
}

impl PipelineCompute for VkPipelineCompute {}
