// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::ffi::CStr;
use std::sync::Arc;
use ash::vk;

use mochi_except::mochi_warn;
use mochi_rhi::{RhiError, RhiResult};

use crate::RenderPassCache;
use super::physical::PhysicalSelection;


#[derive(Debug, Clone, Copy)]
pub(crate) struct DeviceCapabilities {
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
	pub(crate) fn use_dynamic_rendering(&self) -> bool {
		self.has_dynamic_rendering_core || self.has_dynamic_rendering_khr
	}

	pub(crate) fn use_synchronization2(&self) -> bool {
		self.has_synchronization2_core || self.has_synchronization2_khr
	}
}

pub(crate) struct DeviceCompat {
	pub caps: DeviceCapabilities,
	pub dynamic_rendering_khr: Option<ash::khr::dynamic_rendering::Device>,
	pub synchronization2_khr: Option<ash::khr::synchronization2::Device>,
	pub buffer_device_address_khr: Option<ash::khr::buffer_device_address::Device>,
	pub debug_utils_device: Option<ash::ext::debug_utils::Device>,
	pub render_pass_cache: RenderPassCache,
	/// Every pipeline is created through this cache; destroyed with the device.
	pub pipeline_cache: vk::PipelineCache,
	pub pipeline_cache_header: PipelineCacheHeader,
}

/// The fields a `VkPipelineCache` blob header must match on this device (Vulkan spec, "Pipeline Cache").
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct PipelineCacheHeader {
	pub vendor_id: u32,
	pub device_id: u32,
	pub driver_version: u32,
	pub uuid: [u8; vk::UUID_SIZE],
}

impl PipelineCacheHeader {
	pub(crate) fn key(&self) -> String {
		let uuid: String = self.uuid.iter().map(|b| format!("{b:02x}")).collect();
		format!("vulkan-{:04x}-{:04x}-{:08x}-{uuid}", self.vendor_id, self.device_id, self.driver_version)
	}

	/// Whether `data` starts with a version-one header written by this device's driver.
	pub(crate) fn accepts(&self, data: &[u8]) -> bool {
		let word = |i: usize| data.get(i * 4..i * 4 + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
		let header_len = word(0).unwrap_or(0) as usize;
		header_len >= 16 + vk::UUID_SIZE
			&& data.len() >= header_len
			&& word(1) == Some(vk::PipelineCacheHeaderVersion::ONE.as_raw() as u32)
			&& word(2) == Some(self.vendor_id)
			&& word(3) == Some(self.device_id)
			&& data[16..16 + vk::UUID_SIZE] == self.uuid
	}
}


/// The names in `features` that the device does not have. `MOCHI_TEST_VK_MISSING=<name,...>` acts as if it had not those.
fn missing_features(features: &[(&'static str, bool)]) -> Vec<&'static str> {
	let hidden = if cfg!(feature = "dev_hooks") { std::env::var("MOCHI_TEST_VK_MISSING").unwrap_or_default() } else { String::new() };
	features
		.iter()
		.filter(|(name, supported)| !supported || hidden.split(',').any(|h| h.trim() == *name))
		.map(|(name, _)| *name)
		.collect()
}


pub(crate) fn create_logical_device(
	instance: &ash::Instance,
	instance_api_version: u32,
	sel: &PhysicalSelection,
	has_debug_utils: bool,
) -> RhiResult<(ash::Device, vk::Queue, Arc<DeviceCompat>)> {
	let physical_device = sel.physical_device;
	let device_api_version = sel.properties.api_version.min(instance_api_version);
	let force_legacy = cfg!(feature = "dev_hooks") && std::env::var("MOCHI_FORCE_VK11_FALLBACK").ok().as_deref() == Some("1");

	let supported_dev_exts = unsafe { instance.enumerate_device_extension_properties(physical_device).unwrap_or_default() };
	let has_ext = |target: &CStr| {
		supported_dev_exts.iter().any(|ext| {
			let name = unsafe { CStr::from_ptr(ext.extension_name.as_ptr()) };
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

	// Query supported features
	let mut sup_f12 = vk::PhysicalDeviceVulkan12Features::default();
	let mut sup_f13 = vk::PhysicalDeviceVulkan13Features::default();
	let mut sup_dyn_khr = vk::PhysicalDeviceDynamicRenderingFeaturesKHR::default();
	let mut sup_sync2_khr = vk::PhysicalDeviceSynchronization2FeaturesKHR::default();
	let mut sup_bda_khr = vk::PhysicalDeviceBufferDeviceAddressFeaturesKHR::default();
	let mut sup_di_ext = vk::PhysicalDeviceDescriptorIndexingFeaturesEXT::default();
	let mut sup_sbl_ext = vk::PhysicalDeviceScalarBlockLayoutFeaturesEXT::default();

	let sup_f10 = {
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
		sup_f2.features
	};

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
		timestamp_period_ns: sel.properties.limits.timestamp_period,
	};

	let mut features12 = vk::PhysicalDeviceVulkan12Features::default();
	let mut features13 = vk::PhysicalDeviceVulkan13Features::default();
	let mut features_dyn_khr = vk::PhysicalDeviceDynamicRenderingFeaturesKHR::default();
	let mut features_sync2_khr = vk::PhysicalDeviceSynchronization2FeaturesKHR::default();
	let mut features_bda_khr = vk::PhysicalDeviceBufferDeviceAddressFeaturesKHR::default();
	let mut features_di_ext = vk::PhysicalDeviceDescriptorIndexingFeaturesEXT::default();
	let mut features_sbl_ext = vk::PhysicalDeviceScalarBlockLayoutFeaturesEXT::default();

	// Negotiate 1.2 core vs KHR/EXT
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
			.descriptor_binding_storage_image_update_after_bind(sup_f12.descriptor_binding_storage_image_update_after_bind == vk::TRUE)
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
				.descriptor_binding_storage_image_update_after_bind(sup_di_ext.descriptor_binding_storage_image_update_after_bind == vk::TRUE)
				.runtime_descriptor_array(sup_di_ext.runtime_descriptor_array == vk::TRUE);
		}
		if has_sbl_ext && sup_sbl_ext.scalar_block_layout == vk::TRUE {
			caps.has_scalar_block_layout = true;
			enabled_dev_extensions.push(ash::ext::scalar_block_layout::NAME.as_ptr());
			features_sbl_ext = features_sbl_ext.scalar_block_layout(true);
		}
	}

	// Negotiate 1.3 core vs KHR
	if device_api_version >= vk::API_VERSION_1_3 && !force_legacy {
		caps.has_dynamic_rendering_core = sup_f13.dynamic_rendering == vk::TRUE;
		caps.has_synchronization2_core = sup_f13.synchronization2 == vk::TRUE;
		features13 = features13
			.dynamic_rendering(caps.has_dynamic_rendering_core)
			.synchronization2(caps.has_synchronization2_core)
			// glslc's Vulkan 1.3 target compiles `discard` to OpDemoteToHelperInvocation.
			.shader_demote_to_helper_invocation(sup_f13.shader_demote_to_helper_invocation == vk::TRUE);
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

	let on = |feature: vk::Bool32| feature == vk::TRUE;
	let core12 = device_api_version >= vk::API_VERSION_1_2;
	let (non_uniform, partially_bound, sampled_after_bind, storage_after_bind, runtime_array) = if core12 {
		(
			sup_f12.shader_sampled_image_array_non_uniform_indexing,
			sup_f12.descriptor_binding_partially_bound,
			sup_f12.descriptor_binding_sampled_image_update_after_bind,
			sup_f12.descriptor_binding_storage_image_update_after_bind,
			sup_f12.runtime_descriptor_array,
		)
	} else {
		(
			sup_di_ext.shader_sampled_image_array_non_uniform_indexing,
			sup_di_ext.descriptor_binding_partially_bound,
			sup_di_ext.descriptor_binding_sampled_image_update_after_bind,
			sup_di_ext.descriptor_binding_storage_image_update_after_bind,
			sup_di_ext.runtime_descriptor_array,
		)
	};
	let gpu = format!(
		"{} (Vulkan {}.{})",
		unsafe { CStr::from_ptr(sel.properties.device_name.as_ptr()) }.to_string_lossy(),
		vk::api_version_major(device_api_version),
		vk::api_version_minor(device_api_version)
	);
	// What the engine shaders and the bindless heap are built on.
	let missing = missing_features(&[
		("bufferDeviceAddress", caps.has_buffer_device_address_core || caps.has_buffer_device_address_khr),
		("scalarBlockLayout", caps.has_scalar_block_layout),
		("runtimeDescriptorArray", on(runtime_array)),
		("shaderSampledImageArrayNonUniformIndexing", on(non_uniform)),
		("descriptorBindingPartiallyBound", on(partially_bound)),
		("descriptorBindingSampledImageUpdateAfterBind", on(sampled_after_bind)),
		("descriptorBindingStorageImageUpdateAfterBind", on(storage_after_bind)),
	]);
	if !missing.is_empty() {
		return Err(RhiError::Unsupported(format!("{gpu} does not have the Vulkan features that Mochi needs: {}", missing.join(", "))));
	}
	let missing = missing_features(&[
		("dynamicRendering", caps.use_dynamic_rendering()),
		("synchronization2", caps.use_synchronization2()),
		("samplerAnisotropy", caps.has_sampler_anisotropy),
		("depthClamp", caps.has_depth_clamp),
	]);
	if !missing.is_empty() {
		mochi_warn!("{gpu} does not have these Vulkan features, Mochi works around them: {}", missing.join(", "));
	}
	// The shader compilers of phones crash on it instead of reporting an error.
	if cfg!(target_os = "android") && device_api_version < vk::API_VERSION_1_3 {
		return Err(RhiError::Unsupported(format!("{gpu} is older than Vulkan 1.3, which the engine shaders need (SPIR-V 1.6)")));
	}
	if device_api_version < vk::API_VERSION_1_3 {
		mochi_warn!("{gpu} is older than Vulkan 1.3, its driver may reject the engine shaders (SPIR-V 1.6)");
	}

	let features10 = vk::PhysicalDeviceFeatures::default()
		.sampler_anisotropy(caps.has_sampler_anisotropy)
		.shader_int64(caps.has_shader_int64)
		.depth_clamp(caps.has_depth_clamp)
		.shader_storage_image_array_dynamic_indexing(sup_f10.shader_storage_image_array_dynamic_indexing == vk::TRUE)
		.texture_compression_bc(sup_f10.texture_compression_bc == vk::TRUE)
		.texture_compression_astc_ldr(sup_f10.texture_compression_astc_ldr == vk::TRUE);

	let queue_priorities = [1.0f32];
	let queue_create_infos = [vk::DeviceQueueCreateInfo::default()
		.queue_family_index(sel.queue_family)
		.queue_priorities(&queue_priorities)];

	let mut create_info = vk::DeviceCreateInfo::default()
		.queue_create_infos(&queue_create_infos)
		.enabled_extension_names(&enabled_dev_extensions)
		.enabled_features(&features10);

	if device_api_version >= vk::API_VERSION_1_3 {
		create_info = create_info.push_next(&mut features12).push_next(&mut features13);
	} else if device_api_version >= vk::API_VERSION_1_2 {
		create_info = create_info.push_next(&mut features12);
		if caps.has_dynamic_rendering_khr {
			create_info = create_info.push_next(&mut features_dyn_khr);
		}
		if caps.has_synchronization2_khr {
			create_info = create_info.push_next(&mut features_sync2_khr);
		}
	} else {
		if caps.has_buffer_device_address_khr {
			create_info = create_info.push_next(&mut features_bda_khr);
		}
		if caps.has_descriptor_indexing {
			create_info = create_info.push_next(&mut features_di_ext);
		}
		if caps.has_scalar_block_layout {
			create_info = create_info.push_next(&mut features_sbl_ext);
		}
		if caps.has_dynamic_rendering_khr {
			create_info = create_info.push_next(&mut features_dyn_khr);
		}
		if caps.has_synchronization2_khr {
			create_info = create_info.push_next(&mut features_sync2_khr);
		}
	}

	let device = unsafe {
		instance
			.create_device(physical_device, &create_info, None)
			.map_err(|e| RhiError::InitializationFailed(format!("Failed to create Vulkan logical device: {e}")))?
	};
	let queue = unsafe { device.get_device_queue(sel.queue_family, 0) };

	let dynamic_rendering_khr = (caps.has_dynamic_rendering_khr && !caps.has_dynamic_rendering_core)
		.then(|| ash::khr::dynamic_rendering::Device::new(instance, &device));
	let synchronization2_khr =
		(caps.has_synchronization2_khr && !caps.has_synchronization2_core).then(|| ash::khr::synchronization2::Device::new(instance, &device));
	let buffer_device_address_khr = (caps.has_buffer_device_address_khr && !caps.has_buffer_device_address_core)
		.then(|| ash::khr::buffer_device_address::Device::new(instance, &device));
	let debug_utils_device = has_debug_utils.then(|| ash::ext::debug_utils::Device::new(instance, &device));

	let pipeline_cache = unsafe {
		device
			.create_pipeline_cache(&vk::PipelineCacheCreateInfo::default(), None)
			.map_err(|e| RhiError::InitializationFailed(format!("Failed to create the pipeline cache: {e}")))?
	};
	let pipeline_cache_header = PipelineCacheHeader {
		vendor_id: sel.properties.vendor_id,
		device_id: sel.properties.device_id,
		driver_version: sel.properties.driver_version,
		uuid: sel.properties.pipeline_cache_uuid,
	};

	let compat = Arc::new(DeviceCompat {
		caps,
		dynamic_rendering_khr,
		synchronization2_khr,
		buffer_device_address_khr,
		debug_utils_device,
		render_pass_cache: RenderPassCache::new(),
		pipeline_cache,
		pipeline_cache_header,
	});

	Ok((device, queue, compat))
}
