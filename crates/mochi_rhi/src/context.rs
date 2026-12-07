// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with QW. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use std::sync::Arc;

use crate::{
	Allocator, Command, CommandManager, Device, DeviceBuilder, DeviceOptions, MsaaSamples, PipelineManager, RenderTarget, RhiResult,
	Uploader,
};


/// Bundles the core RHI singletons in a single reference-counted context.
///
/// Field declaration order guarantees safe drop ordering:
/// `uploader` -> `command_manager` -> `pipeline_manager` -> `allocator` -> `device`.
pub struct GpuContext {
	pub uploader: Arc<dyn Uploader>,
	pub command_manager: Arc<dyn CommandManager>,
	pub pipeline_manager: Arc<dyn PipelineManager>,
	pub allocator: Arc<dyn Allocator>,
	pub device: Arc<dyn Device>,
}

impl GpuContext {
	/// Builds a [`GpuContext`] from a [`DeviceBuilder`] and initializes the bindless descriptor heap.
	pub fn new(
		builder: &dyn DeviceBuilder,
		app_name: &str,
		version_major: u16,
		version_minor: u16,
		version_patch: u16,
		options: DeviceOptions,
	) -> RhiResult<Arc<Self>> {
		let device: Arc<dyn Device> = builder
			.build(app_name, version_major, version_minor, version_patch, options)?
			.into();
		let allocator: Arc<dyn Allocator> = device.create_allocator()?.into();
		let pipeline_manager: Arc<dyn PipelineManager> = device.create_pipeline_manager()?.into();
		let command_manager: Arc<dyn CommandManager> = device.create_command_manager()?.into();
		let uploader: Arc<dyn Uploader> = device
			.create_uploader(allocator.clone(), command_manager.clone())?
			.into();

		device.init_descriptor_heap(allocator.as_ref());

		Ok(Arc::new(Self {
			uploader,
			command_manager,
			pipeline_manager,
			allocator,
			device,
		}))
	}

	/// Wraps already-constructed RHI managers into a [`GpuContext`].
	pub fn from_parts(
		device: Arc<dyn Device>,
		allocator: Arc<dyn Allocator>,
		pipeline_manager: Arc<dyn PipelineManager>,
		command_manager: Arc<dyn CommandManager>,
		uploader: Arc<dyn Uploader>,
	) -> Arc<Self> {
		Arc::new(Self {
			uploader,
			command_manager,
			pipeline_manager,
			allocator,
			device,
		})
	}
}


/// Window/swapchain abstraction consumed by `mochi_rendering` so the renderer
/// does not depend on `mochi_display` or `winit`.
pub trait RenderSurface {
	fn width(&self) -> u32;
	fn height(&self) -> u32;
	fn vsync(&self) -> bool;
	fn msaa_samples(&self) -> MsaaSamples;
	fn set_msaa(&mut self, samples: MsaaSamples);
	fn render_target(&self, index: u32) -> Option<&dyn RenderTarget>;
	fn acquire_next_image(&mut self) -> u32;
	fn present(&mut self, cmd: &dyn Command, image_index: u32);
}
