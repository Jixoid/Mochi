/*
	This file is part of QAOS

	This file is licensed under the GNU General Public License version 3 (GPL3).

	You should have received a copy of the GNU General Public License
	along with QAOS. If not, see <https://www.gnu.org/licenses/>.

	Copyright (c) 2025-2026 by Kadir Aydın.
*/


use mochi_ahi::DeviceBuilder as AhiDeviceBuilder;
use mochi_ahi_cpal::CpalDeviceBuilder;
use mochi_except::mochi_warn;
use mochi_phi::PhiBackend;
use mochi_phi_baryon::BaryonBackend;
use mochi_rhi::DeviceBuilder as RhiDeviceBuilder;
use mochi_rhi_vk::VkDeviceBuilder;


#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BackendInfo {
	pub id: &'static str,
	pub display_name: String,
	pub crate_name: &'static str,
}

impl BackendInfo {
	pub fn label(&self) -> String {
		format!("{} ({})", self.display_name, self.crate_name)
	}
}


pub fn available_rhi_backends() -> Vec<BackendInfo> {
	vec![BackendInfo {
		id: "vulkan",
		display_name: VkDeviceBuilder {}.name().to_string(),
		crate_name: "mochi_rhi_vk",
	}]
}

pub fn available_phi_backends() -> Vec<BackendInfo> {
	vec![BackendInfo {
		id: "baryon",
		display_name: BaryonBackend.name().to_string(),
		crate_name: "mochi_phi_baryon",
	}]
}

pub fn available_ahi_backends() -> Vec<BackendInfo> {
	vec![BackendInfo {
		id: "cpal",
		display_name: CpalDeviceBuilder {}.name().to_string(),
		crate_name: "mochi_ahi_cpal",
	}]
}


pub fn resolve_rhi_info(requested: Option<&str>) -> BackendInfo {
	let list = available_rhi_backends();
	if let Some(req) = requested {
		let norm = req.trim().to_ascii_lowercase();
		if let Some(found) = list
			.iter()
			.find(|b| b.id == norm || (b.id == "vulkan" && norm == "vk"))
		{
			return found.clone();
		}
	}
	list.into_iter().next().expect("at least one RHI backend must be compiled")
}

pub fn resolve_phi_info(requested: Option<&str>) -> BackendInfo {
	let list = available_phi_backends();
	if let Some(req) = requested {
		let norm = req.trim().to_ascii_lowercase();
		if let Some(found) = list.iter().find(|b| b.id == norm) {
			return found.clone();
		}
	}
	list.into_iter().next().expect("at least one PHI backend must be compiled")
}

pub fn resolve_ahi_info(requested: Option<&str>) -> BackendInfo {
	let list = available_ahi_backends();
	if let Some(req) = requested {
		let norm = req.trim().to_ascii_lowercase();
		if let Some(found) = list.iter().find(|b| b.id == norm) {
			return found.clone();
		}
	}
	list.into_iter().next().expect("at least one AHI backend must be compiled")
}


pub(crate) fn select_rhi_builder(requested: Option<&str>) -> &'static dyn RhiDeviceBuilder {
	match requested.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
		None | Some("vk") | Some("vulkan") => &VkDeviceBuilder {},
		Some(other) => {
			mochi_warn!("RHI: \"{other}\" backend is not found, falling back to default");
			&VkDeviceBuilder {}
		}
	}
}

pub(crate) fn select_phi_backend(requested: Option<&str>) -> &'static dyn PhiBackend {
	match requested.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
		None | Some("baryon") => &BaryonBackend,
		Some(other) => {
			mochi_warn!("PHI: \"{other}\" backend is not found, falling back to default");
			&BaryonBackend
		}
	}
}

pub(crate) fn select_ahi_builder(requested: Option<&str>) -> &'static dyn AhiDeviceBuilder {
	match requested.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
		None | Some("cpal") => &CpalDeviceBuilder {},
		Some(other) => {
			mochi_warn!("AHI: \"{other}\" backend is not found, falling back to default");
			&CpalDeviceBuilder {}
		}
	}
}
