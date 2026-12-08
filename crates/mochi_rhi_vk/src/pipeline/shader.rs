// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use std::sync::Arc;
use ash::vk;

use mochi_rhi::{Shader, ShaderStage};


pub struct ShaderInner {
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
pub struct VkShader {
	inner: Arc<ShaderInner>,
}

unsafe impl Send for VkShader {}
unsafe impl Sync for VkShader {}

impl VkShader {
	pub fn new(device: &ash::Device, handle: vk::ShaderModule, stage: ShaderStage, entry: &str) -> Self {
		Self {
			inner: Arc::new(ShaderInner {
				device: device.clone(),
				handle,
				stage,
				entry: entry.to_string(),
			}),
		}
	}

	pub fn handle(&self) -> vk::ShaderModule {
		self.inner.handle
	}

	pub fn stage(&self) -> ShaderStage {
		self.inner.stage
	}

	pub fn entry(&self) -> &str {
		&self.inner.entry
	}
}

impl Shader for VkShader {}
