// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::sync::Arc;
use ash::vk;


pub(crate) struct SemaphoreInner {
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
pub(crate) struct VkSemaphore {
	inner: Arc<SemaphoreInner>,
}

unsafe impl Send for VkSemaphore {}
unsafe impl Sync for VkSemaphore {}

impl VkSemaphore {
	pub(crate) fn new(device: &ash::Device, handle: vk::Semaphore) -> Self {
		Self {
			inner: Arc::new(SemaphoreInner {
				device: device.clone(),
				handle,
			}),
		}
	}

	pub(crate) fn handle(&self) -> vk::Semaphore {
		self.inner.handle
	}
}


pub(crate) struct FenceInner {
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
pub(crate) struct VkFence {
	inner: Arc<FenceInner>,
}

unsafe impl Send for VkFence {}
unsafe impl Sync for VkFence {}

impl VkFence {
	pub(crate) fn new(device: &ash::Device, handle: vk::Fence) -> Self {
		Self {
			inner: Arc::new(FenceInner {
				device: device.clone(),
				handle,
			}),
		}
	}

	pub(crate) fn handle(&self) -> vk::Fence {
		self.inner.handle
	}
}
