// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use std::sync::Arc;

use mochi_rhi::{
	AllocationCreate, AllocationLocation, Allocator, BufferBuilder, BufferUsage, CommandManager, ImageAspect, ImageBarrier,
	ImageLayout, ImageSubresourceRange, PipelineStage, AccessFlags, UploadBufferBuilder, UploadImage2Builder, Uploader,
};
use windows::Win32::Graphics::Direct3D12::{
	D3D12_BOX, D3D12_PLACED_SUBRESOURCE_FOOTPRINT, D3D12_SUBRESOURCE_FOOTPRINT, D3D12_TEXTURE_COPY_LOCATION,
	D3D12_TEXTURE_COPY_LOCATION_0, D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT, D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
	D3D12_TEXTURE_DATA_PITCH_ALIGNMENT,
};

use crate::{DxBuffer, DxCommand, DxImage2, format_bytes_per_pixel, is_depth_format, to_dxgi_format};


pub struct DxUploader {
	allocator: Arc<dyn Allocator>,
	cmd_mng: Arc<dyn CommandManager>,
}

impl DxUploader {
	pub fn new(allocator: Arc<dyn Allocator>, cmd_mng: Arc<dyn CommandManager>) -> Self {
		Self { allocator, cmd_mng }
	}
}

impl Uploader for DxUploader {
	fn upload_buffer(&self, desc: UploadBufferBuilder) {
		if desc.src.is_empty() {
			return;
		}
		if desc.dest.write_bytes(0, desc.src).is_ok() {
			return;
		}
		let mut staging = BufferBuilder::new(desc.src.len() as u64)
			.usage(BufferUsage::TransferSrc)
			.create(AllocationCreate::Mapped)
			.location(AllocationLocation::PreferHost)
			.build(self.allocator.as_ref());
		staging.write_bytes(0, desc.src).expect("D3D12 staging write failed");

		let mut cmd = self.cmd_mng.allocate_graphics_command().expect("D3D12 upload cmd alloc");
		cmd.begin();
		cmd.copy_buffer(staging.as_ref(), desc.dest, 0, 0, desc.src.len() as u64);
		cmd.end();
		self.cmd_mng.submit_sync(cmd.as_ref());
	}

	fn upload_image2(&self, desc: UploadImage2Builder) {
		if desc.src.is_empty() {
			return;
		}
		let mip = desc.mip_level.unwrap_or(0);
		let layer = desc.array_layer.unwrap_or(0);
		let (w, h) = desc.dest.extent();
		let mip_w = (w >> mip).max(1);
		let mip_h = (h >> mip).max(1);
		let fmt = desc.dest.format();
		let bpp = format_bytes_per_pixel(fmt);
		let src_row_bytes = mip_w * bpp;
		let align = D3D12_TEXTURE_DATA_PITCH_ALIGNMENT;
		let aligned_row_bytes = (src_row_bytes + align - 1) & !(align - 1);
		let total_bytes = (aligned_row_bytes as u64) * (mip_h as u64);

		let mut staging = BufferBuilder::new(total_bytes)
			.usage(BufferUsage::TransferSrc)
			.create(AllocationCreate::Mapped)
			.location(AllocationLocation::PreferHost)
			.build(self.allocator.as_ref());

		let ptr = staging.map().expect("D3D12 image staging map failed");
		unsafe {
			for row in 0..mip_h as usize {
				let src_off = row * (src_row_bytes as usize);
				let dst_off = row * (aligned_row_bytes as usize);
				if src_off + (src_row_bytes as usize) <= desc.src.len() {
					std::ptr::copy_nonoverlapping(desc.src.as_ptr().add(src_off), ptr.add(dst_off), src_row_bytes as usize);
				}
			}
		}
		staging.unmap();

		let dx_img = desc
			.dest
			.as_any()
			.downcast_ref::<DxImage2>()
			.expect("DxUploader: invalid Image2");
		let dx_buf = staging
			.as_any()
			.downcast_ref::<DxBuffer>()
			.expect("DxUploader: invalid staging DxBuffer");

		let mut cmd = self.cmd_mng.allocate_graphics_command().expect("D3D12 upload cmd alloc");
		cmd.begin();
		cmd.pipeline_barrier(
			&[],
			&[ImageBarrier {
				image: desc.dest,
				src_stage: PipelineStage::TopOfPipe,
				src_access: AccessFlags::empty(),
				dst_stage: PipelineStage::Transfer,
				dst_access: AccessFlags::TransferWrite,
				old_layout: ImageLayout::Undefined,
				new_layout: ImageLayout::TransferDst,
				range: ImageSubresourceRange {
					base_mip_level: mip,
					level_count: Some(1),
					base_array_layer: layer,
					layer_count: Some(1),
				},
				aspect: Some(if is_depth_format(fmt) {
					ImageAspect::Depth
				} else {
					ImageAspect::Color
				}),
			}],
		);

		let subresource = mip + layer * dx_img.mip_levels;
		let dst_loc = D3D12_TEXTURE_COPY_LOCATION {
			pResource: std::mem::ManuallyDrop::new(Some(dx_img.resource.clone())),
			Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
			Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
				SubresourceIndex: subresource,
			},
		};
		let src_loc = D3D12_TEXTURE_COPY_LOCATION {
			pResource: std::mem::ManuallyDrop::new(Some(dx_buf.resource.clone())),
			Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
			Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
				PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
					Offset: 0,
					Footprint: D3D12_SUBRESOURCE_FOOTPRINT {
						Format: to_dxgi_format(fmt),
						Width: mip_w,
						Height: mip_h,
						Depth: 1,
						RowPitch: aligned_row_bytes,
					},
				},
			},
		};
		let src_box = D3D12_BOX {
			left: 0,
			top: 0,
			front: 0,
			right: mip_w,
			bottom: mip_h,
			back: 1,
		};
		if let Some(dx_cmd) = cmd.as_any_mut().downcast_mut::<DxCommand>() {
			unsafe {
				dx_cmd.list.CopyTextureRegion(&dst_loc, 0, 0, 0, &src_loc, Some(&src_box));
			}
		}

		cmd.pipeline_barrier(
			&[],
			&[ImageBarrier {
				image: desc.dest,
				src_stage: PipelineStage::Transfer,
				src_access: AccessFlags::TransferWrite,
				dst_stage: PipelineStage::AllGraphics,
				dst_access: AccessFlags::ShaderRead,
				old_layout: ImageLayout::TransferDst,
				new_layout: ImageLayout::ShaderReadOnly,
				range: ImageSubresourceRange {
					base_mip_level: mip,
					level_count: Some(1),
					base_array_layer: layer,
					layer_count: Some(1),
				},
				aspect: Some(if is_depth_format(fmt) {
					ImageAspect::Depth
				} else {
					ImageAspect::Color
				}),
			}],
		);
		cmd.end();
		self.cmd_mng.submit_sync(cmd.as_ref());
	}
}
