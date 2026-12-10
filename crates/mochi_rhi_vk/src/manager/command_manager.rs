// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use std::sync::{Arc, Mutex};
use ash::vk;

use mochi_rhi::{Command, CommandManager, RhiError, RhiResult};

use crate::command::VkCommand;
use crate::manager::DeviceCompat;


pub struct CommandManagerInner {
	device: ash::Device,
	command_pool: vk::CommandPool,
	queue: vk::Queue,
	compat: Arc<DeviceCompat>,
	submit_lock: Mutex<()>,
}

unsafe impl Send for CommandManagerInner {}
unsafe impl Sync for CommandManagerInner {}

impl Drop for CommandManagerInner {
	fn drop(&mut self) {
		if self.command_pool != vk::CommandPool::null() {
			unsafe {
				self.device.destroy_command_pool(self.command_pool, None);
			}
			self.command_pool = vk::CommandPool::null();
		}
	}
}

#[derive(Clone)]
pub struct VkCommandManager {
	inner: Arc<CommandManagerInner>,
}

unsafe impl Send for VkCommandManager {}
unsafe impl Sync for VkCommandManager {}

impl VkCommandManager {
	pub fn new(device: &ash::Device, queue_family: u32, queue: vk::Queue, compat: Arc<DeviceCompat>) -> RhiResult<Self> {
		let pool_info = vk::CommandPoolCreateInfo::default()
			.flags(vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER)
			.queue_family_index(queue_family);

		let command_pool = unsafe {
			device
				.create_command_pool(&pool_info, None)
				.map_err(|e| RhiError::BackendError(format!("Failed to create command pool: {e}")))?
		};

		Ok(Self {
			inner: Arc::new(CommandManagerInner {
				device: device.clone(),
				command_pool,
				queue,
				compat,
				submit_lock: Mutex::new(()),
			}),
		})
	}
}

impl CommandManager for VkCommandManager {
	fn allocate_graphics_command(&self) -> RhiResult<Box<dyn Command>> {
		let alloc_info = vk::CommandBufferAllocateInfo::default()
			.command_pool(self.inner.command_pool)
			.level(vk::CommandBufferLevel::PRIMARY)
			.command_buffer_count(1);

		let bufs = unsafe {
			self
				.inner
				.device
				.allocate_command_buffers(&alloc_info)
				.map_err(|e| RhiError::BackendError(format!("Failed to allocate command buffer: {e}")))?
		};

		Ok(Box::new(VkCommand::new(&self.inner.device, bufs[0], self.inner.compat.clone())))
	}

	fn submit(&self, cmd: &dyn Command) {
		let vk_cmd = cmd.as_any().downcast_ref::<VkCommand>().expect("Invalid Command backend type");

		let cmds = [vk_cmd.handle()];
		let submit_info = vk::SubmitInfo::default().command_buffers(&cmds);
		let submits = [submit_info];

		let _guard = self.inner.submit_lock.lock().unwrap();
		unsafe {
			self
				.inner
				.device
				.queue_submit(self.inner.queue, &submits, vk::Fence::null())
				.expect("queue_submit failed");
		}
	}

	fn submit_sync(&self, cmd: &dyn Command) {
		mochi_rhi::SYNC_SUBMITS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
		let vk_cmd = cmd.as_any().downcast_ref::<VkCommand>().expect("Invalid Command backend type");

		let fence = unsafe {
			self
				.inner
				.device
				.create_fence(&vk::FenceCreateInfo::default(), None)
				.expect("Failed to create sync fence")
		};

		let cmds = [vk_cmd.handle()];
		let submit_info = vk::SubmitInfo::default().command_buffers(&cmds);
		let submits = [submit_info];

		{
			let _guard = self.inner.submit_lock.lock().unwrap();
			unsafe {
				self
					.inner
					.device
					.queue_submit(self.inner.queue, &submits, fence)
					.expect("queue_submit failed");
			}
		}

		unsafe {
			self
				.inner
				.device
				.wait_for_fences(&[fence], true, u64::MAX)
				.expect("wait_for_fences failed");
			self.inner.device.destroy_fence(fence, None);
		}
	}
}
