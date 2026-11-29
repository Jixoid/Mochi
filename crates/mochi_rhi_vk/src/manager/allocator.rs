/*
	This file is part of QAOS

	This file is licensed under the GNU General Public License version 3 (GPL3).

	You should have received a copy of the GNU General Public License
	along with QAOS. If not, see <https://www.gnu.org/licenses/>.

	Copyright (c) 2025-2026 by Kadir Aydın.
*/


use std::sync::{Arc, Mutex};
use ash::vk;
use gpu_allocator::vulkan::{AllocationCreateDesc, AllocationScheme, Allocator as GpuAllocator};

use mochi_rhi::{
	AllocationCreate, AllocationLocation, Allocator, AllocatorStatisticsHelper, Buffer, BufferBuilder, BufferUsage, Format, Image2,
	Image2Builder, ImageTiling, ImageUsage, MsaaSamples, RhiError, RhiResult, Sampler2, Sampler2Builder, SamplerAddressMode, View2,
	View2Builder,
};

use crate::convert::{
	to_vk_address_mode, to_vk_buffer_usage, to_vk_filter, to_vk_format, to_vk_image_tiling, to_vk_image_usage, to_vk_sample_count,
};
use crate::manager::DeviceCompat;
use crate::object::{VkBuffer, VkImage2, VkSampler2, VkView2};


#[derive(Clone)]
pub struct VkAllocator {
	device: ash::Device,
	allocator: Arc<Mutex<GpuAllocator>>,
	compat: Arc<DeviceCompat>,
}

unsafe impl Send for VkAllocator {}
unsafe impl Sync for VkAllocator {}

impl VkAllocator {
	pub fn new(device: &ash::Device, allocator: Arc<Mutex<GpuAllocator>>, compat: Arc<DeviceCompat>) -> Self {
		Self {
			device: device.clone(),
			allocator,
			compat,
		}
	}

	pub fn allocator(&self) -> &Arc<Mutex<GpuAllocator>> {
		&self.allocator
	}
}

impl Allocator for VkAllocator {
	fn try_alloc_buffer(&self, desc: BufferBuilder) -> RhiResult<Box<dyn Buffer>> {
		let usage = desc.usage.unwrap_or(BufferUsage::empty());
		let create = desc.create.unwrap_or(AllocationCreate::empty());
		let location = desc.location.unwrap_or(AllocationLocation::Auto);

		let vk_usage = to_vk_buffer_usage(usage);
		let buffer_info = vk::BufferCreateInfo::default()
			.size(desc.size)
			.usage(vk_usage)
			.sharing_mode(vk::SharingMode::EXCLUSIVE);

		let buffer = unsafe {
			self
				.device
				.create_buffer(&buffer_info, None)
				.map_err(|e| RhiError::ResourceCreation(format!("Failed to create buffer: {e}")))?
		};

		let requirements = unsafe { self.device.get_buffer_memory_requirements(buffer) };

		let mem_location = match location {
			AllocationLocation::PreferHost => gpu_allocator::MemoryLocation::CpuToGpu,
			AllocationLocation::PreferDevice => gpu_allocator::MemoryLocation::GpuOnly,
			AllocationLocation::Auto => {
				if create.contains(AllocationCreate::HostSequentialWrite)
					|| create.contains(AllocationCreate::HostRandomAccess)
					|| create.contains(AllocationCreate::Mapped)
				{
					gpu_allocator::MemoryLocation::CpuToGpu
				} else {
					gpu_allocator::MemoryLocation::GpuOnly
				}
			}
		};

		let alloc_desc = AllocationCreateDesc {
			name: "VkBuffer",
			requirements,
			location: mem_location,
			linear: true,
			allocation_scheme: AllocationScheme::GpuAllocatorManaged,
		};

		let allocation = self
			.allocator
			.lock()
			.unwrap()
			.allocate(&alloc_desc)
			.map_err(|_| RhiError::OutOfMemory)?;

		unsafe {
			self
				.device
				.bind_buffer_memory(buffer, allocation.memory(), allocation.offset())
				.map_err(|e| RhiError::BackendError(format!("Failed to bind buffer memory: {e}")))?;
		}

		let device_address = if usage.contains(BufferUsage::DeviceAddress) {
			let addr_info = vk::BufferDeviceAddressInfo::default().buffer(buffer);
			if self.compat.caps.has_buffer_device_address_core {
				unsafe { self.device.get_buffer_device_address(&addr_info) }
			} else if let Some(bda_khr) = &self.compat.buffer_device_address_khr {
				unsafe { bda_khr.get_buffer_device_address(&addr_info) }
			} else {
				0
			}
		} else {
			0
		};

		Ok(Box::new(VkBuffer::new(
			&self.device,
			self.allocator.clone(),
			buffer,
			allocation,
			desc.size,
			device_address,
		)))
	}

	fn try_alloc_image2(&self, desc: Image2Builder) -> RhiResult<Box<dyn Image2>> {
		let usage = desc.usage.unwrap_or(ImageUsage::Sampled);
		let tiling = desc.tiling.unwrap_or(ImageTiling::Optimal);
		let location = desc.location.unwrap_or(AllocationLocation::PreferDevice);
		let samples = desc.samples.unwrap_or(MsaaSamples::Off);

		let vk_format = to_vk_format(desc.format);
		let vk_usage = to_vk_image_usage(usage);
		let vk_tiling = to_vk_image_tiling(tiling);
		let vk_samples = to_vk_sample_count(samples);

		let extent = vk::Extent3D {
			width: desc.width,
			height: desc.height,
			depth: 1,
		};

		let image_info = vk::ImageCreateInfo::default()
			.image_type(vk::ImageType::TYPE_2D)
			.format(vk_format)
			.extent(extent)
			.mip_levels(1)
			.array_layers(1)
			.samples(vk_samples)
			.tiling(vk_tiling)
			.usage(vk_usage)
			.sharing_mode(vk::SharingMode::EXCLUSIVE)
			.initial_layout(vk::ImageLayout::UNDEFINED);

		let image = unsafe {
			self
				.device
				.create_image(&image_info, None)
				.map_err(|e| RhiError::ResourceCreation(format!("Failed to create image: {e}")))?
		};

		let requirements = unsafe { self.device.get_image_memory_requirements(image) };

		let mem_location = match location {
			AllocationLocation::PreferHost => gpu_allocator::MemoryLocation::CpuToGpu,
			_ => gpu_allocator::MemoryLocation::GpuOnly,
		};

		let alloc_desc = AllocationCreateDesc {
			name: "VkImage2",
			requirements,
			location: mem_location,
			linear: tiling == ImageTiling::Linear,
			allocation_scheme: AllocationScheme::GpuAllocatorManaged,
		};

		let allocation = self
			.allocator
			.lock()
			.unwrap()
			.allocate(&alloc_desc)
			.map_err(|_| RhiError::OutOfMemory)?;

		unsafe {
			self
				.device
				.bind_image_memory(image, allocation.memory(), allocation.offset())
				.map_err(|e| RhiError::BackendError(format!("Failed to bind image memory: {e}")))?;
		}

		Ok(Box::new(VkImage2::new(
			&self.device,
			self.allocator.clone(),
			image,
			allocation,
			desc.width,
			desc.height,
			desc.format,
		)))
	}

	fn try_alloc_sampler2(&self, desc: Sampler2Builder) -> RhiResult<Box<dyn Sampler2>> {
		let is_clamp_to_border = desc.address_mode[0] == SamplerAddressMode::ClampToBorder;
		let anisotropy = self.compat.caps.has_sampler_anisotropy && !is_clamp_to_border;
		let border_color = if is_clamp_to_border {
			vk::BorderColor::FLOAT_OPAQUE_WHITE
		} else {
			vk::BorderColor::INT_OPAQUE_BLACK
		};

		let sampler_info = vk::SamplerCreateInfo::default()
			.mag_filter(to_vk_filter(desc.mag_filter))
			.min_filter(to_vk_filter(desc.min_filter))
			.address_mode_u(to_vk_address_mode(desc.address_mode[0]))
			.address_mode_v(to_vk_address_mode(desc.address_mode[1]))
			.address_mode_w(to_vk_address_mode(desc.address_mode[2]))
			.anisotropy_enable(anisotropy)
			.max_anisotropy(if anisotropy { 16.0 } else { 1.0 })
			.border_color(border_color)
			.unnormalized_coordinates(false)
			.compare_enable(false)
			.compare_op(vk::CompareOp::ALWAYS)
			.mipmap_mode(vk::SamplerMipmapMode::LINEAR);

		let sampler = unsafe {
			self
				.device
				.create_sampler(&sampler_info, None)
				.map_err(|e| RhiError::ResourceCreation(format!("Failed to create sampler: {e}")))?
		};

		Ok(Box::new(VkSampler2::new(&self.device, sampler)))
	}

	fn try_alloc_view2(&self, desc: View2Builder) -> RhiResult<Box<dyn View2>> {
		let vk_image = desc
			.image
			.as_any()
			.downcast_ref::<VkImage2>()
			.ok_or_else(|| RhiError::ResourceCreation("Invalid Image2 backend type".into()))?;

		let is_depth = matches!(
			desc.format,
			Format::Depth32f | Format::Depth24Stencil8 | Format::Depth16 | Format::Depth32fStencil8
		);

		let aspect_mask = if is_depth {
			vk::ImageAspectFlags::DEPTH
		} else {
			vk::ImageAspectFlags::COLOR
		};

		let view_info = vk::ImageViewCreateInfo::default()
			.image(vk_image.handle())
			.view_type(vk::ImageViewType::TYPE_2D)
			.format(to_vk_format(desc.format))
			.subresource_range(vk::ImageSubresourceRange {
				aspect_mask,
				base_mip_level: 0,
				level_count: 1,
				base_array_layer: 0,
				layer_count: 1,
			});

		let view = unsafe {
			self
				.device
				.create_image_view(&view_info, None)
				.map_err(|e| RhiError::ResourceCreation(format!("Failed to create image view: {e}")))?
		};

		Ok(Box::new(VkView2::new(&self.device, view)))
	}

	fn get_statistics(&self) -> Option<AllocatorStatisticsHelper> {
		None
	}
}
