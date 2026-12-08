// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use std::sync::Mutex;
use ash::vk;

use mochi_rhi::{RhiError, RhiResult};


const MAX_BINDLESS_TEXTURES: u32 = 4096;


pub struct VkBindlessHeap {
	pub layout: vk::DescriptorSetLayout,
	pub pool: vk::DescriptorPool,
	pub set: vk::DescriptorSet,
	pub next_id: Mutex<u32>,
}

impl VkBindlessHeap {
	pub(crate) fn new(device: &ash::Device) -> RhiResult<Self> {
		let binding = vk::DescriptorSetLayoutBinding::default()
			.binding(0)
			.descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
			.descriptor_count(MAX_BINDLESS_TEXTURES)
			.stage_flags(vk::ShaderStageFlags::ALL);

		let binding_flags = [vk::DescriptorBindingFlags::PARTIALLY_BOUND | vk::DescriptorBindingFlags::UPDATE_AFTER_BIND];
		let mut binding_flags_info = vk::DescriptorSetLayoutBindingFlagsCreateInfo::default().binding_flags(&binding_flags);

		let bindings = [binding];
		let layout_info = vk::DescriptorSetLayoutCreateInfo::default()
			.flags(vk::DescriptorSetLayoutCreateFlags::UPDATE_AFTER_BIND_POOL)
			.bindings(&bindings)
			.push_next(&mut binding_flags_info);

		let layout = unsafe {
			device
				.create_descriptor_set_layout(&layout_info, None)
				.map_err(|e| RhiError::InitializationFailed(format!("Failed to create bindless set layout: {e}")))?
		};

		let pool_size = [vk::DescriptorPoolSize::default()
			.ty(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
			.descriptor_count(MAX_BINDLESS_TEXTURES)];

		let pool_info = vk::DescriptorPoolCreateInfo::default()
			.flags(vk::DescriptorPoolCreateFlags::UPDATE_AFTER_BIND)
			.max_sets(1)
			.pool_sizes(&pool_size);

		let pool = unsafe {
			device
				.create_descriptor_pool(&pool_info, None)
				.map_err(|e| RhiError::InitializationFailed(format!("Failed to create bindless pool: {e}")))?
		};

		let set_layouts = [layout];
		let alloc_info = vk::DescriptorSetAllocateInfo::default()
			.descriptor_pool(pool)
			.set_layouts(&set_layouts);

		let sets = unsafe {
			device
				.allocate_descriptor_sets(&alloc_info)
				.map_err(|e| RhiError::InitializationFailed(format!("Failed to allocate bindless descriptor set: {e}")))?
		};

		Ok(Self {
			layout,
			pool,
			set: sets[0],
			next_id: Mutex::new(0),
		})
	}

	pub(crate) fn write_raw(&self, device: &ash::Device, view: vk::ImageView, sampler: vk::Sampler) -> u32 {
		let mut lock = self.next_id.lock().unwrap();
		let id = *lock;
		*lock += 1;
		drop(lock);
		self.update_raw(device, id, view, sampler);
		id
	}

	pub(crate) fn update_raw(&self, device: &ash::Device, id: u32, view: vk::ImageView, sampler: vk::Sampler) {
		let image_info = [vk::DescriptorImageInfo::default()
			.sampler(sampler)
			.image_view(view)
			.image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];

		let write = [vk::WriteDescriptorSet::default()
			.dst_set(self.set)
			.dst_binding(0)
			.dst_array_element(id)
			.descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
			.image_info(&image_info)];

		unsafe {
			device.update_descriptor_sets(&write, &[]);
		}
	}

	pub(crate) unsafe fn destroy(&self, device: &ash::Device) {
		unsafe {
			device.destroy_descriptor_pool(self.pool, None);
			device.destroy_descriptor_set_layout(self.layout, None);
		}
	}
}
