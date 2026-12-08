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

use mochi_rhi::Sampler2;


pub struct Sampler2Inner {
	device: ash::Device,
	handle: vk::Sampler,
}

unsafe impl Send for Sampler2Inner {}
unsafe impl Sync for Sampler2Inner {}

impl Drop for Sampler2Inner {
	fn drop(&mut self) {
		if self.handle != vk::Sampler::null() {
			unsafe {
				self.device.destroy_sampler(self.handle, None);
			}
			self.handle = vk::Sampler::null();
		}
	}
}

#[derive(Clone)]
pub struct VkSampler2 {
	inner: Arc<Sampler2Inner>,
}

unsafe impl Send for VkSampler2 {}
unsafe impl Sync for VkSampler2 {}

impl VkSampler2 {
	pub fn new(device: &ash::Device, handle: vk::Sampler) -> Self {
		Self {
			inner: Arc::new(Sampler2Inner {
				device: device.clone(),
				handle,
			}),
		}
	}

	pub fn handle(&self) -> vk::Sampler {
		self.inner.handle
	}
}

impl Sampler2 for VkSampler2 {}
