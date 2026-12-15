// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use std::sync::Arc;

use mochi_rhi::{Format, ImageSubresourceRange, View2, View2Type};
use windows::Win32::Graphics::Direct3D12::{D3D12_CPU_DESCRIPTOR_HANDLE, ID3D12Resource};

use crate::CpuDescriptorPool;


pub struct DxView2 {
	pub resource: ID3D12Resource,
	pub format: Format,
	pub view_type: View2Type,
	pub range: ImageSubresourceRange,
	pub rtv_slot: Option<u32>,
	pub dsv_slot: Option<u32>,
	pub(crate) rtv_pool: Arc<CpuDescriptorPool>,
	pub(crate) dsv_pool: Arc<CpuDescriptorPool>,
}

impl DxView2 {
	pub fn rtv_cpu_handle(&self, slot: u32) -> D3D12_CPU_DESCRIPTOR_HANDLE {
		self.rtv_pool.cpu_handle(slot)
	}

	pub fn dsv_cpu_handle(&self, slot: u32) -> D3D12_CPU_DESCRIPTOR_HANDLE {
		self.dsv_pool.cpu_handle(slot)
	}
}

impl Drop for DxView2 {
	fn drop(&mut self) {
		if let Some(s) = self.rtv_slot {
			self.rtv_pool.free(s);
		}
		if let Some(s) = self.dsv_slot {
			self.dsv_pool.free(s);
		}
	}
}

impl View2 for DxView2 {}
