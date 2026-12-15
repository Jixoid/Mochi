// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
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
}


#[derive(Default)]
pub struct DeviceOptions {
	pub validation: bool,
}

pub trait DeviceBuilder {
	fn name(&self) -> &'static str;
	fn build(&self, app_name: &str, major: u16, minor: u16, patch: u16, options: DeviceOptions) -> RhiResult<Box<dyn Device>>;
}
