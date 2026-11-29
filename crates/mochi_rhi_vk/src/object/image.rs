/*
	This file is part of QAOS

	This file is licensed under the GNU General Public License version 3 (GPL3).

	You should have received a copy of the GNU General Public License
	along with QAOS. If not, see <https://www.gnu.org/licenses/>.

	Copyright (c) 2025-2026 by Kadir Aydın.
*/


use std::sync::{Arc, Mutex};
use ash::vk;
use gpu_allocator::vulkan::{Allocation, Allocator};

use mochi_rhi::{Format, Image2};


pub struct Image2Inner {
	device: ash::Device,
	allocator: Option<Arc<Mutex<Allocator>>>,
	handle: vk::Image,
	allocation: Option<Allocation>,
	width: u32,
	height: u32,
	format: Format,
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
pub struct VkImage2 {
	inner: Arc<Mutex<Image2Inner>>,
}

unsafe impl Send for VkImage2 {}
unsafe impl Sync for VkImage2 {}

impl VkImage2 {
	pub fn new(
		device: &ash::Device,
		allocator: Arc<Mutex<Allocator>>,
		handle: vk::Image,
		allocation: Allocation,
		width: u32,
		height: u32,
		format: Format,
	) -> Self {
		Self {
			inner: Arc::new(Mutex::new(Image2Inner {
				device: device.clone(),
				allocator: Some(allocator),
				handle,
				allocation: Some(allocation),
				width,
				height,
				format,
			})),
		}
	}

	pub fn new_unowned(device: &ash::Device, handle: vk::Image, width: u32, height: u32, format: Format) -> Self {
		Self {
			inner: Arc::new(Mutex::new(Image2Inner {
				device: device.clone(),
				allocator: None,
				handle,
				allocation: None,
				width,
				height,
				format,
			})),
		}
	}

	pub fn handle(&self) -> vk::Image {
		self.inner.lock().unwrap().handle
	}

	pub fn width(&self) -> u32 {
		self.inner.lock().unwrap().width
	}

	pub fn height(&self) -> u32 {
		self.inner.lock().unwrap().height
	}

	pub fn format(&self) -> Format {
		self.inner.lock().unwrap().format
	}
}

impl Image2 for VkImage2 {
	fn extent(&self) -> (u32, u32) {
		let inner = self.inner.lock().unwrap();
		(inner.width, inner.height)
	}

	fn format(&self) -> Format {
		self.inner.lock().unwrap().format
	}
}
