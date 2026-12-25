// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::sync::Arc;
use ash::vk;
use raw_window_handle::{DisplayHandle, WindowHandle};

use mochi_rhi::{
	Allocator, Buffer, CommandManager, Device, DeviceBuilder, DeviceOptions, ExportableTarget, ExternalMemoryHandle, Format, ImportedTexture,
	PipelineManager, QueryPool, Queue, QueueGroup, RenderTarget, RenderTargetBuilder, RhiError, RhiResult, Sampler2, Surface, Swapchain,
	View2,
};

#[cfg(any(unix, windows))]
use crate::external::{ExportableImage, ImportedExternalTexture};

use crate::{VkQueryPool, VkRenderTarget, VkSampler2, VkSurface, VkView2};
use super::VkDevice;


impl Device for VkDevice {
	fn wait_idle(&self) {
		unsafe {
			let _ = self.inner.device().device_wait_idle();
		}
	}

	fn shader_format(&self) -> mochi_rhi::ShaderFormat {
		mochi_rhi::ShaderFormat::Spirv
	}

	fn pipeline_cache_key(&self) -> Option<String> {
		Some(self.inner.compat.pipeline_cache_header.key())
	}

	fn pipeline_cache_data(&self) -> Option<Vec<u8>> {
		unsafe { self.inner.device().get_pipeline_cache_data(self.inner.compat.pipeline_cache) }.ok()
	}

	fn load_pipeline_cache(&self, data: &[u8]) -> bool {
		let compat = &self.inner.compat;
		if !compat.pipeline_cache_header.accepts(data) {
			return false;
		}
		let device = self.inner.device();
		unsafe {
			let Ok(saved) = device.create_pipeline_cache(&vk::PipelineCacheCreateInfo::default().initial_data(data), None) else {
				return false;
			};
			let merged = device.merge_pipeline_caches(compat.pipeline_cache, &[saved]).is_ok();
			device.destroy_pipeline_cache(saved, None);
			merged
		}
	}

	fn main_q(&self) -> &Queue {
		&self.inner.main_q
	}

	fn graphic_q(&self) -> &QueueGroup {
		&self.inner.graphic_q
	}

	fn compute_q(&self) -> &QueueGroup {
		&self.inner.compute_q
	}

	fn transfer_q(&self) -> &QueueGroup {
		&self.inner.transfer_q
	}

	fn descriptor_heap(&self) -> Option<&dyn Buffer> {
		None
	}

	fn init_descriptor_heap(&self, alloc: &dyn Allocator) {
		let Some(heap) = &self.inner.bindless_heap else {
			return;
		};
		let specs = [
			(
				[mochi_rhi::SamplerAddressMode::ClampToEdge; 3],
				mochi_rhi::SamplerFilter::Linear,
				mochi_rhi::SamplerMipmapMode::Linear,
			),
			(
				[mochi_rhi::SamplerAddressMode::ClampToEdge; 3],
				mochi_rhi::SamplerFilter::Nearest,
				mochi_rhi::SamplerMipmapMode::Nearest,
			),
			(
				[mochi_rhi::SamplerAddressMode::Repeat; 3],
				mochi_rhi::SamplerFilter::Linear,
				mochi_rhi::SamplerMipmapMode::Linear,
			),
			(
				[mochi_rhi::SamplerAddressMode::ClampToBorder; 3],
				mochi_rhi::SamplerFilter::Linear,
				mochi_rhi::SamplerMipmapMode::Nearest,
			),
		];
		for (addr, filter, mip) in specs {
			let sampler = mochi_rhi::Sampler2Builder::new(addr, filter, filter)
				.mipmap_mode(mip)
				.lod_range(0.0, f32::MAX)
				.build(alloc);
			let vk_sampler = sampler
				.as_any()
				.downcast_ref::<VkSampler2>()
				.expect("Invalid Sampler2 backend type");
			heap.write_sampler_raw(self.inner.device(), vk_sampler.handle());
			heap.keep_sampler(sampler);
		}
	}

	fn fini_descriptor_heap(&self) {
		if let Some(heap) = &self.inner.bindless_heap {
			heap.clear_samplers();
		}
	}

	fn create_allocator(&self) -> RhiResult<Box<dyn Allocator>> {
		Ok(Box::new(self.create_allocator()))
	}

	fn create_pipeline_manager(&self) -> RhiResult<Box<dyn PipelineManager>> {
		Ok(Box::new(self.create_pipeline_manager()))
	}

	fn create_command_manager(&self) -> RhiResult<Box<dyn CommandManager>> {
		self.create_command_manager().map(|it| -> Box<dyn CommandManager> { Box::new(it) })
	}

	fn create_uploader(&self, alloca: Arc<dyn Allocator>, cmd_mng: Arc<dyn CommandManager>) -> RhiResult<Box<dyn mochi_rhi::Uploader>> {
		Ok(Box::new(self.create_uploader(alloca, cmd_mng)))
	}

	fn create_render_target(&self, desc: RenderTargetBuilder) -> Box<dyn RenderTarget> {
		Box::new(VkRenderTarget::new_from_builder(desc))
	}

	fn create_timestamp_query_pool(&self, count: u32) -> RhiResult<Box<dyn QueryPool>> {
		let pool = VkQueryPool::new(self.device(), count, self.inner.compat.caps.timestamp_period_ns)?;
		Ok(Box::new(pool))
	}

	fn create_surface(&self, window: WindowHandle<'_>, display: DisplayHandle<'_>) -> RhiResult<Box<dyn Surface>> {
		let surface = unsafe {
			ash_window::create_surface(&self.inner.entry, self.inner.instance(), display.as_raw(), window.as_raw(), None)
				.map_err(|e| RhiError::SurfaceCreation(format!("Failed to create window surface: {e}")))?
		};

		Ok(Box::new(VkSurface::new(self.inner.clone(), surface)))
	}

	fn create_swapchain(&self, surface: &dyn Surface, width: u32, height: u32, vsync: bool) -> RhiResult<Box<dyn Swapchain>> {
		let sc = VkDevice::create_swapchain(self, surface, width, height, vsync)?;
		Ok(Box::new(sc))
	}

	fn write_texture_descriptor(&self, view: &dyn View2) -> u32 {
		let vk_view = view.as_any().downcast_ref::<VkView2>().expect("Invalid View2 backend type");
		VkDevice::write_texture_descriptor(self, vk_view)
	}

	fn update_texture_descriptor(&self, id: u32, view: &dyn View2) {
		let vk_view = view.as_any().downcast_ref::<VkView2>().expect("Invalid View2 backend type");
		VkDevice::update_texture_descriptor(self, id, vk_view);
	}

	fn write_cubemap_descriptor(&self, view: &dyn View2) -> u32 {
		let vk_view = view.as_any().downcast_ref::<VkView2>().expect("Invalid View2 backend type");
		VkDevice::write_cubemap_descriptor(self, vk_view)
	}

	fn update_cubemap_descriptor(&self, id: u32, view: &dyn View2) {
		let vk_view = view.as_any().downcast_ref::<VkView2>().expect("Invalid View2 backend type");
		VkDevice::update_cubemap_descriptor(self, id, vk_view);
	}

	fn write_volume_descriptor(&self, view: &dyn View2) -> u32 {
		self.write_volume(view.as_any().downcast_ref::<VkView2>().expect("Invalid View2 backend type"), false)
	}

	fn update_volume_descriptor(&self, id: u32, view: &dyn View2) {
		self.update_volume(id, view.as_any().downcast_ref::<VkView2>().expect("Invalid View2 backend type"), false);
	}

	fn write_storage_volume_descriptor(&self, view: &dyn View2) -> u32 {
		self.write_volume(view.as_any().downcast_ref::<VkView2>().expect("Invalid View2 backend type"), true)
	}

	fn update_storage_volume_descriptor(&self, id: u32, view: &dyn View2) {
		self.update_volume(id, view.as_any().downcast_ref::<VkView2>().expect("Invalid View2 backend type"), true);
	}

	fn write_sampler_descriptor(&self, sampler: &dyn Sampler2) -> u32 {
		let vk_sampler = sampler
			.as_any()
			.downcast_ref::<VkSampler2>()
			.expect("Invalid Sampler2 backend type");
		VkDevice::write_sampler_descriptor(self, vk_sampler)
	}

	fn update_sampler_descriptor(&self, id: u32, sampler: &dyn Sampler2) {
		let vk_sampler = sampler
			.as_any()
			.downcast_ref::<VkSampler2>()
			.expect("Invalid Sampler2 backend type");
		VkDevice::update_sampler_descriptor(self, id, vk_sampler);
	}

	fn create_exportable_target(&self, width: u32, height: u32, format: Format) -> RhiResult<Box<dyn ExportableTarget>> {
		#[cfg(any(unix, windows))]
		{
			let target = ExportableImage::new(self, width, height, format)?;
			Ok(Box::new(target))
		}
		#[cfg(not(any(unix, windows)))]
		{
			let _ = (width, height, format);
			Err(RhiError::BackendError(
				"External memory export is not supported on this platform".into(),
			))
		}
	}

	fn import_external_texture(
		&self,
		handle: ExternalMemoryHandle,
		allocation_size: u64,
		width: u32,
		height: u32,
		format: Format,
		existing_texture_id: Option<u32>,
	) -> RhiResult<Box<dyn ImportedTexture>> {
		#[cfg(any(unix, windows))]
		{
			let imported = ImportedExternalTexture::import(self, handle, allocation_size, width, height, format, existing_texture_id)?;
			Ok(Box::new(imported))
		}
		#[cfg(not(any(unix, windows)))]
		{
			let _ = (handle, allocation_size, width, height, format, existing_texture_id);
			Err(RhiError::BackendError(
				"External memory import is not supported on this platform".into(),
			))
		}
	}
}


pub struct VkDeviceBuilder {}

impl DeviceBuilder for VkDeviceBuilder {
	fn name(&self) -> &'static str {
		"vulkan"
	}

	fn build(&self, app_name: &str, major: u16, minor: u16, patch: u16, options: DeviceOptions) -> RhiResult<Box<dyn Device>> {
		VkDevice::new(app_name, major, minor, patch, options).map(|it| -> Box<dyn Device> { Box::new(it) })
	}
}
