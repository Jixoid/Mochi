// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use mochi_rhi::{QueryPool, RhiError, RhiResult};
use windows::Win32::Graphics::Direct3D12::{
	D3D12_HEAP_FLAG_NONE, D3D12_HEAP_TYPE_READBACK, D3D12_QUERY_HEAP_DESC, D3D12_QUERY_HEAP_TYPE_TIMESTAMP, D3D12_RANGE,
	D3D12_RESOURCE_DESC, D3D12_RESOURCE_DIMENSION_BUFFER, D3D12_RESOURCE_FLAG_NONE, D3D12_RESOURCE_STATE_COPY_DEST,
	D3D12_TEXTURE_LAYOUT_ROW_MAJOR, ID3D12CommandQueue, ID3D12Device, ID3D12QueryHeap, ID3D12Resource,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_UNKNOWN, DXGI_SAMPLE_DESC};

use crate::default_heap_props;


pub struct DxQueryPool {
	pub heap: ID3D12QueryHeap,
	pub readback: ID3D12Resource,
	pub count: u32,
	pub period_ns: f32,
}

impl DxQueryPool {
	pub fn new(device: &ID3D12Device, queue: &ID3D12CommandQueue, count: u32) -> RhiResult<Self> {
		let desc = D3D12_QUERY_HEAP_DESC {
			Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP,
			Count: count.max(1),
			NodeMask: 0,
		};
		let mut heap: Option<ID3D12QueryHeap> = None;
		unsafe {
			device
				.CreateQueryHeap(&desc, &mut heap)
				.map_err(|e| RhiError::ResourceCreation(format!("D3D12 CreateQueryHeap failed: {e}")))?;
		}
		let heap = heap.ok_or_else(|| RhiError::ResourceCreation("D3D12 CreateQueryHeap returned null".to_string()))?;

		let buf_size = (count.max(1) as u64) * 8;
		let res_desc = D3D12_RESOURCE_DESC {
			Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
			Alignment: 0,
			Width: buf_size,
			Height: 1,
			DepthOrArraySize: 1,
			MipLevels: 1,
			Format: DXGI_FORMAT_UNKNOWN,
			SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
			Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
			Flags: D3D12_RESOURCE_FLAG_NONE,
		};
		let heap_props = default_heap_props(D3D12_HEAP_TYPE_READBACK);
		let mut readback: Option<ID3D12Resource> = None;
		unsafe {
			device
				.CreateCommittedResource(
					&heap_props,
					D3D12_HEAP_FLAG_NONE,
					&res_desc,
					D3D12_RESOURCE_STATE_COPY_DEST,
					None,
					&mut readback,
				)
				.map_err(|e| RhiError::ResourceCreation(format!("D3D12 query readback buffer failed: {e}")))?;
		}
		let readback = readback.ok_or_else(|| RhiError::ResourceCreation("D3D12 query readback was null".to_string()))?;

		let freq = unsafe { queue.GetTimestampFrequency().unwrap_or(1_000_000_000) };
		let period_ns = (1_000_000_000.0 / (freq.max(1) as f64)) as f32;

		Ok(Self {
			heap,
			readback,
			count,
			period_ns,
		})
	}
}

impl QueryPool for DxQueryPool {
	fn count(&self) -> u32 {
		self.count
	}

	fn timestamp_period_ns(&self) -> f32 {
		self.period_ns
	}

	fn get_results(&self, first: u32, count: u32) -> RhiResult<Vec<u64>> {
		if first + count > self.count {
			return Err(RhiError::BackendError("QueryPool range out of bounds".to_string()));
		}
		let mut ptr: *mut std::ffi::c_void = std::ptr::null_mut();
		let range = D3D12_RANGE {
			Begin: (first as usize) * 8,
			End: ((first + count) as usize) * 8,
		};
		unsafe {
			self.readback
				.Map(0, Some(&range), Some(&mut ptr))
				.map_err(|e| RhiError::BackendError(format!("D3D12 query Map failed: {e}")))?;
			let slice = std::slice::from_raw_parts((ptr as *const u64).add(first as usize), count as usize);
			let out = slice.to_vec();
			self.readback.Unmap(0, None);
			Ok(out)
		}
	}

	fn try_get_results(&self, first: u32, count: u32) -> RhiResult<Option<Vec<u64>>> {
		self.get_results(first, count).map(Some)
	}
}
