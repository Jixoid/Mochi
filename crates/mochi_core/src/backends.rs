// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use mochi_rhi::DeviceBuilder as RhiDeviceBuilder;
use mochi_phi::PhiBackend as PhiDeviceBuilder;
use mochi_ahi::DeviceBuilder as AhiDeviceBuilder;
use mochi_except::{mochi_panic, mochi_warn};


pub struct BackendInfo<T: ?Sized> {
	pub id: &'static str,
	pub builder: Box<T>,
}


pub fn available_rhi_backends() -> Vec<BackendInfo<dyn RhiDeviceBuilder>> {
	vec![
		#[cfg(feature = "rhi_vulkan")]
		BackendInfo {
			id: "vulkan",
			builder: Box::new(mochi_rhi_vulkan::VkDeviceBuilder {}),
		},
		#[cfg(all(target_os = "windows", feature = "rhi_directx"))]
		BackendInfo {
			id: "directx",
			builder: Box::new(mochi_rhi_directx::DxDeviceBuilder {}),
		},
	]
}

pub fn available_phi_backends() -> Vec<BackendInfo<dyn PhiDeviceBuilder>> {
	vec![
		#[cfg(feature = "phi_baryon")]
		BackendInfo {
			id: "baryon",
			builder: Box::new(mochi_phi_baryon::BaryonBackend {}),
		},
		#[cfg(feature = "phi_jolt")]
		BackendInfo {
			id: "jolt",
			builder: Box::new(mochi_phi_jolt::JoltBackend {}),
		},
		#[cfg(feature = "phi_physx")]
		BackendInfo {
			id: "physx",
			builder: Box::new(mochi_phi_physx::PhysXBackend {}),
		},
		#[cfg(feature = "phi_dummy")]
		BackendInfo {
			id: "dummy",
			builder: Box::new(mochi_phi_dummy::DummyBackend {}),
		},
	]
}

pub fn available_ahi_backends() -> Vec<BackendInfo<dyn AhiDeviceBuilder>> {
	vec![
		#[cfg(feature = "ahi_cpal")]
		BackendInfo {
			id: "cpal",
			builder: Box::new(mochi_ahi_cpal::CpalDeviceBuilder {}),
		},
	]
}


pub fn resolve_rhi_info(requested: Option<&str>) -> Option<BackendInfo<dyn RhiDeviceBuilder>> {
	let list = available_rhi_backends();
	if let Some(req) = requested {
		let norm = req.trim().to_ascii_lowercase();
		if let Some(found) = list.into_iter().find(|b| b.id == norm) {
			return Some(found);
		}
	}
	None
}

pub fn resolve_phi_info(requested: Option<&str>) -> Option<BackendInfo<dyn PhiDeviceBuilder>> {
	let list = available_phi_backends();
	if let Some(req) = requested {
		let norm = req.trim().to_ascii_lowercase();
		if let Some(found) = list.into_iter().find(|b| b.id == norm) {
			return Some(found);
		}
	}
	None
}

pub fn resolve_ahi_info(requested: Option<&str>) -> Option<BackendInfo<dyn AhiDeviceBuilder>> {
	let list = available_ahi_backends();
	if let Some(req) = requested {
		let norm = req.trim().to_ascii_lowercase();
		if let Some(found) = list.into_iter().find(|b| b.id == norm) {
			return Some(found);
		}
	}
	None
}


pub fn select_rhi_builder(requested: Option<&str>) -> BackendInfo<dyn RhiDeviceBuilder> {
	let list = available_rhi_backends();

	if list.is_empty() {
		mochi_panic!("No RHI backend could be found in the build");
	}

	if let Some(backend) = resolve_rhi_info(requested) {
		return backend;
	}

	if let Some(requested) = requested {
		mochi_warn!("RHI: \"{requested}\" backend is not found, falling back to default");
	}

	available_rhi_backends().into_iter().next().unwrap()
}

pub fn select_phi_builder(requested: Option<&str>) -> BackendInfo<dyn PhiDeviceBuilder> {
	let list = available_phi_backends();

	if list.is_empty() {
		mochi_panic!("No PHI backend could be found in the build");
	}

	if let Some(backend) = resolve_phi_info(requested) {
		return backend;
	}

	if let Some(requested) = requested {
		mochi_warn!("PHI: \"{requested}\" backend is not found, falling back to default");
	}

	available_phi_backends().into_iter().next().unwrap()
}

pub fn select_ahi_builder(requested: Option<&str>) -> BackendInfo<dyn AhiDeviceBuilder> {
	let list = available_ahi_backends();

	if list.is_empty() {
		mochi_panic!("No AHI backend could be found in the build");
	}

	if let Some(backend) = resolve_ahi_info(requested) {
		return backend;
	}

	if let Some(requested) = requested {
		mochi_warn!("AHI: \"{requested}\" backend is not found, falling back to default");
	}

	available_ahi_backends().into_iter().next().unwrap()
}
