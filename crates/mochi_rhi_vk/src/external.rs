/*
	This file is part of QAOS

	This file is licensed under the GNU General Public License version 3 (GPL3).

	You should have received a copy of the GNU General Public License
	along with QAOS. If not, see <https://www.gnu.org/licenses/>.

	Copyright (c) 2025-2026 by Kadir Aydın.
*/


#[cfg(unix)]
use std::os::unix::io::RawFd;

use ash::vk;
pub use mochi_rhi::ExternalMemoryHandle;
use mochi_rhi::{
	CommandManager, ExportableTarget, Format, Image2, ImportedTexture, LoadOp, MsaaSamples, RenderTarget, RhiError, RhiResult, StoreOp, View2,
};

use crate::VkCommand;
#[cfg(any(unix, windows))]
use crate::to_vk_format;
#[cfg(any(unix, windows))]
use crate::VkDevice;
use crate::{VkImage2, VkView2};
use crate::{VkColorAttachment, VkDepthAttachment, VkRenderTarget};


pub const EXTERNAL_SHARED_IMAGE_USAGE: vk::ImageUsageFlags = vk::ImageUsageFlags::from_raw(
	vk::ImageUsageFlags::COLOR_ATTACHMENT.as_raw() | vk::ImageUsageFlags::SAMPLED.as_raw() | vk::ImageUsageFlags::TRANSFER_DST.as_raw(),
);

#[cfg(any(unix, windows))]
const fn platform_handle_type() -> vk::ExternalMemoryHandleTypeFlags {
	#[cfg(unix)]
	{
		vk::ExternalMemoryHandleTypeFlags::OPAQUE_FD
	}
	#[cfg(windows)]
	{
		vk::ExternalMemoryHandleTypeFlags::OPAQUE_WIN32
	}
}


pub struct ImportedExternalTexture {
	device: ash::Device,
	image: vk::Image,
	memory: vk::DeviceMemory,
	view: vk::ImageView,
	sampler: vk::Sampler,
	texture_id: u32,
	width: u32,
	height: u32,
	format: Format,
}

unsafe impl Send for ImportedExternalTexture {}
unsafe impl Sync for ImportedExternalTexture {}

impl ImportedExternalTexture {
	#[cfg(any(unix, windows))]
	pub fn import(
		vk_device: &VkDevice,
		handle: ExternalMemoryHandle,
		allocation_size: u64,
		width: u32,
		height: u32,
		format: Format,
		existing_texture_id: Option<u32>,
	) -> RhiResult<Self> {
		let vk_dev = vk_device.device();
		let vk_format = to_vk_format(format);
		let handle_type = platform_handle_type();

		let mut ext_image_info = vk::ExternalMemoryImageCreateInfo::default().handle_types(handle_type);

		let image_info = vk::ImageCreateInfo::default()
			.image_type(vk::ImageType::TYPE_2D)
			.format(vk_format)
			.extent(vk::Extent3D {
				width: width.max(1),
				height: height.max(1),
				depth: 1,
			})
			.mip_levels(1)
			.array_layers(1)
			.samples(vk::SampleCountFlags::TYPE_1)
			.tiling(vk::ImageTiling::OPTIMAL)
			.usage(EXTERNAL_SHARED_IMAGE_USAGE)
			.sharing_mode(vk::SharingMode::EXCLUSIVE)
			.initial_layout(vk::ImageLayout::UNDEFINED)
			.push_next(&mut ext_image_info);

		let image = unsafe {
			vk_dev
				.create_image(&image_info, None)
				.map_err(|e| RhiError::ResourceCreation(format!("Failed to create imported image: {e}")))?
		};

		let mem_reqs = unsafe { vk_dev.get_image_memory_requirements(image) };
		let mem_props = unsafe {
			vk_device
				.instance()
				.get_physical_device_memory_properties(vk_device.physical_device())
		};

		let mem_type_index =
			find_memory_type(&mem_props, mem_reqs.memory_type_bits, vk::MemoryPropertyFlags::DEVICE_LOCAL).ok_or_else(|| {
				unsafe { vk_dev.destroy_image(image, None) };
				RhiError::ResourceCreation("No compatible DEVICE_LOCAL memory type for imported image".into())
			})?;

		let mut dedicated_info = vk::MemoryDedicatedAllocateInfo::default().image(image);

		#[cfg(unix)]
		let mut import_fd_info = match handle {
			ExternalMemoryHandle::OpaqueFd(fd) => vk::ImportMemoryFdInfoKHR::default()
				.handle_type(vk::ExternalMemoryHandleTypeFlags::OPAQUE_FD)
				.fd(fd),
		};

		#[cfg(windows)]
		let mut import_win32_info = match handle {
			ExternalMemoryHandle::OpaqueWin32(h) => vk::ImportMemoryWin32HandleInfoKHR::default()
				.handle_type(vk::ExternalMemoryHandleTypeFlags::OPAQUE_WIN32)
				.handle(h as vk::HANDLE),
		};

		let alloc_info = vk::MemoryAllocateInfo::default()
			.allocation_size(allocation_size.max(mem_reqs.size))
			.memory_type_index(mem_type_index)
			.push_next(&mut dedicated_info);

		#[cfg(unix)]
		let alloc_info = alloc_info.push_next(&mut import_fd_info);
		#[cfg(windows)]
		let alloc_info = alloc_info.push_next(&mut import_win32_info);

		let memory = unsafe {
			vk_dev.allocate_memory(&alloc_info, None).map_err(|e| {
				vk_dev.destroy_image(image, None);
				RhiError::ResourceCreation(format!("Failed to import external memory handle: {e}"))
			})?
		};

		if let Err(e) = unsafe { vk_dev.bind_image_memory(image, memory, 0) } {
			unsafe {
				vk_dev.destroy_image(image, None);
				vk_dev.free_memory(memory, None);
			}
			return Err(RhiError::ResourceCreation(format!("Failed to bind imported image memory: {e}")));
		}

		let view_info = vk::ImageViewCreateInfo::default()
			.image(image)
			.view_type(vk::ImageViewType::TYPE_2D)
			.format(vk_format)
			.subresource_range(vk::ImageSubresourceRange {
				aspect_mask: vk::ImageAspectFlags::COLOR,
				base_mip_level: 0,
				level_count: 1,
				base_array_layer: 0,
				layer_count: 1,
			});

		let view = unsafe {
			vk_dev.create_image_view(&view_info, None).map_err(|e| {
				vk_dev.destroy_image(image, None);
				vk_dev.free_memory(memory, None);
				RhiError::ResourceCreation(format!("Failed to create imported image view: {e}"))
			})?
		};

		let sampler_info = vk::SamplerCreateInfo::default()
			.mag_filter(vk::Filter::LINEAR)
			.min_filter(vk::Filter::LINEAR)
			.mipmap_mode(vk::SamplerMipmapMode::LINEAR)
			.address_mode_u(vk::SamplerAddressMode::CLAMP_TO_EDGE)
			.address_mode_v(vk::SamplerAddressMode::CLAMP_TO_EDGE)
			.address_mode_w(vk::SamplerAddressMode::CLAMP_TO_EDGE)
			.max_lod(1.0);

		let sampler = unsafe {
			vk_dev.create_sampler(&sampler_info, None).map_err(|e| {
				vk_dev.destroy_image_view(view, None);
				vk_dev.destroy_image(image, None);
				vk_dev.free_memory(memory, None);
				RhiError::ResourceCreation(format!("Failed to create imported sampler: {e}"))
			})?
		};

		let texture_id = match existing_texture_id {
			Some(id) => {
				vk_device.update_raw_texture_descriptor(id, view, sampler);
				id
			}
			None => vk_device.write_raw_texture_descriptor(view, sampler),
		};

		Ok(Self {
			device: vk_dev.clone(),
			image,
			memory,
			view,
			sampler,
			texture_id,
			width,
			height,
			format,
		})
	}

	#[cfg(unix)]
	pub fn import_opaque_fd(
		vk_device: &VkDevice,
		fd: RawFd,
		allocation_size: u64,
		width: u32,
		height: u32,
		format: Format,
		existing_texture_id: Option<u32>,
	) -> RhiResult<Self> {
		Self::import(
			vk_device,
			ExternalMemoryHandle::OpaqueFd(fd),
			allocation_size,
			width,
			height,
			format,
			existing_texture_id,
		)
	}

	#[cfg(windows)]
	pub fn import_opaque_win32(
		vk_device: &VkDevice,
		handle: isize,
		allocation_size: u64,
		width: u32,
		height: u32,
		format: Format,
		existing_texture_id: Option<u32>,
	) -> RhiResult<Self> {
		Self::import(
			vk_device,
			ExternalMemoryHandle::OpaqueWin32(handle),
			allocation_size,
			width,
			height,
			format,
			existing_texture_id,
		)
	}

	pub fn texture_id(&self) -> u32 {
		self.texture_id
	}

	pub fn image(&self) -> vk::Image {
		self.image
	}

	pub fn width(&self) -> u32 {
		self.width
	}

	pub fn height(&self) -> u32 {
		self.height
	}

	pub fn format(&self) -> Format {
		self.format
	}

	pub fn transition_to_shader_read(&self, cmd_manager: &dyn CommandManager) -> RhiResult<()> {
		let cmd = cmd_manager.allocate_graphics_command()?;
		let cmd_handle = (*cmd)
			.as_any()
			.downcast_ref::<VkCommand>()
			.ok_or_else(|| RhiError::BackendError("Invalid Command backend type".into()))?
			.handle();
		let begin_info = vk::CommandBufferBeginInfo::default().flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT);

		unsafe {
			self
				.device
				.begin_command_buffer(cmd_handle, &begin_info)
				.map_err(|e| RhiError::BackendError(format!("begin_command_buffer failed: {e}")))?;

			let barrier = vk::ImageMemoryBarrier::default()
				.src_access_mask(vk::AccessFlags::empty())
				.dst_access_mask(vk::AccessFlags::SHADER_READ)
				.old_layout(vk::ImageLayout::UNDEFINED)
				.new_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
				.src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
				.dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
				.image(self.image)
				.subresource_range(vk::ImageSubresourceRange {
					aspect_mask: vk::ImageAspectFlags::COLOR,
					base_mip_level: 0,
					level_count: 1,
					base_array_layer: 0,
					layer_count: 1,
				});

			self.device.cmd_pipeline_barrier(
				cmd_handle,
				vk::PipelineStageFlags::TOP_OF_PIPE,
				vk::PipelineStageFlags::FRAGMENT_SHADER,
				vk::DependencyFlags::empty(),
				&[],
				&[],
				&[barrier],
			);

			self
				.device
				.end_command_buffer(cmd_handle)
				.map_err(|e| RhiError::BackendError(format!("end_command_buffer failed: {e}")))?;
		}

		cmd_manager.submit_sync(cmd.as_ref());
		Ok(())
	}
}

impl ImportedTexture for ImportedExternalTexture {
	fn texture_id(&self) -> u32 {
		self.texture_id
	}

	fn width(&self) -> u32 {
		self.width
	}

	fn height(&self) -> u32 {
		self.height
	}

	fn format(&self) -> Format {
		self.format
	}

	fn transition_to_shader_read(&self, cmd_manager: &dyn CommandManager) -> RhiResult<()> {
		ImportedExternalTexture::transition_to_shader_read(self, cmd_manager)
	}
}

impl Drop for ImportedExternalTexture {
	fn drop(&mut self) {
		unsafe {
			let _ = self.device.device_wait_idle();
			self.device.destroy_sampler(self.sampler, None);
			self.device.destroy_image_view(self.view, None);
			self.device.destroy_image(self.image, None);
			self.device.free_memory(self.memory, None);
		}
	}
}


pub struct ExportableImage {
	instance: ash::Instance,
	device: ash::Device,
	image: vk::Image,
	memory: vk::DeviceMemory,
	view: vk::ImageView,
	allocation_size: u64,
	width: u32,
	height: u32,
	format: Format,
}

unsafe impl Send for ExportableImage {}
unsafe impl Sync for ExportableImage {}

impl ExportableImage {
	#[cfg(any(unix, windows))]
	pub fn new(vk_device: &VkDevice, width: u32, height: u32, format: Format) -> RhiResult<Self> {
		let vk_dev = vk_device.device();
		let vk_format = to_vk_format(format);
		let width = width.max(1);
		let height = height.max(1);
		let handle_type = platform_handle_type();

		let mut ext_image_info = vk::ExternalMemoryImageCreateInfo::default().handle_types(handle_type);

		let image_info = vk::ImageCreateInfo::default()
			.image_type(vk::ImageType::TYPE_2D)
			.format(vk_format)
			.extent(vk::Extent3D { width, height, depth: 1 })
			.mip_levels(1)
			.array_layers(1)
			.samples(vk::SampleCountFlags::TYPE_1)
			.tiling(vk::ImageTiling::OPTIMAL)
			.usage(EXTERNAL_SHARED_IMAGE_USAGE)
			.sharing_mode(vk::SharingMode::EXCLUSIVE)
			.initial_layout(vk::ImageLayout::UNDEFINED)
			.push_next(&mut ext_image_info);

		let image = unsafe {
			vk_dev
				.create_image(&image_info, None)
				.map_err(|e| RhiError::ResourceCreation(format!("Failed to create exportable image: {e}")))?
		};

		let mem_reqs = unsafe { vk_dev.get_image_memory_requirements(image) };
		let mem_props = unsafe {
			vk_device
				.instance()
				.get_physical_device_memory_properties(vk_device.physical_device())
		};

		let mem_type_index =
			find_memory_type(&mem_props, mem_reqs.memory_type_bits, vk::MemoryPropertyFlags::DEVICE_LOCAL).ok_or_else(|| {
				unsafe { vk_dev.destroy_image(image, None) };
				RhiError::ResourceCreation("No compatible DEVICE_LOCAL memory type for exportable image".into())
			})?;

		let mut export_info = vk::ExportMemoryAllocateInfo::default().handle_types(handle_type);
		let mut dedicated_info = vk::MemoryDedicatedAllocateInfo::default().image(image);

		let alloc_info = vk::MemoryAllocateInfo::default()
			.allocation_size(mem_reqs.size)
			.memory_type_index(mem_type_index)
			.push_next(&mut export_info)
			.push_next(&mut dedicated_info);

		let memory = unsafe {
			vk_dev.allocate_memory(&alloc_info, None).map_err(|e| {
				vk_dev.destroy_image(image, None);
				RhiError::ResourceCreation(format!("Failed to allocate exportable memory: {e}"))
			})?
		};

		if let Err(e) = unsafe { vk_dev.bind_image_memory(image, memory, 0) } {
			unsafe {
				vk_dev.destroy_image(image, None);
				vk_dev.free_memory(memory, None);
			}
			return Err(RhiError::ResourceCreation(format!("Failed to bind exportable image memory: {e}")));
		}

		let view_info = vk::ImageViewCreateInfo::default()
			.image(image)
			.view_type(vk::ImageViewType::TYPE_2D)
			.format(vk_format)
			.subresource_range(vk::ImageSubresourceRange {
				aspect_mask: vk::ImageAspectFlags::COLOR,
				base_mip_level: 0,
				level_count: 1,
				base_array_layer: 0,
				layer_count: 1,
			});

		let view = unsafe {
			vk_dev.create_image_view(&view_info, None).map_err(|e| {
				vk_dev.destroy_image(image, None);
				vk_dev.free_memory(memory, None);
				RhiError::ResourceCreation(format!("Failed to create exportable image view: {e}"))
			})?
		};

		Ok(Self {
			instance: vk_device.instance().clone(),
			device: vk_dev.clone(),
			image,
			memory,
			view,
			allocation_size: mem_reqs.size,
			width,
			height,
			format,
		})
	}

	#[cfg(any(unix, windows))]
	pub fn export_handle(&self, vk_device: &VkDevice) -> RhiResult<ExternalMemoryHandle> {
		#[cfg(unix)]
		{
			let ext_fd = ash::khr::external_memory_fd::Device::new(vk_device.instance(), vk_device.device());
			let get_fd_info = vk::MemoryGetFdInfoKHR::default()
				.memory(self.memory)
				.handle_type(vk::ExternalMemoryHandleTypeFlags::OPAQUE_FD);

			let fd = unsafe {
				ext_fd
					.get_memory_fd(&get_fd_info)
					.map_err(|e| RhiError::BackendError(format!("Failed to export memory fd: {e}")))?
			};
			Ok(ExternalMemoryHandle::OpaqueFd(fd))
		}

		#[cfg(windows)]
		{
			let ext_win32 = ash::khr::external_memory_win32::Device::new(vk_device.instance(), vk_device.device());
			let get_info = vk::MemoryGetWin32HandleInfoKHR::default()
				.memory(self.memory)
				.handle_type(vk::ExternalMemoryHandleTypeFlags::OPAQUE_WIN32);

			let handle = unsafe {
				ext_win32
					.get_memory_win32_handle(&get_info)
					.map_err(|e| RhiError::BackendError(format!("Failed to export win32 handle: {e}")))?
			};
			Ok(ExternalMemoryHandle::OpaqueWin32(handle as isize))
		}
	}

	#[cfg(unix)]
	pub fn export_fd(&self, vk_device: &VkDevice) -> RhiResult<RawFd> {
		match self.export_handle(vk_device)? {
			ExternalMemoryHandle::OpaqueFd(fd) => Ok(fd),
		}
	}

	#[cfg(windows)]
	pub fn export_win32_handle(&self, vk_device: &VkDevice) -> RhiResult<isize> {
		match self.export_handle(vk_device)? {
			ExternalMemoryHandle::OpaqueWin32(handle) => Ok(handle),
		}
	}

	pub fn as_render_target(&self, depth_image: vk::Image, depth_view: vk::ImageView, depth_format: Format) -> VkRenderTarget {
		VkRenderTarget {
			color: vec![VkColorAttachment {
				image: self.image,
				view: self.view,
				format: self.format,
				resolve: (vk::Image::null(), vk::ImageView::null()),
				load_op: LoadOp::Clear,
				store_op: StoreOp::Store,
				clear_color: [0.0; 4],
			}],
			depth: if depth_image != vk::Image::null() {
				Some(VkDepthAttachment {
					image: depth_image,
					view: depth_view,
					format: depth_format,
					resolve: (vk::Image::null(), vk::ImageView::null()),
					load_op: LoadOp::Clear,
					store_op: StoreOp::Store,
					clear_depth: 1.0,
					clear_stencil: 0,
					read_only: false,
				})
			} else {
				None
			},
			extent: vk::Extent2D {
				width: self.width,
				height: self.height,
			},
			final_layout: vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
			samples: MsaaSamples::Off,
		}
	}

	pub fn allocation_size(&self) -> u64 {
		self.allocation_size
	}

	pub fn width(&self) -> u32 {
		self.width
	}

	pub fn height(&self) -> u32 {
		self.height
	}

	pub fn format(&self) -> Format {
		self.format
	}

	pub fn image(&self) -> vk::Image {
		self.image
	}

	pub fn view(&self) -> vk::ImageView {
		self.view
	}
}

impl ExportableTarget for ExportableImage {
	fn export_handle(&self) -> RhiResult<ExternalMemoryHandle> {
		#[cfg(unix)]
		{
			let ext_fd = ash::khr::external_memory_fd::Device::new(&self.instance, &self.device);
			let get_fd_info = vk::MemoryGetFdInfoKHR::default()
				.memory(self.memory)
				.handle_type(vk::ExternalMemoryHandleTypeFlags::OPAQUE_FD);

			let fd = unsafe {
				ext_fd
					.get_memory_fd(&get_fd_info)
					.map_err(|e| RhiError::BackendError(format!("Failed to export memory fd: {e}")))?
			};
			Ok(ExternalMemoryHandle::OpaqueFd(fd))
		}

		#[cfg(windows)]
		{
			let ext_win32 = ash::khr::external_memory_win32::Device::new(&self.instance, &self.device);
			let get_info = vk::MemoryGetWin32HandleInfoKHR::default()
				.memory(self.memory)
				.handle_type(vk::ExternalMemoryHandleTypeFlags::OPAQUE_WIN32);

			let handle = unsafe {
				ext_win32
					.get_memory_win32_handle(&get_info)
					.map_err(|e| RhiError::BackendError(format!("Failed to export win32 handle: {e}")))?
			};
			Ok(ExternalMemoryHandle::OpaqueWin32(handle as isize))
		}

		#[cfg(not(any(unix, windows)))]
		{
			Err(RhiError::BackendError(
				"External memory export is not supported on this platform".into(),
			))
		}
	}

	fn allocation_size(&self) -> u64 {
		self.allocation_size
	}

	fn width(&self) -> u32 {
		self.width
	}

	fn height(&self) -> u32 {
		self.height
	}

	fn format(&self) -> Format {
		self.format
	}

	fn as_render_target(&self, depth_image: &dyn Image2, depth_view: &dyn View2, depth_format: Format) -> RhiResult<Box<dyn RenderTarget>> {
		let vk_depth_img = depth_image
			.as_any()
			.downcast_ref::<VkImage2>()
			.ok_or_else(|| RhiError::BackendError("Invalid Image2 backend type".into()))?;
		let vk_depth_view = depth_view
			.as_any()
			.downcast_ref::<VkView2>()
			.ok_or_else(|| RhiError::BackendError("Invalid View2 backend type".into()))?;
		Ok(Box::new(ExportableImage::as_render_target(
			self,
			vk_depth_img.handle(),
			vk_depth_view.handle(),
			depth_format,
		)))
	}
}

impl Drop for ExportableImage {
	fn drop(&mut self) {
		unsafe {
			let _ = self.device.device_wait_idle();
			self.device.destroy_image_view(self.view, None);
			self.device.destroy_image(self.image, None);
			self.device.free_memory(self.memory, None);
		}
	}
}


#[cfg(any(unix, windows))]
fn find_memory_type(mem_props: &vk::PhysicalDeviceMemoryProperties, type_filter: u32, required: vk::MemoryPropertyFlags) -> Option<u32> {
	(0..mem_props.memory_type_count)
		.find(|&i| (type_filter & (1 << i)) != 0 && mem_props.memory_types[i as usize].property_flags.contains(required))
}
