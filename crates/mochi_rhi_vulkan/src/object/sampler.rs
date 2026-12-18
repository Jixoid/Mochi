// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::sync::Arc;
use ash::vk;

use mochi_rhi::Sampler2;


pub(crate) struct Sampler2Inner {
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
pub(crate) struct VkSampler2 {
	inner: Arc<Sampler2Inner>,
}

unsafe impl Send for VkSampler2 {}
unsafe impl Sync for VkSampler2 {}

impl VkSampler2 {
	pub(crate) fn new(device: &ash::Device, handle: vk::Sampler) -> Self {
		Self {
			inner: Arc::new(Sampler2Inner {
				device: device.clone(),
				handle,
			}),
		}
	}

	pub(crate) fn handle(&self) -> vk::Sampler {
		self.inner.handle
	}
}

impl Sampler2 for VkSampler2 {}
