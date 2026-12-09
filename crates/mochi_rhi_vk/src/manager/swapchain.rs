// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use std::sync::{Arc, Mutex};
use ash::vk::{self, Handle};
use gpu_allocator::vulkan::{Allocation, AllocationCreateDesc, AllocationScheme, Allocator};

use mochi_except::*;
use mochi_rhi::{Command, Format, LoadOp, MsaaSamples, RenderTarget, RhiError, RhiResult, StoreOp, Surface, Swapchain};

use crate::VkCommand;
use crate::{from_vk_format, to_vk_sample_count};
use crate::{DeviceCompat, DeviceInner};
use crate::{VkColorAttachment, VkDepthAttachment, VkRenderTarget};
use crate::{VkFence, VkSemaphore};


const MAX_FRAMES_IN_FLIGHT: usize = 2;


pub struct VkSurface {
	device: Arc<DeviceInner>,
	handle: vk::SurfaceKHR,
}

unsafe impl Send for VkSurface {}
unsafe impl Sync for VkSurface {}

impl VkSurface {
	pub fn new(device: Arc<DeviceInner>, handle: vk::SurfaceKHR) -> Self {
		Self { device, handle }
	}

	pub fn vk_handle(&self) -> vk::SurfaceKHR {
		self.handle
	}
}

impl Drop for VkSurface {
	fn drop(&mut self) {
		if self.handle != vk::SurfaceKHR::null() {
			unsafe {
				self.device.surface_loader().destroy_surface(self.handle, None);
			}
			self.handle = vk::SurfaceKHR::null();
		}
	}
}

impl Surface for VkSurface {
	fn handle(&self) -> u64 {
		self.handle.as_raw()
	}
}


pub struct SwapchainInner {
	device: ash::Device,
	swapchain_loader: ash::khr::swapchain::Device,
	surface_loader: ash::khr::surface::Instance,
	physical_device: vk::PhysicalDevice,
	allocator: Arc<Mutex<Allocator>>,
	queue: vk::Queue,
	surface: vk::SurfaceKHR,
	swapchain: vk::SwapchainKHR,
	present_mode: vk::PresentModeKHR,
	vsync: bool,
	color_format: vk::Format,
	depth_format: vk::Format,
	extent: vk::Extent2D,
	images: Vec<vk::Image>,
	image_views: Vec<vk::ImageView>,
	depth_image: vk::Image,
	depth_view: vk::ImageView,
	depth_allocation: Option<Allocation>,
	msaa_samples: MsaaSamples,
	msaa_color_image: vk::Image,
	msaa_color_view: vk::ImageView,
	msaa_color_allocation: Option<Allocation>,
	compat: Arc<DeviceCompat>,
}

unsafe impl Send for SwapchainInner {}
unsafe impl Sync for SwapchainInner {}

impl SwapchainInner {
	fn destroy_resources(&mut self) {
		for view in self.image_views.drain(..) {
			unsafe {
				self.device.destroy_image_view(view, None);
			}
		}
		if self.depth_view != vk::ImageView::null() {
			unsafe {
				self.device.destroy_image_view(self.depth_view, None);
			}
			self.depth_view = vk::ImageView::null();
		}
		if self.depth_image != vk::Image::null() {
			unsafe {
				self.device.destroy_image(self.depth_image, None);
			}
			self.depth_image = vk::Image::null();
		}
		if let Some(alloc) = self.depth_allocation.take() {
			let _ = self.allocator.lock().unwrap().free(alloc);
		}
		if self.msaa_color_view != vk::ImageView::null() {
			unsafe {
				self.device.destroy_image_view(self.msaa_color_view, None);
			}
			self.msaa_color_view = vk::ImageView::null();
		}
		if self.msaa_color_image != vk::Image::null() {
			unsafe {
				self.device.destroy_image(self.msaa_color_image, None);
			}
			self.msaa_color_image = vk::Image::null();
		}
		if let Some(alloc) = self.msaa_color_allocation.take() {
			let _ = self.allocator.lock().unwrap().free(alloc);
		}
	}
}

impl Drop for SwapchainInner {
	fn drop(&mut self) {
		self.destroy_resources();
		if self.swapchain != vk::SwapchainKHR::null() {
			unsafe {
				self.swapchain_loader.destroy_swapchain(self.swapchain, None);
			}
			self.swapchain = vk::SwapchainKHR::null();
		}
	}
}

pub struct VkSwapchain {
	inner: Arc<Mutex<SwapchainInner>>,
	targets: Vec<VkRenderTarget>,
	render_finished_semaphores: Vec<VkSemaphore>,
	image_available_semaphores: Vec<VkSemaphore>,
	in_flight_fences: Vec<VkFence>,
	current_frame: usize,
}

unsafe impl Send for VkSwapchain {}
unsafe impl Sync for VkSwapchain {}

impl VkSwapchain {
	#[allow(clippy::too_many_arguments)]
	pub fn new(
		instance: &ash::Instance,
		device: &ash::Device,
		surface_loader: ash::khr::surface::Instance,
		physical_device: vk::PhysicalDevice,
		allocator: Arc<Mutex<Allocator>>,
		queue: vk::Queue,
		surface: vk::SurfaceKHR,
		width: u32,
		height: u32,
		vsync: bool,
		compat: Arc<DeviceCompat>,
	) -> RhiResult<Self> {
		let swapchain_loader = ash::khr::swapchain::Device::new(instance, device);

		let caps = unsafe {
			surface_loader
				.get_physical_device_surface_capabilities(physical_device, surface)
				.map_err(|e| RhiError::BackendError(format!("Failed to get surface caps: {e}")))?
		};

		let formats = unsafe {
			surface_loader
				.get_physical_device_surface_formats(physical_device, surface)
				.map_err(|e| RhiError::BackendError(format!("Failed to get surface formats: {e}")))?
		};

		let selected_format = formats
			.iter()
			.find(|f| {
				(f.format == vk::Format::B8G8R8A8_UNORM || f.format == vk::Format::R8G8B8A8_UNORM)
					&& f.color_space == vk::ColorSpaceKHR::SRGB_NONLINEAR
			})
			.cloned()
			.unwrap_or(formats[0]);

		let pre_transform = select_pre_transform(&caps);
		let extent = select_swapchain_extent(&caps, pre_transform, width, height);

		let mut image_count = caps.min_image_count.max(4);
		if caps.max_image_count > 0 && image_count > caps.max_image_count {
			image_count = caps.max_image_count;
		}

		let present_modes = unsafe {
			surface_loader
				.get_physical_device_surface_present_modes(physical_device, surface)
				.unwrap_or_default()
		};

		let mut present_mode = vk::PresentModeKHR::FIFO;
		if !vsync {
			for mode in &present_modes {
				if *mode == vk::PresentModeKHR::IMMEDIATE {
					present_mode = *mode;
					break;
				}
			}
			if present_mode != vk::PresentModeKHR::IMMEDIATE {
				for mode in &present_modes {
					if *mode == vk::PresentModeKHR::MAILBOX {
						present_mode = *mode;
						break;
					}
				}
			}
		} else {
			for mode in &present_modes {
				if *mode == vk::PresentModeKHR::MAILBOX {
					present_mode = *mode;
					break;
				}
			}
		}

		let composite_alpha = select_composite_alpha(caps.supported_composite_alpha);
		let create_info = vk::SwapchainCreateInfoKHR::default()
			.surface(surface)
			.min_image_count(image_count)
			.image_format(selected_format.format)
			.image_color_space(selected_format.color_space)
			.image_extent(extent)
			.image_array_layers(1)
			.image_usage(vk::ImageUsageFlags::COLOR_ATTACHMENT)
			.image_sharing_mode(vk::SharingMode::EXCLUSIVE)
			.pre_transform(pre_transform)
			.composite_alpha(composite_alpha)
			.present_mode(present_mode)
			.clipped(true);

		let swapchain = unsafe {
			swapchain_loader
				.create_swapchain(&create_info, None)
				.map_err(|e| RhiError::BackendError(format!("Failed to create swapchain: {e}")))?
		};

		let images = unsafe {
			swapchain_loader
				.get_swapchain_images(swapchain)
				.map_err(|e| RhiError::BackendError(format!("Failed to get swapchain images: {e}")))?
		};

		let depth_format = vk::Format::D32_SFLOAT;

		let mut inner = SwapchainInner {
			device: device.clone(),
			swapchain_loader,
			surface_loader,
			physical_device,
			allocator,
			queue,
			surface,
			swapchain,
			present_mode,
			vsync,
			color_format: selected_format.format,
			depth_format,
			extent,
			images,
			image_views: Vec::new(),
			depth_image: vk::Image::null(),
			depth_view: vk::ImageView::null(),
			depth_allocation: None,
			msaa_samples: MsaaSamples::Off,
			msaa_color_image: vk::Image::null(),
			msaa_color_view: vk::ImageView::null(),
			msaa_color_allocation: None,
			compat,
		};

		let (targets, render_finished_semaphores) = Self::build_targets(&mut inner)?;

		let mut image_available_semaphores = Vec::with_capacity(MAX_FRAMES_IN_FLIGHT);
		let mut in_flight_fences = Vec::with_capacity(MAX_FRAMES_IN_FLIGHT);
		let fence_info = vk::FenceCreateInfo::default().flags(vk::FenceCreateFlags::SIGNALED);
		for _ in 0..MAX_FRAMES_IN_FLIGHT {
			let sem = unsafe {
				device
					.create_semaphore(&vk::SemaphoreCreateInfo::default(), None)
					.map_err(|e| RhiError::BackendError(format!("Failed to create semaphore: {e}")))?
			};
			let fence = unsafe {
				device
					.create_fence(&fence_info, None)
					.map_err(|e| RhiError::BackendError(format!("Failed to create fence: {e}")))?
			};
			image_available_semaphores.push(VkSemaphore::new(device, sem));
			in_flight_fences.push(VkFence::new(device, fence));
		}

		mochi_log!(
			"Swapchain created: {}x{}, {} images",
			inner.extent.width,
			inner.extent.height,
			targets.len()
		);

		Ok(Self {
			inner: Arc::new(Mutex::new(inner)),
			targets,
			render_finished_semaphores,
			image_available_semaphores,
			in_flight_fences,
			current_frame: 0,
		})
	}

	fn build_targets(inner: &mut SwapchainInner) -> RhiResult<(Vec<VkRenderTarget>, Vec<VkSemaphore>)> {
		let mut targets = Vec::new();
		let mut semaphores = Vec::new();

		for img in &inner.images {
			let subresource_range = vk::ImageSubresourceRange::default()
				.aspect_mask(vk::ImageAspectFlags::COLOR)
				.base_mip_level(0)
				.level_count(1)
				.base_array_layer(0)
				.layer_count(1);

			let view_info = vk::ImageViewCreateInfo::default()
				.image(*img)
				.view_type(vk::ImageViewType::TYPE_2D)
				.format(inner.color_format)
				.subresource_range(subresource_range);

			let view = unsafe {
				inner
					.device
					.create_image_view(&view_info, None)
					.map_err(|e| RhiError::BackendError(format!("Failed to create image view: {e}")))?
			};
			inner.image_views.push(view);
		}

		let depth_extent = vk::Extent3D {
			width: inner.extent.width,
			height: inner.extent.height,
			depth: 1,
		};

		let sample_count = to_vk_sample_count(inner.msaa_samples);

		let depth_image_info = vk::ImageCreateInfo::default()
			.image_type(vk::ImageType::TYPE_2D)
			.format(inner.depth_format)
			.extent(depth_extent)
			.mip_levels(1)
			.array_layers(1)
			.samples(sample_count)
			.tiling(vk::ImageTiling::OPTIMAL)
			.usage(vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT)
			.sharing_mode(vk::SharingMode::EXCLUSIVE)
			.initial_layout(vk::ImageLayout::UNDEFINED);

		let depth_image = unsafe {
			inner
				.device
				.create_image(&depth_image_info, None)
				.map_err(|e| RhiError::BackendError(format!("Failed to create depth image: {e}")))?
		};

		let requirements = unsafe { inner.device.get_image_memory_requirements(depth_image) };
		let alloc_desc = AllocationCreateDesc {
			name: "Swapchain Depth Buffer",
			requirements,
			location: gpu_allocator::MemoryLocation::GpuOnly,
			linear: false,
			allocation_scheme: AllocationScheme::GpuAllocatorManaged,
		};

		let allocation = inner
			.allocator
			.lock()
			.unwrap()
			.allocate(&alloc_desc)
			.map_err(|e| RhiError::BackendError(format!("Failed to allocate depth memory: {e}")))?;

		unsafe {
			inner
				.device
				.bind_image_memory(depth_image, allocation.memory(), allocation.offset())
				.map_err(|e| RhiError::BackendError(format!("Failed to bind depth memory: {e}")))?;
		}

		let depth_subresource = vk::ImageSubresourceRange::default()
			.aspect_mask(vk::ImageAspectFlags::DEPTH)
			.base_mip_level(0)
			.level_count(1)
			.base_array_layer(0)
			.layer_count(1);

		let depth_view_info = vk::ImageViewCreateInfo::default()
			.image(depth_image)
			.view_type(vk::ImageViewType::TYPE_2D)
			.format(inner.depth_format)
			.subresource_range(depth_subresource);

		let depth_view = unsafe {
			inner
				.device
				.create_image_view(&depth_view_info, None)
				.map_err(|e| RhiError::BackendError(format!("Failed to create depth image view: {e}")))?
		};

		inner.depth_image = depth_image;
		inner.depth_view = depth_view;
		inner.depth_allocation = Some(allocation);

		if inner.msaa_samples.count() > 1 {
			let msaa_color_info = vk::ImageCreateInfo::default()
				.image_type(vk::ImageType::TYPE_2D)
				.format(inner.color_format)
				.extent(depth_extent)
				.mip_levels(1)
				.array_layers(1)
				.samples(sample_count)
				.tiling(vk::ImageTiling::OPTIMAL)
				.usage(vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::TRANSIENT_ATTACHMENT)
				.sharing_mode(vk::SharingMode::EXCLUSIVE)
				.initial_layout(vk::ImageLayout::UNDEFINED);

			let msaa_color_image = unsafe {
				inner
					.device
					.create_image(&msaa_color_info, None)
					.map_err(|e| RhiError::BackendError(format!("Failed to create MSAA color image: {e}")))?
			};

			let msaa_reqs = unsafe { inner.device.get_image_memory_requirements(msaa_color_image) };
			let msaa_alloc_desc = AllocationCreateDesc {
				name: "Swapchain MSAA Color Buffer",
				requirements: msaa_reqs,
				location: gpu_allocator::MemoryLocation::GpuOnly,
				linear: false,
				allocation_scheme: AllocationScheme::GpuAllocatorManaged,
			};

			let msaa_alloc = inner
				.allocator
				.lock()
				.unwrap()
				.allocate(&msaa_alloc_desc)
				.map_err(|e| RhiError::BackendError(format!("Failed to allocate MSAA color memory: {e}")))?;

			unsafe {
				inner
					.device
					.bind_image_memory(msaa_color_image, msaa_alloc.memory(), msaa_alloc.offset())
					.map_err(|e| RhiError::BackendError(format!("Failed to bind MSAA color memory: {e}")))?;
			}

			let msaa_subresource = vk::ImageSubresourceRange::default()
				.aspect_mask(vk::ImageAspectFlags::COLOR)
				.base_mip_level(0)
				.level_count(1)
				.base_array_layer(0)
				.layer_count(1);

			let msaa_view_info = vk::ImageViewCreateInfo::default()
				.image(msaa_color_image)
				.view_type(vk::ImageViewType::TYPE_2D)
				.format(inner.color_format)
				.subresource_range(msaa_subresource);

			let msaa_color_view = unsafe {
				inner
					.device
					.create_image_view(&msaa_view_info, None)
					.map_err(|e| RhiError::BackendError(format!("Failed to create MSAA color view: {e}")))?
			};

			inner.msaa_color_image = msaa_color_image;
			inner.msaa_color_view = msaa_color_view;
			inner.msaa_color_allocation = Some(msaa_alloc);
		} else {
			inner.msaa_color_image = vk::Image::null();
			inner.msaa_color_view = vk::ImageView::null();
			inner.msaa_color_allocation = None;
		}

		for i in 0..inner.images.len() {
			let sem = unsafe {
				inner
					.device
					.create_semaphore(&vk::SemaphoreCreateInfo::default(), None)
					.map_err(|e| RhiError::BackendError(format!("Failed to create semaphore: {e}")))?
			};
			semaphores.push(VkSemaphore::new(&inner.device, sem));

			let (color_image, color_view, resolve_image, resolve_view) = if inner.msaa_samples.count() > 1 {
				(inner.msaa_color_image, inner.msaa_color_view, inner.images[i], inner.image_views[i])
			} else {
				(inner.images[i], inner.image_views[i], vk::Image::null(), vk::ImageView::null())
			};

			let target = VkRenderTarget {
				color: vec![VkColorAttachment {
					image: color_image,
					view: color_view,
					format: from_vk_format(inner.color_format),
					resolve: (resolve_image, resolve_view),
					load_op: LoadOp::Clear,
					store_op: if resolve_view != vk::ImageView::null() {
						StoreOp::DontCare
					} else {
						StoreOp::Store
					},
					clear_color: [0.0; 4],
					base_mip_level: 0,
					base_array_layer: 0,
				}],
				depth: if depth_image != vk::Image::null() {
					Some(VkDepthAttachment {
						image: depth_image,
						view: depth_view,
						format: from_vk_format(inner.depth_format),
						resolve: (vk::Image::null(), vk::ImageView::null()),
						load_op: LoadOp::Clear,
						store_op: StoreOp::DontCare,
						clear_depth: 1.0,
						clear_stencil: 0,
						base_mip_level: 0,
						base_array_layer: 0,
					})
				} else {
					None
				},
				extent: inner.extent,
				final_layout: vk::ImageLayout::PRESENT_SRC_KHR,
				samples: inner.msaa_samples,
			};
			targets.push(target);
		}

		Ok((targets, semaphores))
	}
}

impl Swapchain for VkSwapchain {
	fn resize(&mut self, width: u32, height: u32) {
		let mut inner = self.inner.lock().unwrap();
		unsafe {
			let _ = inner.device.device_wait_idle();
		}
		inner.compat.render_pass_cache.clear_framebuffers(&inner.device);

		inner.destroy_resources();

		let old_swapchain = inner.swapchain;
		let caps = unsafe {
			inner
				.surface_loader
				.get_physical_device_surface_capabilities(inner.physical_device, inner.surface)
				.expect("Failed to get surface capabilities on resize")
		};

		let pre_transform = select_pre_transform(&caps);
		let extent = select_swapchain_extent(&caps, pre_transform, width, height);
		inner.extent = extent;

		let mut image_count = caps.min_image_count.max(4);
		if caps.max_image_count > 0 && image_count > caps.max_image_count {
			image_count = caps.max_image_count;
		}

		let composite_alpha = select_composite_alpha(caps.supported_composite_alpha);
		let create_info = vk::SwapchainCreateInfoKHR::default()
			.surface(inner.surface)
			.min_image_count(image_count)
			.image_format(inner.color_format)
			.image_color_space(vk::ColorSpaceKHR::SRGB_NONLINEAR)
			.image_extent(extent)
			.image_array_layers(1)
			.image_usage(vk::ImageUsageFlags::COLOR_ATTACHMENT)
			.image_sharing_mode(vk::SharingMode::EXCLUSIVE)
			.pre_transform(pre_transform)
			.composite_alpha(composite_alpha)
			.present_mode(inner.present_mode)
			.clipped(true)
			.old_swapchain(old_swapchain);

		let new_swapchain = unsafe {
			inner
				.swapchain_loader
				.create_swapchain(&create_info, None)
				.expect("Failed to recreate swapchain")
		};

		unsafe {
			inner.swapchain_loader.destroy_swapchain(old_swapchain, None);
		}
		inner.swapchain = new_swapchain;

		inner.images = unsafe {
			inner
				.swapchain_loader
				.get_swapchain_images(new_swapchain)
				.expect("Failed to get swapchain images")
		};

		let (targets, semaphores) = Self::build_targets(&mut inner).expect("Failed to rebuild swapchain targets");
		self.targets = targets;
		self.render_finished_semaphores = semaphores;
	}

	fn set_msaa(&mut self, samples: MsaaSamples) {
		let mut inner = self.inner.lock().unwrap();
		if inner.msaa_samples == samples {
			return;
		}
		unsafe {
			let _ = inner.device.device_wait_idle();
		}
		inner.compat.render_pass_cache.clear_framebuffers(&inner.device);
		inner.msaa_samples = samples;
		inner.destroy_resources();
		let (targets, semaphores) = Self::build_targets(&mut inner).expect("Failed to rebuild swapchain targets for MSAA");
		self.targets = targets;
		self.render_finished_semaphores = semaphores;
	}

	fn msaa_samples(&self) -> MsaaSamples {
		self.inner.lock().unwrap().msaa_samples
	}

	fn try_acquire_next_image(&mut self) -> RhiResult<u32> {
		let fence = self.in_flight_fences[self.current_frame].handle();
		let sem = self.image_available_semaphores[self.current_frame].handle();
		let inner = self.inner.lock().unwrap();

		unsafe {
			inner
				.device
				.wait_for_fences(&[fence], true, u64::MAX)
				.map_err(|e| RhiError::BackendError(format!("wait_for_fences failed: {e}")))?;
		}

		let (index, _is_suboptimal) = unsafe {
			inner
				.swapchain_loader
				.acquire_next_image(inner.swapchain, u64::MAX, sem, vk::Fence::null())
				.map_err(|e| match e {
					vk::Result::ERROR_OUT_OF_DATE_KHR => RhiError::SwapchainOutOfDate,
					vk::Result::ERROR_SURFACE_LOST_KHR => RhiError::SwapchainLost,
					other => RhiError::BackendError(format!("acquire_next_image error: {other}")),
				})?
		};

		unsafe {
			inner
				.device
				.reset_fences(&[fence])
				.map_err(|e| RhiError::BackendError(format!("reset_fences failed: {e}")))?;
		}

		Ok(index)
	}

	fn extent(&self) -> (u32, u32) {
		let ext = self.inner.lock().unwrap().extent;
		(ext.width, ext.height)
	}

	fn try_present(&mut self, cmd: &dyn Command, image_index: u32) -> RhiResult<()> {
		let vk_cmd = cmd
			.as_any()
			.downcast_ref::<VkCommand>()
			.ok_or_else(|| RhiError::BackendError("Invalid Command backend type".into()))?;

		let wait_sem = [self.image_available_semaphores[self.current_frame].handle()];
		let wait_stage = [vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT];
		let signal_sem = [self.render_finished_semaphores[image_index as usize].handle()];
		let fence = self.in_flight_fences[self.current_frame].handle();
		let cmds = [vk_cmd.handle()];

		let submit_info = vk::SubmitInfo::default()
			.command_buffers(&cmds)
			.wait_semaphores(&wait_sem)
			.wait_dst_stage_mask(&wait_stage)
			.signal_semaphores(&signal_sem);

		let inner = self.inner.lock().unwrap();
		unsafe {
			inner
				.device
				.queue_submit(inner.queue, &[submit_info], fence)
				.map_err(|e| RhiError::BackendError(format!("queue_submit failed: {e}")))?;
		}

		let swapchains = [inner.swapchain];
		let image_indices = [image_index];
		let present_info = vk::PresentInfoKHR::default()
			.wait_semaphores(&signal_sem)
			.swapchains(&swapchains)
			.image_indices(&image_indices);

		let res = unsafe {
			inner
				.swapchain_loader
				.queue_present(inner.queue, &present_info)
				.map_err(|e| match e {
					vk::Result::ERROR_OUT_OF_DATE_KHR => RhiError::SwapchainOutOfDate,
					vk::Result::ERROR_SURFACE_LOST_KHR => RhiError::SwapchainLost,
					other => RhiError::BackendError(format!("queue_present error: {other}")),
				})
		};

		self.current_frame = (self.current_frame + 1) % MAX_FRAMES_IN_FLIGHT;
		res.map(|_| ())
	}

	fn image_count(&self) -> u32 {
		self.targets.len() as u32
	}

	fn render_target(&self, index: u32) -> Option<&dyn RenderTarget> {
		self.targets.get(index as usize).map(|t| t as &dyn RenderTarget)
	}

	fn vsync(&self) -> bool {
		self.inner.lock().unwrap().vsync
	}

	fn color_format(&self) -> Format {
		from_vk_format(self.inner.lock().unwrap().color_format)
	}
}

fn select_pre_transform(caps: &vk::SurfaceCapabilitiesKHR) -> vk::SurfaceTransformFlagsKHR {
	if caps.supported_transforms.contains(vk::SurfaceTransformFlagsKHR::IDENTITY) {
		vk::SurfaceTransformFlagsKHR::IDENTITY
	} else {
		caps.current_transform
	}
}

fn select_swapchain_extent(
	caps: &vk::SurfaceCapabilitiesKHR,
	pre_transform: vk::SurfaceTransformFlagsKHR,
	req_width: u32,
	req_height: u32,
) -> vk::Extent2D {
	if caps.current_extent.width != u32::MAX {
		let rotated_90_or_270 = caps.current_transform.contains(vk::SurfaceTransformFlagsKHR::ROTATE_90)
			|| caps.current_transform.contains(vk::SurfaceTransformFlagsKHR::ROTATE_270);
		let swap_needed = pre_transform == vk::SurfaceTransformFlagsKHR::IDENTITY
			&& rotated_90_or_270
			&& req_width > 0
			&& req_height > 0
			&& ((req_width > req_height) != (caps.current_extent.width > caps.current_extent.height));
		if swap_needed {
			vk::Extent2D {
				width: caps
					.current_extent
					.height
					.clamp(caps.min_image_extent.width, caps.max_image_extent.width),
				height: caps
					.current_extent
					.width
					.clamp(caps.min_image_extent.height, caps.max_image_extent.height),
			}
		} else {
			caps.current_extent
		}
	} else {
		vk::Extent2D {
			width: req_width.clamp(caps.min_image_extent.width, caps.max_image_extent.width),
			height: req_height.clamp(caps.min_image_extent.height, caps.max_image_extent.height),
		}
	}
}

fn select_composite_alpha(supported: vk::CompositeAlphaFlagsKHR) -> vk::CompositeAlphaFlagsKHR {
	for flag in [
		vk::CompositeAlphaFlagsKHR::OPAQUE,
		vk::CompositeAlphaFlagsKHR::INHERIT,
		vk::CompositeAlphaFlagsKHR::PRE_MULTIPLIED,
		vk::CompositeAlphaFlagsKHR::POST_MULTIPLIED,
	] {
		if supported.contains(flag) {
			return flag;
		}
	}
	vk::CompositeAlphaFlagsKHR::OPAQUE
}
