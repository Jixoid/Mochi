// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use ash::vk;

use mochi_rhi::{QueryPool, RhiError, RhiResult};


pub struct VkQueryPool {
	device: ash::Device,
	handle: vk::QueryPool,
	count: u32,
	timestamp_period_ns: f32,
}

unsafe impl Send for VkQueryPool {}
unsafe impl Sync for VkQueryPool {}

impl VkQueryPool {
	pub fn new(device: &ash::Device, count: u32, timestamp_period_ns: f32) -> RhiResult<Self> {
		let info = vk::QueryPoolCreateInfo::default()
			.query_type(vk::QueryType::TIMESTAMP)
			.query_count(count.max(1));

		let handle = unsafe {
			device
				.create_query_pool(&info, None)
				.map_err(|e| RhiError::ResourceCreation(format!("Failed to create timestamp query pool: {e}")))?
		};

		Ok(Self {
			device: device.clone(),
			handle,
			count: count.max(1),
			timestamp_period_ns,
		})
	}

	pub fn handle(&self) -> vk::QueryPool {
		self.handle
	}
}

impl Drop for VkQueryPool {
	fn drop(&mut self) {
		if self.handle != vk::QueryPool::null() {
			unsafe {
				self.device.destroy_query_pool(self.handle, None);
			}
			self.handle = vk::QueryPool::null();
		}
	}
}

impl QueryPool for VkQueryPool {
	fn count(&self) -> u32 {
		self.count
	}

	fn timestamp_period_ns(&self) -> f32 {
		self.timestamp_period_ns
	}

	fn get_results(&self, first: u32, count: u32) -> RhiResult<Vec<u64>> {
		if first.saturating_add(count) > self.count {
			return Err(RhiError::BackendError("Query range out of bounds".into()));
		}
		if count == 0 {
			return Ok(Vec::new());
		}

		let mut data = vec![0u64; count as usize];
		unsafe {
			self
				.device
				.get_query_pool_results(
					self.handle,
					first,
					&mut data,
					vk::QueryResultFlags::TYPE_64 | vk::QueryResultFlags::WAIT,
				)
				.map_err(|e| RhiError::BackendError(format!("Failed to read query pool results: {e}")))?;
		}
		Ok(data)
	}

	fn try_get_results(&self, first: u32, count: u32) -> RhiResult<Option<Vec<u64>>> {
		if first.saturating_add(count) > self.count {
			return Err(RhiError::BackendError("Query range out of bounds".into()));
		}
		if count == 0 {
			return Ok(Some(Vec::new()));
		}

		let mut data = vec![0u64; count as usize];
		let res = unsafe {
			self
				.device
				.get_query_pool_results(self.handle, first, &mut data, vk::QueryResultFlags::TYPE_64)
		};
		match res {
			Ok(()) => Ok(Some(data)),
			Err(vk::Result::NOT_READY) => Ok(None),
			Err(e) => Err(RhiError::BackendError(format!("Failed to read query pool results: {e}"))),
		}
	}
}
