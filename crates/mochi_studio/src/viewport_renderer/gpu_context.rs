// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with QW. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use super::*;


// Fields are ordered so child GPU resources drop BEFORE `cmdmng`, `alloc`, and `device`.
pub(super) struct MochiGpuContext {
	pub(super) depth_view: Option<Box<dyn mochi::rhi::View2>>,
	pub(super) depth_image: Option<Box<dyn mochi::rhi::Image2>>,
	pub(super) export_image: Option<Box<dyn ExportableTarget>>,
	pub(super) entity_map: Vec<Vec<Entity>>,
	pub(super) scene: Scene,
	pub(super) rendering: RenderingSystem,
	pub(super) uploader: Arc<dyn MochiUploader>,
	pub(super) alloc: Arc<dyn MochiAllocator>,
	pub(super) device: Arc<dyn MochiDevice>,
}

impl Drop for MochiGpuContext {
	fn drop(&mut self) {
		self.device.wait_idle();
	}
}

impl MochiGpuContext {
	pub(super) fn new() -> Result<Self, String> {
		let device: Arc<dyn MochiDevice> = VkDeviceBuilder {}
			.build("Mochi Studio Viewport", 0, 1, 0, MochiDeviceOptions { validation: false })
			.map_err(|e| format!("{e}"))?
			.into();
		let alloc: Arc<dyn MochiAllocator> = device.create_allocator().map_err(|e| format!("{e}"))?.into();
		let pipemng: Arc<dyn MochiPipelineManager> = device.create_pipeline_manager().map_err(|e| format!("{e}"))?.into();
		let cmdmng: Arc<dyn MochiCommandManager> = device.create_command_manager().map_err(|e| format!("{e}"))?.into();
		let uploader: Arc<dyn MochiUploader> = device
			.create_uploader(alloc.clone(), cmdmng.clone())
			.map_err(|e| format!("{e}"))?
			.into();
		device.init_descriptor_heap(alloc.as_ref());

		let gpu = mochi::rhi::GpuContext::from_parts(
			device.clone(),
			alloc.clone(),
			pipemng.clone(),
			cmdmng.clone(),
			uploader.clone(),
		);
		let mut rendering = RenderingSystem::new(gpu)?;
		rendering.init_pipeline(MochiFormat::V4Norm8U, MochiFormat::Depth32f, MsaaSamples::Off);

		Ok(Self {
			depth_view: None,
			depth_image: None,
			export_image: None,
			entity_map: Vec::new(),
			scene: Scene::new(),
			rendering,
			uploader,
			alloc,
			device,
		})
	}

	#[cfg(any(unix, windows))]
	pub(super) fn recreate_export_target(&mut self, width: u32, height: u32) -> Result<(MochiExternalMemoryHandle, u64), String> {
		self.device.wait_idle();
		self.export_image = None;
		self.depth_view = None;
		self.depth_image = None;

		let export_img = self
			.device
			.create_exportable_target(width, height, MochiFormat::V4Norm8U)
			.map_err(|e| format!("{e}"))?;

		let depth_img = Image2Builder::new(width, height, MochiFormat::Depth32f)
			.usage(ImageUsage::DepthStencilAttachment | ImageUsage::Sampled)
			.build(self.alloc.as_ref());
		let depth_view = View2Builder::new(depth_img.as_ref(), MochiFormat::Depth32f).build(self.alloc.as_ref());

		let handle = export_img.export_handle().map_err(|e| format!("{e}"))?;
		let alloc_size = export_img.allocation_size();

		self.export_image = Some(export_img);
		self.depth_image = Some(depth_img);
		self.depth_view = Some(depth_view);

		Ok((handle, alloc_size))
	}
}
