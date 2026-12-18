// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::sync::Arc;
use ash::vk;

use mochi_rhi::View2;


pub(crate) struct View2Inner {
	device: ash::Device,
	handle: vk::ImageView,
	base_mip_level: u32,
	base_array_layer: u32,
}

unsafe impl Send for View2Inner {}
unsafe impl Sync for View2Inner {}

impl Drop for View2Inner {
	fn drop(&mut self) {
		if self.handle != vk::ImageView::null() {
			unsafe {
				self.device.destroy_image_view(self.handle, None);
			}
			self.handle = vk::ImageView::null();
		}
	}
}

#[derive(Clone)]
pub(crate) struct VkView2 {
	inner: Arc<View2Inner>,
}

unsafe impl Send for VkView2 {}
unsafe impl Sync for VkView2 {}

impl VkView2 {
	#[allow(dead_code)]
	pub(crate) fn new(device: &ash::Device, handle: vk::ImageView) -> Self {
		Self::with_range(device, handle, 0, 0)
	}

	pub(crate) fn with_range(device: &ash::Device, handle: vk::ImageView, base_mip_level: u32, base_array_layer: u32) -> Self {
		Self {
			inner: Arc::new(View2Inner {
				device: device.clone(),
				handle,
				base_mip_level,
				base_array_layer,
			}),
		}
	}

	pub(crate) fn handle(&self) -> vk::ImageView {
		self.inner.handle
	}

	pub(crate) fn base_mip_level(&self) -> u32 {
		self.inner.base_mip_level
	}

	pub(crate) fn base_array_layer(&self) -> u32 {
		self.inner.base_array_layer
	}
}

impl View2 for VkView2 {}
