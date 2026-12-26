// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın

//! The Vulkan driver for Adreno GPUs that Studio and, with `export.android.adreno_driver`, a game bring along.


use std::ffi::{CStr, c_char, c_int, c_void};
use std::sync::OnceLock;

use ash::vk;


unsafe extern "C" {
	fn dlopen(file: *const c_char, mode: c_int) -> *mut c_void;
	fn dlsym(library: *mut c_void, name: *const c_char) -> *mut c_void;
}

const RTLD_NOW: c_int = 2;

/// The driver in this package, if it is made for the GPU of the device and works there. Every device of the process that
/// shares images with the engine has to use it too.
pub fn bundled_driver() -> Option<vk::PFN_vkGetInstanceProcAddr> {
	static DRIVER: OnceLock<Option<vk::PFN_vkGetInstanceProcAddr>> = OnceLock::new();
	*DRIVER.get_or_init(open_bundled)
}

fn open_bundled() -> Option<vk::PFN_vkGetInstanceProcAddr> {
	let library = unsafe { dlopen(c"libmochi_vulkan.so".as_ptr(), RTLD_NOW) };
	if library.is_null() {
		return None;
	}
	let system = unsafe { ash::Entry::load() }.ok()?;
	if !gpus(&system).iter().any(|gpu| is_supported(gpu)) {
		return None;
	}
	let open = unsafe { dlsym(library, c"mochi_open_vulkan".as_ptr()) };
	if open.is_null() {
		return None;
	}
	let open: extern "C" fn() -> Option<vk::PFN_vkGetInstanceProcAddr> = unsafe { std::mem::transmute(open) };
	let get_instance_proc_addr = open()?;
	let entry = unsafe { ash::Entry::from_static_fn(ash::StaticFn { get_instance_proc_addr }) };
	let found = gpus(&entry);
	match found.first() {
		Some(gpu) => mochi_except::mochi_log!("Vulkan: the driver of this package runs {gpu}"),
		None => mochi_except::mochi_warn!("Vulkan: the driver of this package does not work here, the one of the system is used"),
	}
	(!found.is_empty()).then_some(get_instance_proc_addr)
}

/// The names of the GPUs that `entry` offers.
fn gpus(entry: &ash::Entry) -> Vec<String> {
	let app = vk::ApplicationInfo::default().api_version(vk::API_VERSION_1_1);
	let info = vk::InstanceCreateInfo::default().application_info(&app);
	unsafe {
		let Ok(instance) = entry.create_instance(&info, None) else {
			return vec![];
		};
		let name = |gpu| {
			let name = instance.get_physical_device_properties(gpu).device_name;
			CStr::from_ptr(name.as_ptr()).to_string_lossy().into_owned()
		};
		let names = instance.enumerate_physical_devices().unwrap_or_default().into_iter().map(name).collect();
		instance.destroy_instance(None);
		names
	}
}

/// Turnip is mature for Adreno 6xx and 7xx, while newer ones are better off with their own driver.
fn is_supported(gpu: &str) -> bool {
	let model = gpu.split(|c: char| !c.is_ascii_digit()).find(|part| !part.is_empty());
	gpu.contains("Adreno") && model.and_then(|model| model.parse().ok()).is_some_and(|model: u32| (600..800).contains(&model))
}
