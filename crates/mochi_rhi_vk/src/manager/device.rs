/*
	This file is part of QAOS

	This file is licensed under the GNU General Public License version 3 (GPL3).

	You should have received a copy of the GNU General Public License
	along with QAOS. If not, see <https://www.gnu.org/licenses/>.

	Copyright (c) 2025-2026 by Kadir Aydın.
*/


use std::ffi::CString;
use std::sync::{Arc, Mutex};
use ash::vk::{self, PhysicalDeviceType};
use gpu_allocator::vulkan::{Allocator as GpuAllocator, AllocatorCreateDesc};
use raw_window_handle::{DisplayHandle, WindowHandle};

use mochi_except::*;
use mochi_rhi::{
	Allocator, Buffer, CommandManager, Device, DeviceBuilder, ExportableTarget, ExternalMemoryHandle, Format, ImportedTexture,
	PipelineManager, QueryPool, Queue, QueueGroup, RenderTarget, RenderTargetBuilder, RhiError, RhiResult, Sampler2, Surface, Swapchain,
	View2,
};

#[cfg(any(unix, windows))]
use crate::external::{ExportableImage, ImportedExternalTexture};

use crate::{VkAllocator, VkCommandManager, VkPipelineManager, VkSurface, VkSwapchain, VkUploader};
use crate::{VkQueryPool, VkSampler2, VkView2};
use crate::RenderPassCache;
use crate::VkRenderTarget;


pub struct VkBindlessHeap {
	pub layout: vk::DescriptorSetLayout,
	pub pool: vk::DescriptorPool,
	pub set: vk::DescriptorSet,
	pub next_id: Mutex<u32>,
}

#[derive(Debug, Clone, Copy)]
pub struct DeviceCapabilities {
	pub api_version: u32,
	pub has_dynamic_rendering_core: bool,
	pub has_dynamic_rendering_khr: bool,
	pub has_synchronization2_core: bool,
	pub has_synchronization2_khr: bool,
	pub has_buffer_device_address_core: bool,
	pub has_buffer_device_address_khr: bool,
	pub has_descriptor_indexing: bool,
	pub has_scalar_block_layout: bool,
	pub has_shader_int64: bool,
	pub has_depth_clamp: bool,
	pub has_sampler_anisotropy: bool,
	pub timestamp_period_ns: f32,
}

impl DeviceCapabilities {
	pub fn use_dynamic_rendering(&self) -> bool {
		self.has_dynamic_rendering_core || self.has_dynamic_rendering_khr
	}

	pub fn use_synchronization2(&self) -> bool {
		self.has_synchronization2_core || self.has_synchronization2_khr
	}
}

pub struct DeviceCompat {
	pub caps: DeviceCapabilities,
	pub dynamic_rendering_khr: Option<ash::khr::dynamic_rendering::Device>,
	pub synchronization2_khr: Option<ash::khr::synchronization2::Device>,
	pub buffer_device_address_khr: Option<ash::khr::buffer_device_address::Device>,
	pub debug_utils_device: Option<ash::ext::debug_utils::Device>,
	pub render_pass_cache: RenderPassCache,
}

pub struct DeviceInner {
	entry: ash::Entry,
	surface_loader: Option<ash::khr::surface::Instance>,
	debug_utils_loader: Option<ash::ext::debug_utils::Instance>,
	debug_messenger: Option<vk::DebugUtilsMessengerEXT>,
	allocator: Option<Arc<Mutex<GpuAllocator>>>,
	device: Option<ash::Device>,
	instance: Option<ash::Instance>,
	physical_device: vk::PhysicalDevice,
	queue: vk::Queue,
	queue_family: u32,
	main_q: Queue,
	graphic_q: QueueGroup,
	compute_q: QueueGroup,
	transfer_q: QueueGroup,
	bindless_heap: Option<VkBindlessHeap>,
	compat: Arc<DeviceCompat>,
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
					device.destroy_descriptor_pool(heap.pool, None);
					device.destroy_descriptor_set_layout(heap.layout, None);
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

unsafe extern "system" fn vulkan_debug_callback(
	message_severity: vk::DebugUtilsMessageSeverityFlagsEXT,
	message_types: vk::DebugUtilsMessageTypeFlagsEXT,
	p_callback_data: *const vk::DebugUtilsMessengerCallbackDataEXT,
	_p_user_data: *mut std::ffi::c_void,
) -> vk::Bool32 {
	let message = if !p_callback_data.is_null() && unsafe { !(*p_callback_data).p_message.is_null() } {
		unsafe { std::ffi::CStr::from_ptr((*p_callback_data).p_message) }.to_string_lossy()
	} else {
		std::borrow::Cow::Borrowed("unknown")
	};

	let type_str = if message_types.contains(vk::DebugUtilsMessageTypeFlagsEXT::PERFORMANCE) {
		"PERF"
	} else if message_types.contains(vk::DebugUtilsMessageTypeFlagsEXT::VALIDATION) {
		"VALIDATION"
	} else {
		"GENERAL"
	};

	if message_severity.contains(vk::DebugUtilsMessageSeverityFlagsEXT::ERROR) {
		mochi_error!("[Vulkan {type_str}] {message}");
	} else if message_severity.contains(vk::DebugUtilsMessageSeverityFlagsEXT::WARNING) {
		mochi_warn!("[Vulkan {type_str}] {message}");
	} else {
		mochi_verb!("[Vulkan {type_str}] {message}");
	}

	vk::FALSE
}

#[derive(Clone)]
pub struct VkDevice {
	inner: Arc<DeviceInner>,
}

unsafe impl Send for VkDevice {}
unsafe impl Sync for VkDevice {}

impl VkDevice {
	pub fn new_with_options(app_name: &str, major: u16, minor: u16, patch: u16, _build: u16, validation: bool) -> RhiResult<Self> {
		let entry = unsafe { ash::Entry::load().map_err(|e| RhiError::InitializationFailed(format!("{e}")))? };

		let instance_api_version = unsafe { entry.try_enumerate_instance_version() }
			.unwrap_or(None)
			.unwrap_or(vk::API_VERSION_1_1)
			.clamp(vk::API_VERSION_1_1, vk::API_VERSION_1_3);

		let app_cname = CString::new(app_name).map_err(|e| RhiError::InitializationFailed(e.to_string()))?;
		let app_info = vk::ApplicationInfo::default()
			.application_name(&app_cname)
			.application_version(vk::make_api_version(0, major as u32, minor as u32, patch as u32))
			.engine_name(c"Mochi")
			.engine_version(vk::make_api_version(0, 0, 1, 0))
			.api_version(instance_api_version);

		let mut extension_names = vec![ash::khr::surface::NAME.as_ptr()];

		#[cfg(all(unix, not(target_os = "android"), not(target_os = "macos")))]
		{
			extension_names.push(ash::khr::wayland_surface::NAME.as_ptr());
			extension_names.push(ash::khr::xlib_surface::NAME.as_ptr());
			extension_names.push(ash::khr::xcb_surface::NAME.as_ptr());
		}

		#[cfg(windows)]
		{
			extension_names.push(ash::khr::win32_surface::NAME.as_ptr());
		}

		#[cfg(target_os = "android")]
		{
			extension_names.push(ash::khr::android_surface::NAME.as_ptr());
		}

		let supported_inst_exts = unsafe { entry.enumerate_instance_extension_properties(None).unwrap_or_default() };
		let mut enabled_inst_extensions = Vec::new();
		for req in &extension_names {
			let req_cstr = unsafe { std::ffi::CStr::from_ptr(*req) };
			if supported_inst_exts.iter().any(|ext| {
				let name = unsafe { std::ffi::CStr::from_ptr(ext.extension_name.as_ptr()) };
				name == req_cstr
			}) {
				enabled_inst_extensions.push(*req);
			}
		}

		let available_layers = unsafe { entry.enumerate_instance_layer_properties().unwrap_or_default() };

		let khronos_validation_layer = c"VK_LAYER_KHRONOS_validation";
		let has_validation_layer = available_layers.iter().any(|layer| {
			let name = unsafe { std::ffi::CStr::from_ptr(layer.layer_name.as_ptr()) };
			name == khronos_validation_layer
		});

		let mut enabled_layers = Vec::new();
		let mut debug_enabled = false;

		if validation {
			if has_validation_layer {
				enabled_layers.push(khronos_validation_layer.as_ptr());
				mochi_log!("Vulkan validation layer enabled (VK_LAYER_KHRONOS_validation)");

				let debug_utils_ext_name = ash::ext::debug_utils::NAME;
				let has_debug_utils = supported_inst_exts.iter().any(|ext| {
					let name = unsafe { std::ffi::CStr::from_ptr(ext.extension_name.as_ptr()) };
					name == debug_utils_ext_name
				});

				if has_debug_utils {
					if !enabled_inst_extensions.contains(&debug_utils_ext_name.as_ptr()) {
						enabled_inst_extensions.push(debug_utils_ext_name.as_ptr());
					}
					debug_enabled = true;
				}
			} else {
				mochi_warn!("Vulkan validation layer requested, but 'VK_LAYER_KHRONOS_validation' was not found on this system");
			}
		}

		let mut debug_info = vk::DebugUtilsMessengerCreateInfoEXT::default()
			.message_severity(vk::DebugUtilsMessageSeverityFlagsEXT::ERROR | vk::DebugUtilsMessageSeverityFlagsEXT::WARNING)
			.message_type(
				vk::DebugUtilsMessageTypeFlagsEXT::GENERAL
					| vk::DebugUtilsMessageTypeFlagsEXT::VALIDATION
					| vk::DebugUtilsMessageTypeFlagsEXT::PERFORMANCE,
			)
			.pfn_user_callback(Some(vulkan_debug_callback));

		let mut instance_create_info = vk::InstanceCreateInfo::default()
			.application_info(&app_info)
			.enabled_extension_names(&enabled_inst_extensions)
			.enabled_layer_names(&enabled_layers);

		if debug_enabled {
			instance_create_info = instance_create_info.push_next(&mut debug_info);
		}

		let instance = unsafe {
			entry
				.create_instance(&instance_create_info, None)
				.map_err(|e| RhiError::InitializationFailed(format!("Failed to create Vulkan instance: {e}")))?
		};

		let (debug_utils_loader, debug_messenger) = if debug_enabled {
			let loader = ash::ext::debug_utils::Instance::new(&entry, &instance);
			let messenger = unsafe { loader.create_debug_utils_messenger(&debug_info, None).ok() };
			(Some(loader), messenger)
		} else {
			(None, None)
		};

		let surface_loader = ash::khr::surface::Instance::new(&entry, &instance);

		let physical_devices = unsafe {
			instance
				.enumerate_physical_devices()
				.map_err(|e| RhiError::InitializationFailed(format!("{e}")))?
		};

		let mut selected_phys = None;
		let mut selected_q_family = None;

		for phys in &physical_devices {
			let props = unsafe { instance.get_physical_device_properties(*phys) };
			if props.device_type == vk::PhysicalDeviceType::DISCRETE_GPU {
				let q_props = unsafe { instance.get_physical_device_queue_family_properties(*phys) };
				for (idx, q) in q_props.iter().enumerate() {
					if q.queue_flags.contains(vk::QueueFlags::GRAPHICS | vk::QueueFlags::COMPUTE) {
						selected_phys = Some(*phys);
						selected_q_family = Some(idx as u32);
						break;
					}
				}
				if selected_phys.is_some() {
					break;
				}
			}
		}

		if selected_phys.is_none() {
			for phys in &physical_devices {
				let q_props = unsafe { instance.get_physical_device_queue_family_properties(*phys) };
				for (idx, q) in q_props.iter().enumerate() {
					if q.queue_flags.contains(vk::QueueFlags::GRAPHICS | vk::QueueFlags::COMPUTE) {
						selected_phys = Some(*phys);
						selected_q_family = Some(idx as u32);
						break;
					}
				}
				if selected_phys.is_some() {
					break;
				}
			}
		}

		let physical_device = selected_phys.ok_or_else(|| RhiError::InitializationFailed("No suitable Vulkan physical device found".into()))?;
		let queue_family = selected_q_family.unwrap();

		let queue_priorities = [1.0f32];
		let queue_create_info = vk::DeviceQueueCreateInfo::default()
			.queue_family_index(queue_family)
			.queue_priorities(&queue_priorities);

		let queue_create_infos = [queue_create_info];

		let props = unsafe { instance.get_physical_device_properties(physical_device) };
		let device_api_version = props.api_version.min(instance_api_version);
		let force_legacy = std::env::var("MOCHI_FORCE_VK11_FALLBACK").ok().as_deref() == Some("1");

		let supported_dev_exts = unsafe { instance.enumerate_device_extension_properties(physical_device).unwrap_or_default() };
		let has_ext = |target: &std::ffi::CStr| {
			supported_dev_exts.iter().any(|ext| {
				let name = unsafe { std::ffi::CStr::from_ptr(ext.extension_name.as_ptr()) };
				name == target
			})
		};

		let mut enabled_dev_extensions = Vec::new();
		if has_ext(ash::khr::swapchain::NAME) {
			enabled_dev_extensions.push(ash::khr::swapchain::NAME.as_ptr());
		}
		#[cfg(unix)]
		if has_ext(ash::khr::external_memory_fd::NAME) {
			enabled_dev_extensions.push(ash::khr::external_memory_fd::NAME.as_ptr());
		}
		#[cfg(windows)]
		if has_ext(ash::khr::external_memory_win32::NAME) {
			enabled_dev_extensions.push(ash::khr::external_memory_win32::NAME.as_ptr());
		}

		let has_dyn_khr_ext = !force_legacy && has_ext(ash::khr::dynamic_rendering::NAME);
		let has_sync2_khr_ext = !force_legacy && has_ext(ash::khr::synchronization2::NAME);
		let has_bda_khr_ext = has_ext(ash::khr::buffer_device_address::NAME);
		let has_di_ext = has_ext(ash::ext::descriptor_indexing::NAME);
		let has_sbl_ext = has_ext(ash::ext::scalar_block_layout::NAME);

		let mut sup_f12 = vk::PhysicalDeviceVulkan12Features::default();
		let mut sup_f13 = vk::PhysicalDeviceVulkan13Features::default();
		let mut sup_dyn_khr = vk::PhysicalDeviceDynamicRenderingFeaturesKHR::default();
		let mut sup_sync2_khr = vk::PhysicalDeviceSynchronization2FeaturesKHR::default();
		let mut sup_bda_khr = vk::PhysicalDeviceBufferDeviceAddressFeaturesKHR::default();
		let mut sup_di_ext = vk::PhysicalDeviceDescriptorIndexingFeaturesEXT::default();
		let mut sup_sbl_ext = vk::PhysicalDeviceScalarBlockLayoutFeaturesEXT::default();

		{
			let mut sup_f2 = vk::PhysicalDeviceFeatures2::default();
			if device_api_version >= vk::API_VERSION_1_3 {
				sup_f2 = sup_f2.push_next(&mut sup_f12).push_next(&mut sup_f13);
			} else if device_api_version >= vk::API_VERSION_1_2 {
				sup_f2 = sup_f2.push_next(&mut sup_f12);
				if has_dyn_khr_ext {
					sup_f2 = sup_f2.push_next(&mut sup_dyn_khr);
				}
				if has_sync2_khr_ext {
					sup_f2 = sup_f2.push_next(&mut sup_sync2_khr);
				}
			} else {
				if has_bda_khr_ext {
					sup_f2 = sup_f2.push_next(&mut sup_bda_khr);
				}
				if has_di_ext {
					sup_f2 = sup_f2.push_next(&mut sup_di_ext);
				}
				if has_sbl_ext {
					sup_f2 = sup_f2.push_next(&mut sup_sbl_ext);
				}
				if has_dyn_khr_ext {
					sup_f2 = sup_f2.push_next(&mut sup_dyn_khr);
				}
				if has_sync2_khr_ext {
					sup_f2 = sup_f2.push_next(&mut sup_sync2_khr);
				}
			}
			unsafe {
				instance.get_physical_device_features2(physical_device, &mut sup_f2);
			}
		}

		let sup_f10 = {
			let mut f2 = vk::PhysicalDeviceFeatures2::default();
			unsafe {
				instance.get_physical_device_features2(physical_device, &mut f2);
			}
			f2.features
		};

		let props = unsafe { instance.get_physical_device_properties(physical_device) };

		let mut caps = DeviceCapabilities {
			api_version: device_api_version,
			has_dynamic_rendering_core: false,
			has_dynamic_rendering_khr: false,
			has_synchronization2_core: false,
			has_synchronization2_khr: false,
			has_buffer_device_address_core: false,
			has_buffer_device_address_khr: false,
			has_descriptor_indexing: false,
			has_scalar_block_layout: false,
			has_shader_int64: sup_f10.shader_int64 == vk::TRUE,
			has_depth_clamp: sup_f10.depth_clamp == vk::TRUE,
			has_sampler_anisotropy: sup_f10.sampler_anisotropy == vk::TRUE,
			timestamp_period_ns: props.limits.timestamp_period,
		};

		let mut features12 = vk::PhysicalDeviceVulkan12Features::default();
		let mut features13 = vk::PhysicalDeviceVulkan13Features::default();
		let mut features_dyn_khr = vk::PhysicalDeviceDynamicRenderingFeaturesKHR::default();
		let mut features_sync2_khr = vk::PhysicalDeviceSynchronization2FeaturesKHR::default();
		let mut features_bda_khr = vk::PhysicalDeviceBufferDeviceAddressFeaturesKHR::default();
		let mut features_di_ext = vk::PhysicalDeviceDescriptorIndexingFeaturesEXT::default();
		let mut features_sbl_ext = vk::PhysicalDeviceScalarBlockLayoutFeaturesEXT::default();

		if device_api_version >= vk::API_VERSION_1_2 {
			caps.has_buffer_device_address_core = sup_f12.buffer_device_address == vk::TRUE;
			caps.has_descriptor_indexing = sup_f12.descriptor_indexing == vk::TRUE;
			caps.has_scalar_block_layout = sup_f12.scalar_block_layout == vk::TRUE;

			features12 = features12
				.buffer_device_address(caps.has_buffer_device_address_core)
				.descriptor_indexing(caps.has_descriptor_indexing)
				.shader_sampled_image_array_non_uniform_indexing(sup_f12.shader_sampled_image_array_non_uniform_indexing == vk::TRUE)
				.descriptor_binding_partially_bound(sup_f12.descriptor_binding_partially_bound == vk::TRUE)
				.descriptor_binding_sampled_image_update_after_bind(sup_f12.descriptor_binding_sampled_image_update_after_bind == vk::TRUE)
				.runtime_descriptor_array(sup_f12.runtime_descriptor_array == vk::TRUE)
				.scalar_block_layout(caps.has_scalar_block_layout);
		} else {
			if has_bda_khr_ext && sup_bda_khr.buffer_device_address == vk::TRUE {
				caps.has_buffer_device_address_khr = true;
				enabled_dev_extensions.push(ash::khr::buffer_device_address::NAME.as_ptr());
				features_bda_khr = features_bda_khr.buffer_device_address(true);
			}
			if has_di_ext && sup_di_ext.descriptor_binding_partially_bound == vk::TRUE {
				caps.has_descriptor_indexing = true;
				enabled_dev_extensions.push(ash::ext::descriptor_indexing::NAME.as_ptr());
				features_di_ext = features_di_ext
					.shader_sampled_image_array_non_uniform_indexing(sup_di_ext.shader_sampled_image_array_non_uniform_indexing == vk::TRUE)
					.descriptor_binding_partially_bound(sup_di_ext.descriptor_binding_partially_bound == vk::TRUE)
					.descriptor_binding_sampled_image_update_after_bind(sup_di_ext.descriptor_binding_sampled_image_update_after_bind == vk::TRUE)
					.runtime_descriptor_array(sup_di_ext.runtime_descriptor_array == vk::TRUE);
			}
			if has_sbl_ext && sup_sbl_ext.scalar_block_layout == vk::TRUE {
				caps.has_scalar_block_layout = true;
				enabled_dev_extensions.push(ash::ext::scalar_block_layout::NAME.as_ptr());
				features_sbl_ext = features_sbl_ext.scalar_block_layout(true);
			}
		}

		if device_api_version >= vk::API_VERSION_1_3 && !force_legacy {
			caps.has_dynamic_rendering_core = sup_f13.dynamic_rendering == vk::TRUE;
			caps.has_synchronization2_core = sup_f13.synchronization2 == vk::TRUE;
			features13 = features13
				.dynamic_rendering(caps.has_dynamic_rendering_core)
				.synchronization2(caps.has_synchronization2_core);
		} else if !force_legacy {
			if has_dyn_khr_ext && sup_dyn_khr.dynamic_rendering == vk::TRUE {
				caps.has_dynamic_rendering_khr = true;
				enabled_dev_extensions.push(ash::khr::dynamic_rendering::NAME.as_ptr());
				if has_ext(ash::khr::create_renderpass2::NAME) {
					enabled_dev_extensions.push(ash::khr::create_renderpass2::NAME.as_ptr());
				}
				if has_ext(ash::khr::depth_stencil_resolve::NAME) {
					enabled_dev_extensions.push(ash::khr::depth_stencil_resolve::NAME.as_ptr());
				}
				features_dyn_khr = features_dyn_khr.dynamic_rendering(true);
			}
			if has_sync2_khr_ext && sup_sync2_khr.synchronization2 == vk::TRUE {
				caps.has_synchronization2_khr = true;
				enabled_dev_extensions.push(ash::khr::synchronization2::NAME.as_ptr());
				features_sync2_khr = features_sync2_khr.synchronization2(true);
			}
		}

		let features = vk::PhysicalDeviceFeatures::default()
			.sampler_anisotropy(caps.has_sampler_anisotropy)
			.shader_int64(caps.has_shader_int64)
			.depth_clamp(caps.has_depth_clamp);

		let mut device_create_info = vk::DeviceCreateInfo::default()
			.queue_create_infos(&queue_create_infos)
			.enabled_extension_names(&enabled_dev_extensions)
			.enabled_features(&features);

		if device_api_version >= vk::API_VERSION_1_3 {
			device_create_info = device_create_info.push_next(&mut features12).push_next(&mut features13);
		} else if device_api_version >= vk::API_VERSION_1_2 {
			device_create_info = device_create_info.push_next(&mut features12);
			if caps.has_dynamic_rendering_khr {
				device_create_info = device_create_info.push_next(&mut features_dyn_khr);
			}
			if caps.has_synchronization2_khr {
				device_create_info = device_create_info.push_next(&mut features_sync2_khr);
			}
		} else {
			if caps.has_buffer_device_address_khr {
				device_create_info = device_create_info.push_next(&mut features_bda_khr);
			}
			if caps.has_descriptor_indexing {
				device_create_info = device_create_info.push_next(&mut features_di_ext);
			}
			if caps.has_scalar_block_layout {
				device_create_info = device_create_info.push_next(&mut features_sbl_ext);
			}
			if caps.has_dynamic_rendering_khr {
				device_create_info = device_create_info.push_next(&mut features_dyn_khr);
			}
			if caps.has_synchronization2_khr {
				device_create_info = device_create_info.push_next(&mut features_sync2_khr);
			}
		}

		let device = unsafe {
			instance
				.create_device(physical_device, &device_create_info, None)
				.map_err(|e| RhiError::InitializationFailed(format!("Failed to create Vulkan logical device: {e}")))?
		};

		let queue = unsafe { device.get_device_queue(queue_family, 0) };

		let dynamic_rendering_khr = if caps.has_dynamic_rendering_khr && !caps.has_dynamic_rendering_core {
			Some(ash::khr::dynamic_rendering::Device::new(&instance, &device))
		} else {
			None
		};
		let synchronization2_khr = if caps.has_synchronization2_khr && !caps.has_synchronization2_core {
			Some(ash::khr::synchronization2::Device::new(&instance, &device))
		} else {
			None
		};
		let buffer_device_address_khr = if caps.has_buffer_device_address_khr && !caps.has_buffer_device_address_core {
			Some(ash::khr::buffer_device_address::Device::new(&instance, &device))
		} else {
			None
		};

		let debug_utils_device = if debug_utils_loader.is_some() {
			Some(ash::ext::debug_utils::Device::new(&instance, &device))
		} else {
			None
		};

		let compat = Arc::new(DeviceCompat {
			caps,
			dynamic_rendering_khr,
			synchronization2_khr,
			buffer_device_address_khr,
			debug_utils_device,
			render_pass_cache: RenderPassCache::new(),
		});

		let allocator_desc = AllocatorCreateDesc {
			instance: instance.clone(),
			device: device.clone(),
			physical_device,
			debug_settings: Default::default(),
			buffer_device_address: caps.has_buffer_device_address_core || caps.has_buffer_device_address_khr,
			allocation_sizes: Default::default(),
		};

		let allocator =
			GpuAllocator::new(&allocator_desc).map_err(|e| RhiError::InitializationFailed(format!("Failed to create GPU allocator: {e}")))?;

		let dev_name = unsafe { std::ffi::CStr::from_ptr(props.device_name.as_ptr()) }.to_string_lossy();
		let pdt = match props.device_type {
			PhysicalDeviceType::INTEGRATED_GPU => "integrated",
			PhysicalDeviceType::DISCRETE_GPU => "discrete",
			PhysicalDeviceType::CPU => "cpu",
			PhysicalDeviceType::VIRTUAL_GPU => "virtual",
			_ => "other",
		};
		let vk_major = vk::api_version_major(caps.api_version);
		let vk_minor = vk::api_version_minor(caps.api_version);
		mochi_log!(
			"Device initialized: {dev_name} ({pdt}, Vulkan {vk_major}.{vk_minor}, dynamic_rendering={}, sync2={})",
			caps.use_dynamic_rendering(),
			caps.use_synchronization2()
		);

		const MAX_BINDLESS_TEXTURES: u32 = 4096;

		let binding = vk::DescriptorSetLayoutBinding::default()
			.binding(0)
			.descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
			.descriptor_count(MAX_BINDLESS_TEXTURES)
			.stage_flags(vk::ShaderStageFlags::ALL);

		let binding_flags = [vk::DescriptorBindingFlags::PARTIALLY_BOUND | vk::DescriptorBindingFlags::UPDATE_AFTER_BIND];

		let mut binding_flags_info = vk::DescriptorSetLayoutBindingFlagsCreateInfo::default().binding_flags(&binding_flags);

		let bindings = [binding];
		let layout_info = vk::DescriptorSetLayoutCreateInfo::default()
			.flags(vk::DescriptorSetLayoutCreateFlags::UPDATE_AFTER_BIND_POOL)
			.bindings(&bindings)
			.push_next(&mut binding_flags_info);

		let bindless_layout = unsafe {
			device
				.create_descriptor_set_layout(&layout_info, None)
				.map_err(|e| RhiError::InitializationFailed(format!("Failed to create bindless set layout: {e}")))?
		};

		let pool_size = [vk::DescriptorPoolSize::default()
			.ty(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
			.descriptor_count(MAX_BINDLESS_TEXTURES)];

		let pool_info = vk::DescriptorPoolCreateInfo::default()
			.flags(vk::DescriptorPoolCreateFlags::UPDATE_AFTER_BIND)
			.max_sets(1)
			.pool_sizes(&pool_size);

		let bindless_pool = unsafe {
			device
				.create_descriptor_pool(&pool_info, None)
				.map_err(|e| RhiError::InitializationFailed(format!("Failed to create bindless pool: {e}")))?
		};

		let set_layouts = [bindless_layout];
		let alloc_info = vk::DescriptorSetAllocateInfo::default()
			.descriptor_pool(bindless_pool)
			.set_layouts(&set_layouts);

		let bindless_sets = unsafe {
			device
				.allocate_descriptor_sets(&alloc_info)
				.map_err(|e| RhiError::InitializationFailed(format!("Failed to allocate bindless descriptor set: {e}")))?
		};

		let bindless_heap = VkBindlessHeap {
			layout: bindless_layout,
			pool: bindless_pool,
			set: bindless_sets[0],
			next_id: Mutex::new(0),
		};

		let main_q = Queue::new(queue_family);
		let mut graphic_q = QueueGroup::new();
		graphic_q.add_primary(Queue::new(queue_family));
		let compute_q = QueueGroup::new();
		let transfer_q = QueueGroup::new();

		let inner = DeviceInner {
			entry,
			instance: Some(instance),
			physical_device,
			device: Some(device),
			queue,
			queue_family,
			main_q,
			graphic_q,
			compute_q,
			transfer_q,
			allocator: Some(Arc::new(Mutex::new(allocator))),
			surface_loader: Some(surface_loader),
			debug_utils_loader,
			debug_messenger,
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

	pub fn write_texture_descriptor(&self, view: &VkView2, sampler: &VkSampler2) -> u32 {
		self.write_raw_texture_descriptor(view.handle(), sampler.handle())
	}

	pub fn update_texture_descriptor(&self, id: u32, view: &VkView2, sampler: &VkSampler2) {
		self.update_raw_texture_descriptor(id, view.handle(), sampler.handle());
	}

	pub fn write_raw_texture_descriptor(&self, view: vk::ImageView, sampler: vk::Sampler) -> u32 {
		if let Some(heap) = &self.inner.bindless_heap {
			let mut lock = heap.next_id.lock().unwrap();
			let id = *lock;
			*lock += 1;
			drop(lock);
			self.update_raw_texture_descriptor(id, view, sampler);
			id
		} else {
			0
		}
	}

	pub fn update_raw_texture_descriptor(&self, id: u32, view: vk::ImageView, sampler: vk::Sampler) {
		if let Some(heap) = &self.inner.bindless_heap {
			let image_info = [vk::DescriptorImageInfo::default()
				.sampler(sampler)
				.image_view(view)
				.image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];

			let write = [vk::WriteDescriptorSet::default()
				.dst_set(heap.set)
				.dst_binding(0)
				.dst_array_element(id)
				.descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
				.image_info(&image_info)];

			unsafe {
				self.inner.device().update_descriptor_sets(&write, &[]);
			}
		}
	}
}

impl Device for VkDevice {
	fn wait_idle(&self) {
		unsafe {
			let _ = self.inner.device().device_wait_idle();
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


	fn init_descriptor_heap(&self, _alloc: &dyn Allocator) {}
	fn fini_descriptor_heap(&self) {}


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

	fn write_texture_descriptor(&self, view: &dyn View2, sampler: &dyn Sampler2) -> u32 {
		let vk_view = view.as_any().downcast_ref::<VkView2>().expect("Invalid View2 backend type");
		let vk_sampler = sampler
			.as_any()
			.downcast_ref::<VkSampler2>()
			.expect("Invalid Sampler2 backend type");
		VkDevice::write_texture_descriptor(self, vk_view, vk_sampler)
	}

	fn update_texture_descriptor(&self, id: u32, view: &dyn View2, sampler: &dyn Sampler2) {
		let vk_view = view.as_any().downcast_ref::<VkView2>().expect("Invalid View2 backend type");
		let vk_sampler = sampler
			.as_any()
			.downcast_ref::<VkSampler2>()
			.expect("Invalid Sampler2 backend type");
		VkDevice::update_texture_descriptor(self, id, vk_view, vk_sampler);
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

	fn new(&self, app_name: &str, major: u16, minor: u16, patch: u16, options: mochi_rhi::DeviceOptions) -> RhiResult<Box<dyn Device>> {
		VkDevice::new_with_options(app_name, major, minor, patch, 0, options.validation).map(|it| -> Box<dyn Device> { Box::new(it) })
	}
}
