// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::sync::Arc;
use ash::vk;

use mochi_rhi::{Shader, ShaderStage};


pub(crate) struct ShaderInner {
	device: ash::Device,
	handle: vk::ShaderModule,
	stage: ShaderStage,
	entry: String,
}

unsafe impl Send for ShaderInner {}
unsafe impl Sync for ShaderInner {}

impl Drop for ShaderInner {
	fn drop(&mut self) {
		if self.handle != vk::ShaderModule::null() {
			unsafe {
				self.device.destroy_shader_module(self.handle, None);
			}
			self.handle = vk::ShaderModule::null();
		}
	}
}

#[derive(Clone)]
pub(crate) struct VkShader {
	inner: Arc<ShaderInner>,
}

unsafe impl Send for VkShader {}
unsafe impl Sync for VkShader {}

impl VkShader {
	pub(crate) fn new(device: &ash::Device, handle: vk::ShaderModule, stage: ShaderStage, entry: &str) -> Self {
		Self {
			inner: Arc::new(ShaderInner {
				device: device.clone(),
				handle,
				stage,
				entry: entry.to_string(),
			}),
		}
	}

	pub(crate) fn handle(&self) -> vk::ShaderModule {
		self.inner.handle
	}

	pub(crate) fn stage(&self) -> ShaderStage {
		self.inner.stage
	}

	pub(crate) fn entry(&self) -> &str {
		&self.inner.entry
	}
}

impl Shader for VkShader {}
