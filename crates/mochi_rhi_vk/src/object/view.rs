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

use mochi_rhi::View2;


pub struct View2Inner {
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
pub struct VkView2 {
	inner: Arc<View2Inner>,
}

unsafe impl Send for VkView2 {}
unsafe impl Sync for VkView2 {}

impl VkView2 {
	#[allow(dead_code)]
	pub fn new(device: &ash::Device, handle: vk::ImageView) -> Self {
		Self::with_range(device, handle, 0, 0)
	}

	pub fn with_range(device: &ash::Device, handle: vk::ImageView, base_mip_level: u32, base_array_layer: u32) -> Self {
		Self {
			inner: Arc::new(View2Inner {
				device: device.clone(),
				handle,
				base_mip_level,
				base_array_layer,
			}),
		}
	}

	pub fn handle(&self) -> vk::ImageView {
		self.inner.handle
	}

	pub fn base_mip_level(&self) -> u32 {
		self.inner.base_mip_level
	}

	pub fn base_array_layer(&self) -> u32 {
		self.inner.base_array_layer
	}
}

impl View2 for VkView2 {}
