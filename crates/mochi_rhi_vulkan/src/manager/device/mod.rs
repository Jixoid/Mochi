// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


mod bindless;
mod features;
mod instance;
mod physical;
mod rhi_impl;

pub use bindless::VkBindlessHeap;
pub use features::DeviceCompat;
pub use rhi_impl::VkDeviceBuilder;

use std::ffi::CStr;
use std::sync::{Arc, Mutex};
use ash::vk;
use gpu_allocator::vulkan::{Allocator as GpuAllocator, AllocatorCreateDesc};

use mochi_except::*;
use mochi_rhi::{Allocator, CommandManager, DeviceOptions, Queue, QueueGroup, RhiError, RhiResult, Surface};

use crate::{VkAllocator, VkCommandManager, VkPipelineManager, VkSampler2, VkSurface, VkSwapchain, VkUploader, VkView2};


pub struct DeviceInner {
	pub(super) entry: ash::Entry,
	pub(super) surface_loader: Option<ash::khr::surface::Instance>,
	pub(super) debug_utils_loader: Option<ash::ext::debug_utils::Instance>,
	pub(super) debug_messenger: Option<vk::DebugUtilsMessengerEXT>,
	pub(super) allocator: Option<Arc<Mutex<GpuAllocator>>>,
	pub(super) device: Option<ash::Device>,
	pub(super) instance: Option<ash::Instance>,
	pub(super) physical_device: vk::PhysicalDevice,
	pub(super) queue: vk::Queue,
	pub(super) queue_family: u32,
	pub(super) main_q: Queue,
	pub(super) graphic_q: QueueGroup,
	pub(super) compute_q: QueueGroup,
	pub(super) transfer_q: QueueGroup,
	pub(super) bindless_heap: Option<VkBindlessHeap>,
	pub(super) compat: Arc<DeviceCompat>,
}

unsafe impl Send for DeviceInner {}
unsafe impl Sync for DeviceInner {}

impl DeviceInner {
	pub fn device(&self) -> &ash::Device {
		self.device.as_ref().expect("VkDevice logical device already destroyed")
	}

	pub fn instance(&self) -> &ash::Instance {
		self.instance.as_ref().expect("VkDevice instance already destroyed")
	}

	pub fn surface_loader(&self) -> &ash::khr::surface::Instance {
		self.surface_loader.as_ref().expect("VkDevice surface loader already destroyed")
	}

	pub fn allocator(&self) -> &Arc<Mutex<GpuAllocator>> {
		self.allocator.as_ref().expect("VkDevice allocator already destroyed")
	}

	pub fn bindless_layout(&self) -> Option<vk::DescriptorSetLayout> {
		self.bindless_heap.as_ref().map(|h| h.layout)
	}

	pub fn bindless_set(&self) -> Option<vk::DescriptorSet> {
		self.bindless_heap.as_ref().map(|h| h.set)
	}
}

impl Drop for DeviceInner {
	fn drop(&mut self) {
		unsafe {
			if let Some(device) = &self.device {
				let _ = device.device_wait_idle();
				self.compat.render_pass_cache.destroy_all(device);
				if let Some(heap) = &self.bindless_heap {
					heap.destroy(device);
				}
			}
			drop(self.allocator.take());
			if let Some(device) = self.device.take() {
				device.destroy_device(None);
			}
			if let (Some(loader), Some(messenger)) = (&self.debug_utils_loader, self.debug_messenger) {
				loader.destroy_debug_utils_messenger(messenger, None);
			}
			self.surface_loader = None;
			self.debug_utils_loader = None;
			if let Some(instance) = self.instance.take() {
				instance.destroy_instance(None);
			}
		}
	}
}


#[derive(Clone)]
pub struct VkDevice {
	pub(super) inner: Arc<DeviceInner>,
}

unsafe impl Send for VkDevice {}
unsafe impl Sync for VkDevice {}

impl VkDevice {
	pub fn new(app_name: &str, major: u16, minor: u16, patch: u16, options: DeviceOptions) -> RhiResult<Self> {
		let inst = instance::create_instance(app_name, major, minor, patch, options.validation)?;
		let sel = physical::pick_physical_device(&inst.instance)?;
		let (device, queue, compat) =
			features::create_logical_device(&inst.instance, inst.api_version, &sel, inst.debug_utils_loader.is_some())?;

		let caps = compat.caps;
		let allocator_desc = AllocatorCreateDesc {
			instance: inst.instance.clone(),
			device: device.clone(),
			physical_device: sel.physical_device,
			debug_settings: Default::default(),
			buffer_device_address: caps.has_buffer_device_address_core || caps.has_buffer_device_address_khr,
			// The default fixed 256 MiB device blocks left up to ~200 MiB reserved but unused.
			allocation_sizes: gpu_allocator::AllocationSizes::new(64 << 20, 32 << 20),
		};
		let allocator =
			GpuAllocator::new(&allocator_desc).map_err(|e| RhiError::InitializationFailed(format!("Failed to create GPU allocator: {e}")))?;

		let dev_name = unsafe { CStr::from_ptr(sel.properties.device_name.as_ptr()) }.to_string_lossy();
		let pdt = physical::device_type_label(sel.properties.device_type);
		let vk_major = vk::api_version_major(caps.api_version);
		let vk_minor = vk::api_version_minor(caps.api_version);
		mochi_log!(
			"Device initialized: {dev_name} ({pdt}, Vulkan {vk_major}.{vk_minor}, dynamic_rendering={}, sync2={})",
			caps.use_dynamic_rendering(),
			caps.use_synchronization2()
		);

		let bindless_heap = VkBindlessHeap::new(&device)?;

		let main_q = Queue::new(sel.queue_family);
		let mut graphic_q = QueueGroup::new();
		graphic_q.add_primary(Queue::new(sel.queue_family));

		let inner = DeviceInner {
			entry: inst.entry,
			instance: Some(inst.instance),
			physical_device: sel.physical_device,
			device: Some(device),
			queue,
			queue_family: sel.queue_family,
			main_q,
			graphic_q,
			compute_q: QueueGroup::new(),
			transfer_q: QueueGroup::new(),
			allocator: Some(Arc::new(Mutex::new(allocator))),
			surface_loader: Some(inst.surface_loader),
			debug_utils_loader: inst.debug_utils_loader,
			debug_messenger: inst.debug_messenger,
			bindless_heap: Some(bindless_heap),
			compat,
		};

		Ok(Self { inner: Arc::new(inner) })
	}

	pub fn device(&self) -> &ash::Device {
		self.inner.device()
	}

	pub fn instance(&self) -> &ash::Instance {
		self.inner.instance()
	}

	pub fn physical_device(&self) -> vk::PhysicalDevice {
		self.inner.physical_device
	}

	pub fn create_allocator(&self) -> VkAllocator {
		VkAllocator::new(self.inner.device(), self.inner.allocator().clone(), self.inner.compat.clone())
	}

	pub fn create_pipeline_manager(&self) -> VkPipelineManager {
		VkPipelineManager::new(
			self.inner.device(),
			self.inner.compat.clone(),
			self.inner.bindless_layout(),
			self.inner.bindless_set(),
		)
	}

	pub fn create_command_manager(&self) -> RhiResult<VkCommandManager> {
		VkCommandManager::new(
			self.inner.device(),
			self.inner.queue_family,
			self.inner.queue,
			self.inner.compat.clone(),
		)
	}

	pub fn create_uploader(&self, allocator: Arc<dyn Allocator>, command_manager: Arc<dyn CommandManager>) -> VkUploader {
		VkUploader::new(self.inner.device(), self.inner.compat.clone(), allocator, command_manager)
	}

	pub fn create_swapchain(&self, surface: &dyn Surface, width: u32, height: u32, vsync: bool) -> RhiResult<VkSwapchain> {
		let vk_surface = surface
			.as_any()
			.downcast_ref::<VkSurface>()
			.ok_or_else(|| RhiError::SurfaceCreation("Invalid Surface backend type".into()))?;

		VkSwapchain::new(
			self.inner.instance(),
			self.inner.device(),
			self.inner.surface_loader().clone(),
			self.inner.physical_device,
			self.inner.allocator().clone(),
			self.inner.queue,
			vk_surface.vk_handle(),
			width,
			height,
			vsync,
			self.inner.compat.clone(),
		)
	}

	pub fn write_texture_descriptor(&self, view: &VkView2) -> u32 {
		self.write_raw_texture_descriptor(view.handle())
	}

	pub fn update_texture_descriptor(&self, id: u32, view: &VkView2) {
		self.update_raw_texture_descriptor(id, view.handle());
	}

	pub fn write_raw_texture_descriptor(&self, view: vk::ImageView) -> u32 {
		if let Some(heap) = &self.inner.bindless_heap {
			heap.write_raw(self.inner.device(), view)
		} else {
			0
		}
	}

	pub fn update_raw_texture_descriptor(&self, id: u32, view: vk::ImageView) {
		if let Some(heap) = &self.inner.bindless_heap {
			heap.update_raw(self.inner.device(), id, view);
		}
	}

	pub fn write_cubemap_descriptor(&self, view: &VkView2) -> u32 {
		if let Some(heap) = &self.inner.bindless_heap {
			heap.write_cubemap_raw(self.inner.device(), view.handle())
		} else {
			0
		}
	}

	pub fn update_cubemap_descriptor(&self, id: u32, view: &VkView2) {
		if let Some(heap) = &self.inner.bindless_heap {
			heap.update_cubemap_raw(self.inner.device(), id, view.handle());
		}
	}

	pub fn write_sampler_descriptor(&self, sampler: &VkSampler2) -> u32 {
		if let Some(heap) = &self.inner.bindless_heap {
			heap.write_sampler_raw(self.inner.device(), sampler.handle())
		} else {
			0
		}
	}

	pub fn update_sampler_descriptor(&self, id: u32, sampler: &VkSampler2) {
		if let Some(heap) = &self.inner.bindless_heap {
			heap.update_sampler_raw(self.inner.device(), id, sampler.handle());
		}
	}
}
