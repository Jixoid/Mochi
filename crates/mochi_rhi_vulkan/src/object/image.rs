// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::sync::{Arc, Mutex};
use ash::vk;
use gpu_allocator::vulkan::{Allocation, Allocator};

use mochi_rhi::{Format, Image2, MsaaSamples};


pub(crate) struct Image2Inner {
	device: ash::Device,
	allocator: Option<Arc<Mutex<Allocator>>>,
	handle: vk::Image,
	allocation: Option<Allocation>,
	width: u32,
	height: u32,
	depth: u32,
	format: Format,
	mip_levels: u32,
	array_layers: u32,
	samples: MsaaSamples,
}

unsafe impl Send for Image2Inner {}
unsafe impl Sync for Image2Inner {}

impl Drop for Image2Inner {
	fn drop(&mut self) {
		if self.handle != vk::Image::null() {
			unsafe {
				self.device.destroy_image(self.handle, None);
			}
			self.handle = vk::Image::null();
		}
		if let (Some(allocator), Some(alloc)) = (&self.allocator, self.allocation.take()) {
			let mut lock = allocator.lock().unwrap();
			let _ = lock.free(alloc);
		}
	}
}

#[derive(Clone)]
pub(crate) struct VkImage2 {
	inner: Arc<Mutex<Image2Inner>>,
}

unsafe impl Send for VkImage2 {}
unsafe impl Sync for VkImage2 {}

impl VkImage2 {
	#[allow(clippy::too_many_arguments)]
	pub(crate) fn new(
		device: &ash::Device,
		allocator: Arc<Mutex<Allocator>>,
		handle: vk::Image,
		allocation: Allocation,
		width: u32,
		height: u32,
		depth: u32,
		format: Format,
		mip_levels: u32,
		array_layers: u32,
		samples: MsaaSamples,
	) -> Self {
		Self {
			inner: Arc::new(Mutex::new(Image2Inner {
				device: device.clone(),
				allocator: Some(allocator),
				handle,
				allocation: Some(allocation),
				width,
				height,
				depth,
				format,
				mip_levels,
				array_layers,
				samples,
			})),
		}
	}

	pub(crate) fn handle(&self) -> vk::Image {
		self.inner.lock().unwrap().handle
	}

	pub(crate) fn format(&self) -> Format {
		self.inner.lock().unwrap().format
	}
}

impl Image2 for VkImage2 {
	fn extent(&self) -> (u32, u32) {
		let inner = self.inner.lock().unwrap();
		(inner.width, inner.height)
	}

	fn depth(&self) -> u32 {
		self.inner.lock().unwrap().depth
	}

	fn format(&self) -> Format {
		self.inner.lock().unwrap().format
	}

	fn mip_levels(&self) -> u32 {
		self.inner.lock().unwrap().mip_levels
	}

	fn array_layers(&self) -> u32 {
		self.inner.lock().unwrap().array_layers
	}

	fn samples(&self) -> MsaaSamples {
		self.inner.lock().unwrap().samples
	}
}
