// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use std::sync::Arc;
use ash::vk;

use mochi_rhi::{
	AllocationCreate, AllocationLocation, Allocator, BufferBuilder, BufferUsage, CommandManager, UploadBufferBuilder, UploadImage2Builder,
	Uploader,
};

use crate::command::{VkCommand, cmd_barriers};
use crate::manager::DeviceCompat;
use crate::object::{VkBuffer, VkImage2};


#[derive(Clone)]
pub struct VkUploader {
	device: ash::Device,
	compat: Arc<DeviceCompat>,
	allocator: Arc<dyn Allocator>,
	command_manager: Arc<dyn CommandManager>,
}

unsafe impl Send for VkUploader {}
unsafe impl Sync for VkUploader {}

impl VkUploader {
	pub fn new(
		device: &ash::Device,
		compat: Arc<DeviceCompat>,
		allocator: Arc<dyn Allocator>,
		command_manager: Arc<dyn CommandManager>,
	) -> Self {
		Self {
			device: device.clone(),
			compat,
			allocator,
			command_manager,
		}
	}
}

impl Uploader for VkUploader {
	fn upload_buffer(&self, desc: UploadBufferBuilder) {
		if desc.src.is_empty() {
			return;
		}

		// Fast path: if the destination buffer is host-visible/mapped, write directly
		// without allocating a staging buffer or issuing vkCmdCopyBuffer.
		if desc.dest.write_bytes(0, desc.src).is_ok() {
			desc.dest.flush(0..desc.src.len() as u64);
			return;
		}

		let dst_buf = (*desc.dest)
			.as_any()
			.downcast_ref::<VkBuffer>()
			.expect("Invalid Buffer backend type");

		let mut staging = self.allocator.alloc_buffer(
			BufferBuilder::new(desc.src.len() as u64)
				.usage(BufferUsage::TransferSrc)
				.create(AllocationCreate::HostSequentialWrite)
				.location(AllocationLocation::PreferHost),
		);
		staging.write_bytes(0, desc.src).expect("Failed to write staging buffer");

		let staging_vk = (*staging)
			.as_any()
			.downcast_ref::<VkBuffer>()
			.expect("Invalid staging Buffer backend type");

		let mut cmd = self
			.command_manager
			.allocate_graphics_command()
			.expect("Failed to allocate upload command buffer");
		let cmd_handle = (*cmd)
			.as_any()
			.downcast_ref::<VkCommand>()
			.expect("Invalid Command backend type")
			.handle();

		cmd.begin();
		let region = vk::BufferCopy::default().src_offset(0).dst_offset(0).size(desc.src.len() as u64);
		unsafe {
			self
				.device
				.cmd_copy_buffer(cmd_handle, staging_vk.handle(), dst_buf.handle(), &[region]);
		}
		cmd.end();

		self.command_manager.submit_sync(cmd.as_ref());
	}

	fn upload_image2(&self, desc: UploadImage2Builder) {
		if desc.src.is_empty() {
			return;
		}

		let (width, height) = desc.dest.extent();
		let mip_level = desc.mip_level.unwrap_or(0);
		let array_layer = desc.array_layer.unwrap_or(0);
		let mip_w = (width >> mip_level).max(1);
		let mip_h = (height >> mip_level).max(1);
		let dst_img = (*desc.dest)
			.as_any()
			.downcast_ref::<VkImage2>()
			.expect("Invalid Image2 backend type");

		let mut staging = self.allocator.alloc_buffer(
			BufferBuilder::new(desc.src.len() as u64)
				.usage(BufferUsage::TransferSrc)
				.create(AllocationCreate::HostSequentialWrite)
				.location(AllocationLocation::PreferHost),
		);
		staging.write_bytes(0, desc.src).expect("Failed to write staging buffer");

		let staging_vk = (*staging)
			.as_any()
			.downcast_ref::<VkBuffer>()
			.expect("Invalid staging Buffer backend type");

		let mut cmd = self
			.command_manager
			.allocate_graphics_command()
			.expect("Failed to allocate upload command buffer");
		let cmd_handle = (*cmd)
			.as_any()
			.downcast_ref::<VkCommand>()
			.expect("Invalid Command backend type")
			.handle();

		cmd.begin();

		let barrier_to_dst = vk::ImageMemoryBarrier2::default()
			.src_stage_mask(vk::PipelineStageFlags2::TOP_OF_PIPE)
			.src_access_mask(vk::AccessFlags2::NONE)
			.dst_stage_mask(vk::PipelineStageFlags2::TRANSFER)
			.dst_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
			.old_layout(vk::ImageLayout::UNDEFINED)
			.new_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
			.image(dst_img.handle())
			.subresource_range(vk::ImageSubresourceRange {
				aspect_mask: vk::ImageAspectFlags::COLOR,
				base_mip_level: mip_level,
				level_count: 1,
				base_array_layer: array_layer,
				layer_count: 1,
			});

		cmd_barriers(
			&self.device,
			cmd_handle,
			&self.compat,
			&[],
			&[barrier_to_dst],
			vk::DependencyFlags::empty(),
		);

		let region = vk::BufferImageCopy::default()
			.buffer_offset(0)
			.buffer_row_length(0)
			.buffer_image_height(0)
			.image_subresource(vk::ImageSubresourceLayers {
				aspect_mask: vk::ImageAspectFlags::COLOR,
				mip_level,
				base_array_layer: array_layer,
				layer_count: 1,
			})
			.image_offset(vk::Offset3D { x: 0, y: 0, z: 0 })
			.image_extent(vk::Extent3D {
				width: mip_w,
				height: mip_h,
				depth: 1,
			});

		unsafe {
			self.device.cmd_copy_buffer_to_image(
				cmd_handle,
				staging_vk.handle(),
				dst_img.handle(),
				vk::ImageLayout::TRANSFER_DST_OPTIMAL,
				&[region],
			);
		}

		let barrier_to_shader = vk::ImageMemoryBarrier2::default()
			.src_stage_mask(vk::PipelineStageFlags2::TRANSFER)
			.src_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
			.dst_stage_mask(vk::PipelineStageFlags2::FRAGMENT_SHADER | vk::PipelineStageFlags2::VERTEX_SHADER)
			.dst_access_mask(vk::AccessFlags2::SHADER_READ)
			.old_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
			.new_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
			.image(dst_img.handle())
			.subresource_range(vk::ImageSubresourceRange {
				aspect_mask: vk::ImageAspectFlags::COLOR,
				base_mip_level: mip_level,
				level_count: 1,
				base_array_layer: array_layer,
				layer_count: 1,
			});

		cmd_barriers(
			&self.device,
			cmd_handle,
			&self.compat,
			&[],
			&[barrier_to_shader],
			vk::DependencyFlags::empty(),
		);

		cmd.end();
		self.command_manager.submit_sync(cmd.as_ref());
	}
}
