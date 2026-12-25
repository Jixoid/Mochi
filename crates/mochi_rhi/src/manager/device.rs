// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::sync::Arc;

use raw_window_handle::{DisplayHandle, WindowHandle};

use crate::{
	Allocator, AsAny, Buffer, CommandManager, ExportableTarget, ExternalMemoryHandle, Format, ImportedTexture, PipelineManager, QueryPool,
	Queue, QueueGroup, RenderTarget, RenderTargetBuilder, RhiResult, Sampler2, ShaderFormat, Surface, Swapchain, Uploader, View2,
};


/// Standard sampler descriptor slots pre-populated by [`Device::init_descriptor_heap`].
pub const SAMPLER_LINEAR_CLAMP: u32 = 0;
pub const SAMPLER_NEAREST_CLAMP: u32 = 1;
pub const SAMPLER_LINEAR_REPEAT: u32 = 2;
pub const SAMPLER_SHADOW_BORDER: u32 = 3;


/// Device
pub trait Device: AsAny + Send + Sync {
	fn wait_idle(&self);
	fn shader_format(&self) -> ShaderFormat;

	fn main_q(&self) -> &Queue;
	fn graphic_q(&self) -> &QueueGroup;
	fn compute_q(&self) -> &QueueGroup;
	fn transfer_q(&self) -> &QueueGroup;

	fn descriptor_heap(&self) -> Option<&dyn Buffer>;
	fn init_descriptor_heap(&self, alloc: &dyn Allocator);
	fn fini_descriptor_heap(&self);

	fn create_allocator(&self) -> RhiResult<Box<dyn Allocator>>;
	fn create_pipeline_manager(&self) -> RhiResult<Box<dyn PipelineManager>>;
	fn create_command_manager(&self) -> RhiResult<Box<dyn CommandManager>>;
	fn create_uploader(&self, alloca: Arc<dyn Allocator>, cmd_mng: Arc<dyn CommandManager>) -> RhiResult<Box<dyn Uploader>>;

	fn create_render_target(&self, desc: RenderTargetBuilder) -> Box<dyn RenderTarget>;
	fn create_timestamp_query_pool(&self, count: u32) -> RhiResult<Box<dyn QueryPool>>;

	fn create_surface(&self, window: WindowHandle<'_>, display: DisplayHandle<'_>) -> RhiResult<Box<dyn Surface>>;
	fn create_swapchain(&self, surface: &dyn Surface, width: u32, height: u32, vsync: bool) -> RhiResult<Box<dyn Swapchain>>;

	fn write_texture_descriptor(&self, view: &dyn View2) -> u32;
	fn update_texture_descriptor(&self, id: u32, view: &dyn View2);

	fn write_cubemap_descriptor(&self, view: &dyn View2) -> u32;
	fn update_cubemap_descriptor(&self, id: u32, view: &dyn View2);

	/// A 3D image that shaders sample.
	fn write_volume_descriptor(&self, view: &dyn View2) -> u32;
	fn update_volume_descriptor(&self, id: u32, view: &dyn View2);

	/// A 3D image that compute shaders write, in the `General` layout.
	fn write_storage_volume_descriptor(&self, view: &dyn View2) -> u32;
	fn update_storage_volume_descriptor(&self, id: u32, view: &dyn View2);

	fn write_sampler_descriptor(&self, sampler: &dyn Sampler2) -> u32;
	fn update_sampler_descriptor(&self, id: u32, sampler: &dyn Sampler2);

	fn create_exportable_target(&self, width: u32, height: u32, format: Format) -> RhiResult<Box<dyn ExportableTarget>>;

	fn import_external_texture(
		&self,
		handle: ExternalMemoryHandle,
		allocation_size: u64,
		width: u32,
		height: u32,
		format: Format,
		existing_texture_id: Option<u32>,
	) -> RhiResult<Box<dyn ImportedTexture>>;

	fn adapter_luid(&self) -> Option<[u8; 8]> {
		None
	}

	/// Names the backend, GPU and driver a pipeline cache blob is valid for (a file name: no path separators), or
	/// `None` when the backend keeps no pipeline cache.
	fn pipeline_cache_key(&self) -> Option<String> {
		None
	}

	/// The current pipeline cache blob, to be saved and handed back to [`Device::load_pipeline_cache`] next run.
	fn pipeline_cache_data(&self) -> Option<Vec<u8>> {
		None
	}

	/// Merges a saved blob into the pipeline cache. Returns false when the blob does not fit this GPU and driver.
	fn load_pipeline_cache(&self, data: &[u8]) -> bool {
		let _ = data;
		false
	}
}


#[derive(Default)]
pub struct DeviceOptions {
	pub validation: bool,
}

pub trait DeviceBuilder {
	fn name(&self) -> &'static str;
	fn build(&self, app_name: &str, major: u16, minor: u16, patch: u16, options: DeviceOptions) -> RhiResult<Box<dyn Device>>;
}
