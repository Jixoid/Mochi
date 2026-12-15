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


pub struct SemaphoreInner {
	device: ash::Device,
	handle: vk::Semaphore,
}

unsafe impl Send for SemaphoreInner {}
unsafe impl Sync for SemaphoreInner {}

impl Drop for SemaphoreInner {
	fn drop(&mut self) {
		if self.handle != vk::Semaphore::null() {
			unsafe {
				self.device.destroy_semaphore(self.handle, None);
			}
			self.handle = vk::Semaphore::null();
		}
	}
}

#[derive(Clone)]
pub struct VkSemaphore {
	inner: Arc<SemaphoreInner>,
}

unsafe impl Send for VkSemaphore {}
unsafe impl Sync for VkSemaphore {}

impl VkSemaphore {
	pub fn new(device: &ash::Device, handle: vk::Semaphore) -> Self {
		Self {
			inner: Arc::new(SemaphoreInner {
				device: device.clone(),
				handle,
			}),
		}
	}

	pub fn handle(&self) -> vk::Semaphore {
		self.inner.handle
	}
}


pub struct FenceInner {
	device: ash::Device,
	handle: vk::Fence,
}

unsafe impl Send for FenceInner {}
unsafe impl Sync for FenceInner {}

impl Drop for FenceInner {
	fn drop(&mut self) {
		if self.handle != vk::Fence::null() {
			unsafe {
				self.device.destroy_fence(self.handle, None);
			}
			self.handle = vk::Fence::null();
		}
	}
}

#[derive(Clone)]
pub struct VkFence {
	inner: Arc<FenceInner>,
}

unsafe impl Send for VkFence {}
unsafe impl Sync for VkFence {}

impl VkFence {
	pub fn new(device: &ash::Device, handle: vk::Fence) -> Self {
		Self {
			inner: Arc::new(FenceInner {
				device: device.clone(),
				handle,
			}),
		}
	}

	pub fn handle(&self) -> vk::Fence {
		self.inner.handle
	}
}
