// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use std::sync::Arc;

use mochi_rhi::{ExportableTarget, ExternalMemoryHandle, Format, Image2, LoadOp, MsaaSamples, RenderTarget, RhiError, RhiResult, View2};
use windows::{
	Win32::{
		Foundation::GENERIC_ALL,
		Graphics::{
			Direct3D12::{
				D3D12_HEAP_FLAG_SHARED, D3D12_HEAP_TYPE_DEFAULT, D3D12_RENDER_TARGET_VIEW_DESC, D3D12_RENDER_TARGET_VIEW_DESC_0,
				D3D12_RESOURCE_DESC, D3D12_RESOURCE_DIMENSION_TEXTURE2D, D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET, D3D12_RESOURCE_STATE_COMMON,
				D3D12_RTV_DIMENSION_TEXTURE2D, D3D12_TEX2D_RTV, D3D12_TEXTURE_LAYOUT_UNKNOWN, ID3D12Device, ID3D12Resource,
			},
			Dxgi::Common::DXGI_SAMPLE_DESC,
		},
	},
	core::PCWSTR,
};

use crate::{
	CpuDescriptorPool, DxColorTarget, DxDepthTarget, DxImage2, DxRenderTarget, DxView2, ImageStates, SubRange, Tracked, default_heap_props,
	to_dxgi_format,
};


pub struct DxExportableTarget {
	device: ID3D12Device,
	resource: ID3D12Resource,
	rtv_pool: Arc<CpuDescriptorPool>,
	rtv_slot: u32,
	states: Arc<ImageStates>,
	allocation_size: u64,
	width: u32,
	height: u32,
	format: Format,
}

impl DxExportableTarget {
	pub fn new(device: &ID3D12Device, rtv_pool: Arc<CpuDescriptorPool>, width: u32, height: u32, format: Format) -> RhiResult<Self> {
		let width = width.max(1);
		let height = height.max(1);
		let dxgi_format = to_dxgi_format(format);

		let res_desc = D3D12_RESOURCE_DESC {
			Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
			Alignment: 0,
			Width: width as u64,
			Height: height,
			DepthOrArraySize: 1,
			MipLevels: 1,
			Format: dxgi_format,
			SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
			Layout: D3D12_TEXTURE_LAYOUT_UNKNOWN,
			Flags: D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
		};

		let heap_props = default_heap_props(D3D12_HEAP_TYPE_DEFAULT);
		let mut resource: Option<ID3D12Resource> = None;
		unsafe {
			device
				.CreateCommittedResource(
					&heap_props,
					D3D12_HEAP_FLAG_SHARED,
					&res_desc,
					D3D12_RESOURCE_STATE_COMMON,
					None,
					&mut resource,
				)
				.map_err(|e| RhiError::ResourceCreation(format!("D3D12 shared CreateCommittedResource failed: {e}")))?;
		}
		let resource = resource.ok_or_else(|| RhiError::ResourceCreation("D3D12 shared resource was null".to_string()))?;
		let allocation_size = unsafe { device.GetResourceAllocationInfo(0, &[res_desc]) }.SizeInBytes;

		let rtv_slot = rtv_pool.alloc()?;
		let rtv_desc = D3D12_RENDER_TARGET_VIEW_DESC {
			Format: dxgi_format,
			ViewDimension: D3D12_RTV_DIMENSION_TEXTURE2D,
			Anonymous: D3D12_RENDER_TARGET_VIEW_DESC_0 {
				Texture2D: D3D12_TEX2D_RTV {
					MipSlice: 0,
					PlaneSlice: 0,
				},
			},
		};
		unsafe { device.CreateRenderTargetView(&resource, Some(&rtv_desc), rtv_pool.cpu_handle(rtv_slot)) };

		Ok(Self {
			device: device.clone(),
			resource,
			rtv_pool,
			rtv_slot,
			// COMMON between frames for the Vulkan importer.
			states: Arc::new(ImageStates::with_rest(
				1,
				1,
				D3D12_RESOURCE_STATE_COMMON,
				D3D12_RESOURCE_STATE_COMMON,
			)),
			allocation_size,
			width,
			height,
			format,
		})
	}
}

impl ExportableTarget for DxExportableTarget {
	fn export_handle(&self) -> RhiResult<ExternalMemoryHandle> {
		let handle = unsafe {
			self
				.device
				.CreateSharedHandle(&self.resource, None, GENERIC_ALL.0, PCWSTR::null())
				.map_err(|e| RhiError::BackendError(format!("D3D12 CreateSharedHandle failed: {e}")))?
		};
		Ok(ExternalMemoryHandle::D3D12Resource(handle.0 as isize))
	}

	fn allocation_size(&self) -> u64 {
		self.allocation_size
	}

	fn width(&self) -> u32 {
		self.width
	}

	fn height(&self) -> u32 {
		self.height
	}

	fn format(&self) -> Format {
		self.format
	}

	fn as_render_target(&self, depth_image: &dyn Image2, depth_view: &dyn View2, depth_format: Format) -> RhiResult<Box<dyn RenderTarget>> {
		let dx_depth_img = depth_image
			.as_any()
			.downcast_ref::<DxImage2>()
			.ok_or_else(|| RhiError::BackendError("Invalid Image2 backend type".into()))?;
		let dx_depth_view = depth_view
			.as_any()
			.downcast_ref::<DxView2>()
			.ok_or_else(|| RhiError::BackendError("Invalid View2 backend type".into()))?;
		let dsv_slot = dx_depth_view
			.dsv_slot
			.ok_or_else(|| RhiError::BackendError("Depth View2 has no DSV".into()))?;

		Ok(Box::new(DxRenderTarget {
			width: self.width,
			height: self.height,
			samples: MsaaSamples::Off,
			colors: vec![DxColorTarget {
				image: self.resource.clone(),
				rtv_handle: self.rtv_pool.cpu_handle(self.rtv_slot),
				format: self.format,
				load_op: LoadOp::Clear,
				clear_color: [0.0; 4],
				resolve_image: None,
				tracked: Some(Tracked {
					states: self.states.clone(),
					sub: SubRange::single(0, 0),
				}),
				resolve_tracked: None,
			}],
			depth: Some(DxDepthTarget {
				image: dx_depth_img.resource.clone(),
				dsv_handle: dx_depth_view.dsv_cpu_handle(dsv_slot),
				format: depth_format,
				load_op: LoadOp::Clear,
				clear_depth: 1.0,
				clear_stencil: 0,
				read_only: false,
				tracked: Some(Tracked::attachment(dx_depth_img, dx_depth_view)),
			}),
		}))
	}
}

impl Drop for DxExportableTarget {
	fn drop(&mut self) {
		self.rtv_pool.free(self.rtv_slot);
	}
}
