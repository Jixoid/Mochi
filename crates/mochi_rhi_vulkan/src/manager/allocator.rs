// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::sync::{Arc, Mutex};
use ash::vk;
use gpu_allocator::vulkan::{AllocationCreateDesc, AllocationScheme, Allocator as GpuAllocator};

use mochi_rhi::{
	AllocationCreate, AllocationLocation, Allocator, AllocatorStatisticsHelper, Buffer, BufferBuilder, BufferUsage, Format, Image2,
	Image2Builder, ImageTiling, ImageUsage, MsaaSamples, RhiError, RhiResult, Sampler2, Sampler2Builder, SamplerAddressMode, SamplerFilter,
	SamplerMipmapMode, View2, View2Builder,
};

use crate::convert::{
	to_vk_address_mode, to_vk_border_color, to_vk_buffer_usage, to_vk_compare_op, to_vk_filter, to_vk_format, to_vk_image_aspect,
	to_vk_image_create_flags, to_vk_image_tiling, to_vk_image_usage, to_vk_mipmap_mode, to_vk_sample_count, to_vk_view2_type,
};
use crate::manager::DeviceCompat;
use crate::object::{VkBuffer, VkImage2, VkSampler2, VkView2};


#[derive(Clone)]
pub(crate) struct VkAllocator {
	device: ash::Device,
	allocator: Arc<Mutex<GpuAllocator>>,
	compat: Arc<DeviceCompat>,
}

unsafe impl Send for VkAllocator {}
unsafe impl Sync for VkAllocator {}

impl VkAllocator {
	pub(crate) fn new(device: &ash::Device, allocator: Arc<Mutex<GpuAllocator>>, compat: Arc<DeviceCompat>) -> Self {
		Self {
			device: device.clone(),
			allocator,
			compat,
		}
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

		let mip_levels = desc.mip_levels.unwrap_or(1).max(1);
		let array_layers = desc.array_layers.unwrap_or(1).max(1);
		let vk_flags = to_vk_image_create_flags(desc.flags);

		let extent = vk::Extent3D {
			width: desc.width,
			height: desc.height,
			depth: desc.depth.unwrap_or(1),
		};

		let image_info = vk::ImageCreateInfo::default()
			.flags(vk_flags)
			.image_type(if desc.depth.is_some() { vk::ImageType::TYPE_3D } else { vk::ImageType::TYPE_2D })
			.format(vk_format)
			.extent(extent)
			.mip_levels(mip_levels)
			.array_layers(array_layers)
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
			desc.depth.unwrap_or(1),
			desc.format,
			mip_levels,
			array_layers,
			samples,
		)))
	}

	fn try_alloc_sampler2(&self, desc: Sampler2Builder) -> RhiResult<Box<dyn Sampler2>> {
		let is_clamp_to_border = desc.address_mode[0] == SamplerAddressMode::ClampToBorder;
		let (anisotropy_enable, max_anisotropy) = match desc.anisotropy {
			Some(val) if self.compat.caps.has_sampler_anisotropy => (true, val.max(1.0)),
			Some(_) => (false, 1.0),
			None => {
				// With anisotropy, drivers may filter linearly even when the filters are nearest.
				let is_linear = desc.mag_filter == SamplerFilter::Linear && desc.min_filter == SamplerFilter::Linear;
				let enable = self.compat.caps.has_sampler_anisotropy && !is_clamp_to_border && is_linear;
				(enable, if enable { 16.0 } else { 1.0 })
			}
		};

		let border_color = desc.border_color.map(to_vk_border_color).unwrap_or_else(|| {
			if is_clamp_to_border {
				vk::BorderColor::FLOAT_OPAQUE_WHITE
			} else {
				vk::BorderColor::INT_OPAQUE_BLACK
			}
		});

		let max_lod = match desc.max_lod {
			Some(v) if v != f32::MAX => v,
			_ => vk::LOD_CLAMP_NONE,
		};

		let sampler_info = vk::SamplerCreateInfo::default()
			.mag_filter(to_vk_filter(desc.mag_filter))
			.min_filter(to_vk_filter(desc.min_filter))
			.mipmap_mode(to_vk_mipmap_mode(desc.mipmap_mode.unwrap_or(SamplerMipmapMode::Linear)))
			.address_mode_u(to_vk_address_mode(desc.address_mode[0]))
			.address_mode_v(to_vk_address_mode(desc.address_mode[1]))
			.address_mode_w(to_vk_address_mode(desc.address_mode[2]))
			.mip_lod_bias(desc.mip_lod_bias.unwrap_or(0.0))
			.anisotropy_enable(anisotropy_enable)
			.max_anisotropy(max_anisotropy)
			.compare_enable(desc.compare_op.is_some())
			.compare_op(desc.compare_op.map(to_vk_compare_op).unwrap_or(vk::CompareOp::ALWAYS))
			.min_lod(desc.min_lod.unwrap_or(0.0))
			.max_lod(max_lod)
			.border_color(border_color)
			.unnormalized_coordinates(false);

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

		let aspect_mask = desc.aspect.map(to_vk_image_aspect).unwrap_or_else(|| {
			let is_depth = matches!(
				desc.format,
				Format::Depth32f | Format::Depth24Stencil8 | Format::Depth16 | Format::Depth32fStencil8
			);
			if is_depth {
				vk::ImageAspectFlags::DEPTH
			} else {
				vk::ImageAspectFlags::COLOR
			}
		});

		let range = desc.range.unwrap_or_default();
		let view_info = vk::ImageViewCreateInfo::default()
			.image(vk_image.handle())
			.view_type(to_vk_view2_type(desc.view_type.unwrap_or_default()))
			.format(to_vk_format(desc.format))
			.subresource_range(vk::ImageSubresourceRange {
				aspect_mask,
				base_mip_level: range.base_mip_level,
				level_count: range.level_count.unwrap_or(vk::REMAINING_MIP_LEVELS),
				base_array_layer: range.base_array_layer,
				layer_count: range.layer_count.unwrap_or(vk::REMAINING_ARRAY_LAYERS),
			});

		let view = unsafe {
			self
				.device
				.create_image_view(&view_info, None)
				.map_err(|e| RhiError::ResourceCreation(format!("Failed to create image view: {e}")))?
		};

		Ok(Box::new(VkView2::with_range(
			&self.device,
			view,
			range.base_mip_level,
			range.base_array_layer,
		)))
	}

	fn get_statistics(&self) -> Option<AllocatorStatisticsHelper> {
		let report = self.allocator.lock().ok()?.generate_report();
		let sum_named = |name: &str| report.allocations.iter().filter(|a| a.name == name).map(|a| a.size).sum();
		Some(AllocatorStatisticsHelper {
			total_vram: report.total_capacity_bytes,
			used_vram: report.total_allocated_bytes,
			live_buffer_size: sum_named("VkBuffer"),
			live_image2_size: sum_named("VkImage2"),
		})
	}
}
