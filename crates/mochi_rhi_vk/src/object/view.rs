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
	pub fn new(device: &ash::Device, handle: vk::ImageView) -> Self {
		Self {
			inner: Arc::new(View2Inner {
				device: device.clone(),
				handle,
			}),
		}
	}

	pub fn handle(&self) -> vk::ImageView {
		self.inner.handle
	}
}

impl View2 for VkView2 {}
