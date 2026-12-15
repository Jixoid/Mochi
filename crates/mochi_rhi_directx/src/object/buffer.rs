// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use std::{ops::Range, sync::Mutex};

use mochi_rhi::{Buffer, RhiError, RhiResult};
use windows::Win32::Graphics::Direct3D12::ID3D12Resource;


pub struct DxBuffer {
	pub resource: ID3D12Resource,
	pub size: u64,
	pub bda_address: u64,
	pub host_visible: bool,
	pub(crate) mapped_ptr: Mutex<Option<*mut u8>>,
}

unsafe impl Send for DxBuffer {}
unsafe impl Sync for DxBuffer {}

impl Buffer for DxBuffer {
	fn size(&self) -> u64 {
		self.size
	}

	fn address(&self) -> u64 {
		self.bda_address
	}

	fn flush(&mut self, _rng: Range<u64>) {}

	fn map(&mut self) -> RhiResult<*mut u8> {
		if !self.host_visible {
			return Err(RhiError::BackendError("D3D12 buffer is not host-visible".to_string()));
		}
		let mut guard = self.mapped_ptr.lock().unwrap();
		if let Some(p) = *guard {
			return Ok(p);
		}
		let mut ptr: *mut std::ffi::c_void = std::ptr::null_mut();
		// No read range: READBACK buffers stay mapped and are read by the CPU.
		unsafe {
			self.resource
				.Map(0, None, Some(&mut ptr))
				.map_err(|e| RhiError::BackendError(format!("D3D12 buffer Map failed: {e}")))?;
		}
		let p = ptr as *mut u8;
		*guard = Some(p);
		Ok(p)
	}

	// Mappings are persistent; D3D12 unmaps on release.
	fn unmap(&mut self) {}
}
