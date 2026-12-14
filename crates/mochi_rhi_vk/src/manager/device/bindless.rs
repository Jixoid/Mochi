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

use mochi_rhi::{RhiError, RhiResult, Sampler2};


const MAX_BINDLESS_TEXTURES: u32 = 4096;
const MAX_BINDLESS_CUBEMAPS: u32 = 256;
const MAX_BINDLESS_SAMPLERS: u32 = 2048;


pub struct VkBindlessHeap {
	pub layout: vk::DescriptorSetLayout,
	pub pool: vk::DescriptorPool,
	pub set: vk::DescriptorSet,
	pub next_id: Mutex<u32>,
	pub next_cubemap_id: Mutex<u32>,
	pub next_sampler_id: Mutex<u32>,
	standard_samplers: Mutex<Vec<Box<dyn Sampler2>>>,
}

impl VkBindlessHeap {
	pub(crate) fn new(device: &ash::Device) -> RhiResult<Self> {
		let tex_binding = vk::DescriptorSetLayoutBinding::default()
			.binding(0)
			.descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
			.descriptor_count(MAX_BINDLESS_TEXTURES)
			.stage_flags(vk::ShaderStageFlags::ALL);

		let cube_binding = vk::DescriptorSetLayoutBinding::default()
			.binding(1)
			.descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
			.descriptor_count(MAX_BINDLESS_CUBEMAPS)
			.stage_flags(vk::ShaderStageFlags::ALL);

		let sampler_binding = vk::DescriptorSetLayoutBinding::default()
			.binding(2)
			.descriptor_type(vk::DescriptorType::SAMPLER)
			.descriptor_count(MAX_BINDLESS_SAMPLERS)
			.stage_flags(vk::ShaderStageFlags::ALL);

		let binding_flags = [
			vk::DescriptorBindingFlags::PARTIALLY_BOUND | vk::DescriptorBindingFlags::UPDATE_AFTER_BIND,
			vk::DescriptorBindingFlags::PARTIALLY_BOUND | vk::DescriptorBindingFlags::UPDATE_AFTER_BIND,
			vk::DescriptorBindingFlags::PARTIALLY_BOUND | vk::DescriptorBindingFlags::UPDATE_AFTER_BIND,
		];
		let mut binding_flags_info = vk::DescriptorSetLayoutBindingFlagsCreateInfo::default().binding_flags(&binding_flags);

		let bindings = [tex_binding, cube_binding, sampler_binding];
		let layout_info = vk::DescriptorSetLayoutCreateInfo::default()
			.flags(vk::DescriptorSetLayoutCreateFlags::UPDATE_AFTER_BIND_POOL)
			.bindings(&bindings)
			.push_next(&mut binding_flags_info);

		let layout = unsafe {
			device
				.create_descriptor_set_layout(&layout_info, None)
				.map_err(|e| RhiError::InitializationFailed(format!("Failed to create bindless set layout: {e}")))?
		};

		let pool_sizes = [
			vk::DescriptorPoolSize::default()
				.ty(vk::DescriptorType::SAMPLED_IMAGE)
				.descriptor_count(MAX_BINDLESS_TEXTURES + MAX_BINDLESS_CUBEMAPS),
			vk::DescriptorPoolSize::default()
				.ty(vk::DescriptorType::SAMPLER)
				.descriptor_count(MAX_BINDLESS_SAMPLERS),
		];

		let pool_info = vk::DescriptorPoolCreateInfo::default()
			.flags(vk::DescriptorPoolCreateFlags::UPDATE_AFTER_BIND)
			.max_sets(1)
			.pool_sizes(&pool_sizes);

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
			next_cubemap_id: Mutex::new(0),
			next_sampler_id: Mutex::new(0),
			standard_samplers: Mutex::new(Vec::new()),
		})
	}

	pub(crate) fn keep_sampler(&self, sampler: Box<dyn Sampler2>) {
		self.standard_samplers.lock().unwrap().push(sampler);
	}

	pub(crate) fn clear_samplers(&self) {
		self.standard_samplers.lock().unwrap().clear();
	}

	pub(crate) fn write_raw(&self, device: &ash::Device, view: vk::ImageView) -> u32 {
		let mut lock = self.next_id.lock().unwrap();
		let id = *lock;
		*lock += 1;
		drop(lock);
		self.update_raw(device, id, view);
		id
	}

	pub(crate) fn update_raw(&self, device: &ash::Device, id: u32, view: vk::ImageView) {
		self.update_image_binding_raw(device, 0, id, view);
	}

	pub(crate) fn write_cubemap_raw(&self, device: &ash::Device, view: vk::ImageView) -> u32 {
		let mut lock = self.next_cubemap_id.lock().unwrap();
		let id = *lock;
		*lock += 1;
		drop(lock);
		self.update_cubemap_raw(device, id, view);
		id
	}

	pub(crate) fn update_cubemap_raw(&self, device: &ash::Device, id: u32, view: vk::ImageView) {
		self.update_image_binding_raw(device, 1, id, view);
	}

	pub(crate) fn write_sampler_raw(&self, device: &ash::Device, sampler: vk::Sampler) -> u32 {
		let mut lock = self.next_sampler_id.lock().unwrap();
		let id = *lock;
		*lock += 1;
		drop(lock);
		self.update_sampler_raw(device, id, sampler);
		id
	}

	pub(crate) fn update_sampler_raw(&self, device: &ash::Device, id: u32, sampler: vk::Sampler) {
		let sampler_info = [vk::DescriptorImageInfo::default().sampler(sampler)];

		let write = [vk::WriteDescriptorSet::default()
			.dst_set(self.set)
			.dst_binding(2)
			.dst_array_element(id)
			.descriptor_type(vk::DescriptorType::SAMPLER)
			.image_info(&sampler_info)];

		unsafe {
			device.update_descriptor_sets(&write, &[]);
		}
	}

	fn update_image_binding_raw(&self, device: &ash::Device, binding: u32, id: u32, view: vk::ImageView) {
		let image_info = [vk::DescriptorImageInfo::default()
			.image_view(view)
			.image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];

		let write = [vk::WriteDescriptorSet::default()
			.dst_set(self.set)
			.dst_binding(binding)
			.dst_array_element(id)
			.descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
			.image_info(&image_info)];

		unsafe {
			device.update_descriptor_sets(&write, &[]);
		}
	}

	pub(crate) unsafe fn destroy(&self, device: &ash::Device) {
		self.clear_samplers();
		unsafe {
			device.destroy_descriptor_pool(self.pool, None);
			device.destroy_descriptor_set_layout(self.layout, None);
		}
	}
}
