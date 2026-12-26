// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::ffi::{CStr, CString};
use ash::vk;

use mochi_except::*;
use mochi_rhi::{RhiError, RhiResult};


pub(crate) struct InstanceBundle {
	pub entry: ash::Entry,
	pub instance: ash::Instance,
	pub api_version: u32,
	pub surface_loader: ash::khr::surface::Instance,
	pub debug_utils_loader: Option<ash::ext::debug_utils::Instance>,
	pub debug_messenger: Option<vk::DebugUtilsMessengerEXT>,
}


fn platform_surface_extensions() -> Vec<&'static CStr> {
	let mut exts = vec![ash::khr::surface::NAME];

	#[cfg(all(unix, not(target_os = "android"), not(target_os = "macos")))]
	{
		exts.push(ash::khr::wayland_surface::NAME);
		exts.push(ash::khr::xlib_surface::NAME);
		exts.push(ash::khr::xcb_surface::NAME);
	}

	#[cfg(windows)]
	{
		exts.push(ash::khr::win32_surface::NAME);
	}

	#[cfg(target_os = "android")]
	{
		exts.push(ash::khr::android_surface::NAME);
	}

	exts
}


unsafe extern "system" fn vulkan_debug_callback(
	message_severity: vk::DebugUtilsMessageSeverityFlagsEXT,
	message_types: vk::DebugUtilsMessageTypeFlagsEXT,
	p_callback_data: *const vk::DebugUtilsMessengerCallbackDataEXT,
	_p_user_data: *mut std::ffi::c_void,
) -> vk::Bool32 {
	let message = if !p_callback_data.is_null() && unsafe { !(*p_callback_data).p_message.is_null() } {
		unsafe { CStr::from_ptr((*p_callback_data).p_message) }.to_string_lossy()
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


fn load_vulkan() -> RhiResult<ash::Entry> {
	#[cfg(target_os = "android")]
	if let Some(get_instance_proc_addr) = super::bundled_driver() {
		return Ok(unsafe { ash::Entry::from_static_fn(ash::StaticFn { get_instance_proc_addr }) });
	}
	unsafe { ash::Entry::load() }.map_err(|e| RhiError::InitializationFailed(format!("{e}")))
}

pub(crate) fn create_instance(app_name: &str, major: u16, minor: u16, patch: u16, validation: bool) -> RhiResult<InstanceBundle> {
	let entry = load_vulkan()?;

	let api_version = unsafe { entry.try_enumerate_instance_version() }
		.map_err(|e| RhiError::InitializationFailed(format!("{e}")))?
		.unwrap_or(vk::API_VERSION_1_1)
		.clamp(vk::API_VERSION_1_1, vk::API_VERSION_1_3);

	let app_cname = CString::new(app_name).map_err(|e| RhiError::InitializationFailed(e.to_string()))?;
	let app_info = vk::ApplicationInfo::default()
		.application_name(&app_cname)
		.application_version(vk::make_api_version(0, major as u32, minor as u32, patch as u32))
		.engine_name(c"Mochi")
		.engine_version(vk::make_api_version(
			0,
			env!("CARGO_PKG_VERSION_MAJOR").parse().unwrap_or(0),
			env!("CARGO_PKG_VERSION_MINOR").parse().unwrap_or(0),
			env!("CARGO_PKG_VERSION_PATCH").parse().unwrap_or(0),
		))
		.api_version(api_version);

	let supported_exts = unsafe { entry.enumerate_instance_extension_properties(None).unwrap_or_default() };
	let has_inst_ext = |target: &CStr| {
		supported_exts.iter().any(|ext| {
			let name = unsafe { CStr::from_ptr(ext.extension_name.as_ptr()) };
			name == target
		})
	};

	let mut enabled_exts: Vec<*const std::ffi::c_char> = platform_surface_extensions()
		.into_iter()
		.filter(|ext| has_inst_ext(ext))
		.map(|ext| ext.as_ptr())
		.collect();

	let available_layers = unsafe { entry.enumerate_instance_layer_properties().unwrap_or_default() };
	let khronos_validation = c"VK_LAYER_KHRONOS_validation";
	let has_validation_layer = available_layers.iter().any(|layer| {
		let name = unsafe { CStr::from_ptr(layer.layer_name.as_ptr()) };
		name == khronos_validation
	});

	let mut enabled_layers = Vec::new();
	let mut debug_enabled = false;

	if validation {
		if has_validation_layer {
			enabled_layers.push(khronos_validation.as_ptr());
			mochi_log!("Vulkan validation layer enabled (VK_LAYER_KHRONOS_validation)");

			if has_inst_ext(ash::ext::debug_utils::NAME) {
				let ptr = ash::ext::debug_utils::NAME.as_ptr();
				if !enabled_exts.contains(&ptr) {
					enabled_exts.push(ptr);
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

	let mut create_info = vk::InstanceCreateInfo::default()
		.application_info(&app_info)
		.enabled_extension_names(&enabled_exts)
		.enabled_layer_names(&enabled_layers);

	if debug_enabled {
		create_info = create_info.push_next(&mut debug_info);
	}

	let instance = unsafe {
		entry
			.create_instance(&create_info, None)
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

	Ok(InstanceBundle {
		entry,
		instance,
		api_version,
		surface_loader,
		debug_utils_loader,
		debug_messenger,
	})
}
