// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use ash::vk::{self, PhysicalDeviceType};
use mochi_rhi::{RhiError, RhiResult};


pub(crate) struct PhysicalSelection {
	pub physical_device: vk::PhysicalDevice,
	pub queue_family: u32,
	pub properties: vk::PhysicalDeviceProperties,
}


fn score_device_type(device_type: PhysicalDeviceType) -> u32 {
	match device_type {
		PhysicalDeviceType::DISCRETE_GPU => 1000,
		PhysicalDeviceType::INTEGRATED_GPU => 500,
		PhysicalDeviceType::VIRTUAL_GPU => 200,
		PhysicalDeviceType::CPU => 50,
		_ => 10,
	}
}


fn find_graphics_compute_family(instance: &ash::Instance, phys: vk::PhysicalDevice) -> Option<u32> {
	let q_props = unsafe { instance.get_physical_device_queue_family_properties(phys) };
	q_props
		.iter()
		.enumerate()
		.find(|(_, q)| q.queue_flags.contains(vk::QueueFlags::GRAPHICS | vk::QueueFlags::COMPUTE))
		.map(|(idx, _)| idx as u32)
}


pub(crate) fn pick_physical_device(instance: &ash::Instance) -> RhiResult<PhysicalSelection> {
	let physical_devices = unsafe {
		instance
			.enumerate_physical_devices()
			.map_err(|e| RhiError::InitializationFailed(format!("{e}")))?
	};

	let mut best: Option<(u32, PhysicalSelection)> = None;

	for phys in physical_devices {
		let Some(queue_family) = find_graphics_compute_family(instance, phys) else {
			continue;
		};
		let properties = unsafe { instance.get_physical_device_properties(phys) };
		let score = score_device_type(properties.device_type);

		if best.as_ref().is_none_or(|(best_score, _)| score > *best_score) {
			best = Some((
				score,
				PhysicalSelection {
					physical_device: phys,
					queue_family,
					properties,
				},
			));
		}
	}

	best
		.map(|(_, sel)| sel)
		.ok_or_else(|| RhiError::InitializationFailed("No suitable Vulkan physical device found".into()))
}


pub(crate) fn device_type_label(device_type: PhysicalDeviceType) -> &'static str {
	match device_type {
		PhysicalDeviceType::INTEGRATED_GPU => "integrated",
		PhysicalDeviceType::DISCRETE_GPU => "discrete",
		PhysicalDeviceType::CPU => "cpu",
		PhysicalDeviceType::VIRTUAL_GPU => "virtual",
		_ => "other",
	}
}
