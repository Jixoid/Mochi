// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::ffi::CString;
use std::sync::Arc;
use ash::vk;

use mochi_rhi::{
	Buffer, Command, CommandState, Format, Image2, ImageBarrier, ImageBlitRegion, ImageCopyRegion, IndexType, LoadOp, MemoryBarrier,
	PipelineCompute, PipelineGraphics, PipelineStage, QueryPool, RecordCompute, RecordGraphics, RenderTarget, SamplerFilter, ShaderStage,
};

use crate::cmd_barriers;
use crate::{
	to_vk_access_flags, to_vk_filter, to_vk_image_aspect, to_vk_image_layout, to_vk_index_type, to_vk_load_op, to_vk_pipeline_stage,
	to_vk_pipeline_stage1, to_vk_shader_stage, to_vk_store_op,
};
use crate::DeviceCompat;
use crate::{VkBuffer, VkImage2, VkQueryPool};
use crate::{VkPipelineCompute, VkPipelineGraphics};
use crate::{FramebufferKey, RenderPassKey};
use crate::VkRenderTarget;


/// The stages that sample images.
const SAMPLING_STAGES: vk::PipelineStageFlags2 =
	vk::PipelineStageFlags2::from_raw(vk::PipelineStageFlags2::FRAGMENT_SHADER.as_raw() | vk::PipelineStageFlags2::COMPUTE_SHADER.as_raw());

pub(crate) struct VkCommand {
	device: ash::Device,
	handle: vk::CommandBuffer,
	state: CommandState,
	current_pipeline_layout: vk::PipelineLayout,
	compat: Arc<DeviceCompat>,
}

unsafe impl Send for VkCommand {}
unsafe impl Sync for VkCommand {}

impl VkCommand {
	pub(crate) fn new(device: &ash::Device, handle: vk::CommandBuffer, compat: Arc<DeviceCompat>) -> Self {
		Self {
			device: device.clone(),
			handle,
			state: CommandState::Initial,
			current_pipeline_layout: vk::PipelineLayout::null(),
			compat,
		}
	}

	pub(crate) fn handle(&self) -> vk::CommandBuffer {
		self.handle
	}

	fn push_constant_impl(&self, stage: ShaderStage, offset: u32, bytes: &[u8]) {
		if self.current_pipeline_layout != vk::PipelineLayout::null() && !bytes.is_empty() {
			unsafe {
				self
					.device
					.cmd_push_constants(self.handle, self.current_pipeline_layout, to_vk_shader_stage(stage), offset, bytes);
			}
		}
	}
}

impl Command for VkCommand {
	fn state(&self) -> CommandState {
		self.state
	}

	fn begin(&mut self) {
		let begin_info = vk::CommandBufferBeginInfo::default().flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT);

		unsafe {
			self
				.device
				.begin_command_buffer(self.handle, &begin_info)
				.expect("Failed to begin command buffer");
		}
		self.state = CommandState::Recording;
	}

	fn end(&mut self) {
		unsafe {
			self.device.end_command_buffer(self.handle).expect("Failed to end command buffer");
		}
		self.state = CommandState::Executable;
	}

	fn begin_graphics(&mut self, target: &dyn RenderTarget) -> &mut dyn RecordGraphics {
		let target = target
			.as_any()
			.downcast_ref::<VkRenderTarget>()
			.expect("Invalid RenderTarget backend type");

		let depth_layout = if self.compat.caps.use_dynamic_rendering() {
			vk::ImageLayout::DEPTH_ATTACHMENT_OPTIMAL
		} else {
			vk::ImageLayout::DEPTH_STENCIL_ATTACHMENT_OPTIMAL
		};

		// Image barriers: Color -> COLOR_ATTACHMENT_OPTIMAL, Depth -> depth_layout
		let mut barriers = Vec::with_capacity(target.color.len() * 2 + 2);

		for color in &target.color {
			// Like depth: a multisampled attachment with a resolve target stays in the attachment layout.
			let old_color_layout = if color.load_op != LoadOp::Load {
				vk::ImageLayout::UNDEFINED
			} else if color.resolve.0 != vk::Image::null() {
				vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL
			} else {
				target.final_layout
			};

			barriers.push(
				vk::ImageMemoryBarrier2::default()
					.src_stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT | SAMPLING_STAGES)
					.src_access_mask(vk::AccessFlags2::COLOR_ATTACHMENT_WRITE | vk::AccessFlags2::SHADER_READ)
					.dst_stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT)
					.dst_access_mask(vk::AccessFlags2::COLOR_ATTACHMENT_READ | vk::AccessFlags2::COLOR_ATTACHMENT_WRITE)
					.old_layout(old_color_layout)
					.new_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
					.image(color.image)
					.subresource_range(
						vk::ImageSubresourceRange::default()
							.aspect_mask(vk::ImageAspectFlags::COLOR)
							.base_mip_level(color.base_mip_level)
							.level_count(1)
							.base_array_layer(color.base_array_layer)
							.layer_count(1),
					),
			);

			if color.resolve.0 != vk::Image::null() {
				barriers.push(
					vk::ImageMemoryBarrier2::default()
						.src_stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT)
						.src_access_mask(vk::AccessFlags2::NONE)
						.dst_stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT)
						.dst_access_mask(vk::AccessFlags2::COLOR_ATTACHMENT_WRITE)
						.old_layout(vk::ImageLayout::UNDEFINED)
						.new_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
						.image(color.resolve.0)
						.subresource_range(
							vk::ImageSubresourceRange::default()
								.aspect_mask(vk::ImageAspectFlags::COLOR)
								.base_mip_level(color.base_mip_level)
								.level_count(1)
								.base_array_layer(color.base_array_layer)
								.layer_count(1),
						),
				);
			}
		}

		if let Some(depth) = &target.depth {
			// With a resolve target, only the resolve image is moved to the final layout at the end of a pass;
			// the multisampled attachment stays in the attachment layout.
			let old_depth_layout = if depth.load_op != LoadOp::Load {
				vk::ImageLayout::UNDEFINED
			} else if target.final_layout == vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL && depth.resolve.0 == vk::Image::null() {
				vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL
			} else {
				depth_layout
			};

			barriers.push(
				vk::ImageMemoryBarrier2::default()
					.src_stage_mask(
						vk::PipelineStageFlags2::EARLY_FRAGMENT_TESTS
							| vk::PipelineStageFlags2::LATE_FRAGMENT_TESTS
							| SAMPLING_STAGES,
					)
					.src_access_mask(vk::AccessFlags2::DEPTH_STENCIL_ATTACHMENT_WRITE | vk::AccessFlags2::SHADER_READ)
					.dst_stage_mask(vk::PipelineStageFlags2::EARLY_FRAGMENT_TESTS | vk::PipelineStageFlags2::LATE_FRAGMENT_TESTS)
					.dst_access_mask(vk::AccessFlags2::DEPTH_STENCIL_ATTACHMENT_READ | vk::AccessFlags2::DEPTH_STENCIL_ATTACHMENT_WRITE)
					.old_layout(old_depth_layout)
					.new_layout(depth_layout)
					.image(depth.image)
					.subresource_range(
						vk::ImageSubresourceRange::default()
							.aspect_mask(vk::ImageAspectFlags::DEPTH)
							.base_mip_level(depth.base_mip_level)
							.level_count(1)
							.base_array_layer(depth.base_array_layer)
							.layer_count(1),
					),
			);

			if depth.resolve.0 != vk::Image::null() {
				barriers.push(
					vk::ImageMemoryBarrier2::default()
						.src_stage_mask(
							vk::PipelineStageFlags2::EARLY_FRAGMENT_TESTS
								| vk::PipelineStageFlags2::LATE_FRAGMENT_TESTS
								| SAMPLING_STAGES,
						)
						.src_access_mask(vk::AccessFlags2::DEPTH_STENCIL_ATTACHMENT_WRITE | vk::AccessFlags2::SHADER_READ)
						// A resolve writes as a color attachment, also of depth.
						.dst_stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT)
						.dst_access_mask(vk::AccessFlags2::COLOR_ATTACHMENT_WRITE)
						.old_layout(vk::ImageLayout::UNDEFINED)
						.new_layout(depth_layout)
						.image(depth.resolve.0)
						.subresource_range(
							vk::ImageSubresourceRange::default()
								.aspect_mask(vk::ImageAspectFlags::DEPTH)
								.base_mip_level(depth.base_mip_level)
								.level_count(1)
								.base_array_layer(depth.base_array_layer)
								.layer_count(1),
						),
				);
			}
		}

		cmd_barriers(
			&self.device,
			self.handle,
			&self.compat,
			&[],
			&barriers,
			vk::DependencyFlags::BY_REGION,
		);

		// Begin Rendering
		let render_area = vk::Rect2D {
			offset: vk::Offset2D { x: 0, y: 0 },
			extent: target.extent,
		};

		if self.compat.caps.use_dynamic_rendering() {
			let color_attachments: Vec<vk::RenderingAttachmentInfo> = target
				.color
				.iter()
				.map(|color| {
					let clear_val = vk::ClearValue {
						color: vk::ClearColorValue {
							float32: color.clear_color,
						},
					};
					let load_op = to_vk_load_op(color.load_op);

					let has_resolve = color.resolve.1 != vk::ImageView::null();
					let mut color_attachment = vk::RenderingAttachmentInfo::default()
						.image_view(color.view)
						.image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
						.load_op(load_op)
						.store_op(to_vk_store_op(color.store_op))
						.clear_value(clear_val);

					if has_resolve {
						color_attachment = color_attachment
							.resolve_mode(vk::ResolveModeFlags::AVERAGE)
							.resolve_image_view(color.resolve.1)
							.resolve_image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL);
					}

					color_attachment
				})
				.collect();

			let depth_attachment = target.depth.as_ref().map(|depth| {
				let load_op = to_vk_load_op(depth.load_op);

				let mut att = vk::RenderingAttachmentInfo::default()
					.image_view(depth.view)
					.image_layout(depth_layout)
					.load_op(load_op)
					.store_op(to_vk_store_op(depth.store_op))
					.clear_value(vk::ClearValue {
						depth_stencil: vk::ClearDepthStencilValue {
							depth: depth.clear_depth,
							stencil: depth.clear_stencil,
						},
					});

				if depth.resolve.1 != vk::ImageView::null() {
					att = att
						.resolve_mode(vk::ResolveModeFlags::SAMPLE_ZERO)
						.resolve_image_view(depth.resolve.1)
						.resolve_image_layout(depth_layout);
				}

				att
			});

			let mut rendering_info = vk::RenderingInfo::default()
				.render_area(render_area)
				.layer_count(1)
				.color_attachments(&color_attachments);

			if let Some(ref depth_att) = depth_attachment {
				rendering_info = rendering_info.depth_attachment(depth_att);
			}

			if self.compat.caps.has_dynamic_rendering_core {
				unsafe {
					self.device.cmd_begin_rendering(self.handle, &rendering_info);
				}
			} else if let Some(dr) = &self.compat.dynamic_rendering_khr {
				unsafe {
					dr.cmd_begin_rendering(self.handle, &rendering_info);
				}
			}
		} else {
			let first_color = target.color.first();
			let is_clear = first_color.is_some_and(|c| c.load_op == LoadOp::Clear) || target.depth.is_some_and(|d| d.load_op == LoadOp::Clear);
			let rp_key = RenderPassKey::for_target(target, is_clear);
			let render_pass = self
				.compat
				.render_pass_cache
				.get_or_create_render_pass(&self.device, rp_key)
				.expect("Failed to get/create fallback render pass");
			let fb_key = FramebufferKey {
				render_pass,
				color_view: first_color.map(|c| c.view).unwrap_or(vk::ImageView::null()),
				resolve_view: first_color.map(|c| c.resolve.1).unwrap_or(vk::ImageView::null()),
				depth_view: target.depth.as_ref().map(|d| d.view).unwrap_or(vk::ImageView::null()),
				width: target.extent.width,
				height: target.extent.height,
			};
			let framebuffer = self
				.compat
				.render_pass_cache
				.get_or_create_framebuffer(&self.device, fb_key)
				.expect("Failed to get/create fallback framebuffer");

			let mut clear_values = Vec::with_capacity(3);
			if let Some(color) = first_color {
				clear_values.push(vk::ClearValue {
					color: vk::ClearColorValue {
						float32: color.clear_color,
					},
				});
				if color.resolve.1 != vk::ImageView::null() {
					clear_values.push(vk::ClearValue {
						color: vk::ClearColorValue { float32: [0.0; 4] },
					});
				}
			}
			if let Some(depth) = &target.depth {
				clear_values.push(vk::ClearValue {
					depth_stencil: vk::ClearDepthStencilValue {
						depth: depth.clear_depth,
						stencil: depth.clear_stencil,
					},
				});
			}

			let rp_begin = vk::RenderPassBeginInfo::default()
				.render_pass(render_pass)
				.framebuffer(framebuffer)
				.render_area(render_area)
				.clear_values(&clear_values);

			unsafe {
				self
					.device
					.cmd_begin_render_pass(self.handle, &rp_begin, vk::SubpassContents::INLINE);
			}
		}

		self.state = CommandState::RecordingGraphics;
		self
	}

	fn end_graphics(&mut self, target: &dyn RenderTarget) {
		let target = target
			.as_any()
			.downcast_ref::<VkRenderTarget>()
			.expect("Invalid RenderTarget backend type");

		if self.compat.caps.has_dynamic_rendering_core {
			unsafe {
				self.device.cmd_end_rendering(self.handle);
			}
		} else if let Some(dr) = &self.compat.dynamic_rendering_khr {
			unsafe {
				dr.cmd_end_rendering(self.handle);
			}
		} else {
			unsafe {
				self.device.cmd_end_render_pass(self.handle);
			}
		}

		let depth_layout = if self.compat.caps.use_dynamic_rendering() {
			vk::ImageLayout::DEPTH_ATTACHMENT_OPTIMAL
		} else {
			vk::ImageLayout::DEPTH_STENCIL_ATTACHMENT_OPTIMAL
		};

		let mut barriers = Vec::new();
		let is_depth_only = target.color.is_empty();

		for color in &target.color {
			let present_image = if color.resolve.0 != vk::Image::null() {
				color.resolve.0
			} else {
				color.image
			};

			let (dst_stage, dst_access) = if target.final_layout == vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL {
				(SAMPLING_STAGES, vk::AccessFlags2::SHADER_READ)
			} else {
				(vk::PipelineStageFlags2::BOTTOM_OF_PIPE, vk::AccessFlags2::NONE)
			};

			barriers.push(
				vk::ImageMemoryBarrier2::default()
					.src_stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT)
					.src_access_mask(vk::AccessFlags2::COLOR_ATTACHMENT_WRITE)
					.dst_stage_mask(dst_stage)
					.dst_access_mask(dst_access)
					.old_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
					.new_layout(target.final_layout)
					.image(present_image)
					.subresource_range(
						vk::ImageSubresourceRange::default()
							.aspect_mask(vk::ImageAspectFlags::COLOR)
							.base_mip_level(color.base_mip_level)
							.level_count(1)
							.base_array_layer(color.base_array_layer)
							.layer_count(1),
					),
			);
		}

		if let Some(depth) = &target.depth
			&& (is_depth_only || target.final_layout == vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
		{
			let (depth_image_to_transition, src_stage, src_access) = if depth.resolve.0 != vk::Image::null() {
				(depth.resolve.0, vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT, vk::AccessFlags2::COLOR_ATTACHMENT_WRITE)
			} else {
				(depth.image, vk::PipelineStageFlags2::LATE_FRAGMENT_TESTS, vk::AccessFlags2::DEPTH_STENCIL_ATTACHMENT_WRITE)
			};

			barriers.push(
				vk::ImageMemoryBarrier2::default()
					.src_stage_mask(src_stage)
					.src_access_mask(src_access)
					.dst_stage_mask(SAMPLING_STAGES)
					.dst_access_mask(vk::AccessFlags2::SHADER_READ)
					.old_layout(depth_layout)
					.new_layout(target.final_layout)
					.image(depth_image_to_transition)
					.subresource_range(
						vk::ImageSubresourceRange::default()
							.aspect_mask(vk::ImageAspectFlags::DEPTH)
							.base_mip_level(depth.base_mip_level)
							.level_count(1)
							.base_array_layer(depth.base_array_layer)
							.layer_count(1),
					),
			);
		}

		if !barriers.is_empty() {
			cmd_barriers(
				&self.device,
				self.handle,
				&self.compat,
				&[],
				&barriers,
				vk::DependencyFlags::empty(),
			);
		}

		self.state = CommandState::Recording;
	}

	fn begin_compute(&mut self) -> &mut dyn RecordCompute {
		self.state = CommandState::RecordingCompute;
		self
	}

	fn end_compute(&mut self) {
		self.state = CommandState::Recording;
	}

	fn pipeline_barrier(&mut self, memory_barriers: &[MemoryBarrier], image_barriers: &[ImageBarrier<'_>]) {
		let vk_mem: Vec<vk::MemoryBarrier2> = memory_barriers
			.iter()
			.map(|b| {
				vk::MemoryBarrier2::default()
					.src_stage_mask(to_vk_pipeline_stage(b.src_stage))
					.src_access_mask(to_vk_access_flags(b.src_access))
					.dst_stage_mask(to_vk_pipeline_stage(b.dst_stage))
					.dst_access_mask(to_vk_access_flags(b.dst_access))
			})
			.collect();

		let vk_img: Vec<vk::ImageMemoryBarrier2> = image_barriers
			.iter()
			.map(|b| {
				let vk_image = b.image.as_any().downcast_ref::<VkImage2>().expect("Invalid Image2 backend type");
				let aspect_mask = b.aspect.map(to_vk_image_aspect).unwrap_or_else(|| {
					if matches!(
						vk_image.format(),
						Format::Depth16 | Format::Depth32f | Format::Depth24Stencil8 | Format::Depth32fStencil8
					) {
						vk::ImageAspectFlags::DEPTH
					} else {
						vk::ImageAspectFlags::COLOR
					}
				});

				vk::ImageMemoryBarrier2::default()
					.src_stage_mask(to_vk_pipeline_stage(b.src_stage))
					.src_access_mask(to_vk_access_flags(b.src_access))
					.dst_stage_mask(to_vk_pipeline_stage(b.dst_stage))
					.dst_access_mask(to_vk_access_flags(b.dst_access))
					.old_layout(to_vk_image_layout(b.old_layout))
					.new_layout(to_vk_image_layout(b.new_layout))
					.image(vk_image.handle())
					.subresource_range(vk::ImageSubresourceRange {
						aspect_mask,
						base_mip_level: b.range.base_mip_level,
						level_count: b.range.level_count.unwrap_or(vk::REMAINING_MIP_LEVELS),
						base_array_layer: b.range.base_array_layer,
						layer_count: b.range.layer_count.unwrap_or(vk::REMAINING_ARRAY_LAYERS),
					})
			})
			.collect();

		if !vk_mem.is_empty() || !vk_img.is_empty() {
			cmd_barriers(
				&self.device,
				self.handle,
				&self.compat,
				&vk_mem,
				&vk_img,
				vk::DependencyFlags::empty(),
			);
		}
	}

	fn copy_buffer(&mut self, src: &dyn Buffer, dst: &dyn Buffer, src_offset: u64, dst_offset: u64, size: u64) {
		let src_vk = src.as_any().downcast_ref::<VkBuffer>().expect("Invalid Buffer backend type");
		let dst_vk = dst.as_any().downcast_ref::<VkBuffer>().expect("Invalid Buffer backend type");
		let region = vk::BufferCopy {
			src_offset,
			dst_offset,
			size,
		};
		unsafe {
			self
				.device
				.cmd_copy_buffer(self.handle, src_vk.handle(), dst_vk.handle(), &[region]);
		}
	}

	fn copy_image(&mut self, src: &dyn Image2, dst: &dyn Image2, region: ImageCopyRegion) {
		let src_vk = src.as_any().downcast_ref::<VkImage2>().expect("Invalid Image2 backend type");
		let dst_vk = dst.as_any().downcast_ref::<VkImage2>().expect("Invalid Image2 backend type");
		let copy = vk::ImageCopy::default()
			.src_subresource(vk::ImageSubresourceLayers {
				aspect_mask: vk::ImageAspectFlags::COLOR,
				mip_level: region.src_mip_level,
				base_array_layer: region.src_array_layer,
				layer_count: region.layer_count,
			})
			.src_offset(vk::Offset3D {
				x: region.src_offset.0,
				y: region.src_offset.1,
				z: 0,
			})
			.dst_subresource(vk::ImageSubresourceLayers {
				aspect_mask: vk::ImageAspectFlags::COLOR,
				mip_level: region.dst_mip_level,
				base_array_layer: region.dst_array_layer,
				layer_count: region.layer_count,
			})
			.dst_offset(vk::Offset3D {
				x: region.dst_offset.0,
				y: region.dst_offset.1,
				z: 0,
			})
			.extent(vk::Extent3D {
				width: region.width,
				height: region.height,
				depth: 1,
			});

		unsafe {
			self.device.cmd_copy_image(
				self.handle,
				src_vk.handle(),
				vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
				dst_vk.handle(),
				vk::ImageLayout::TRANSFER_DST_OPTIMAL,
				&[copy],
			);
		}
	}

	fn copy_image_to_buffer(&mut self, src: &dyn Image2, dst: &dyn Buffer, row_pitch: u32) {
		let src_vk = src.as_any().downcast_ref::<VkImage2>().expect("Invalid Image2 backend type");
		let dst_vk = dst.as_any().downcast_ref::<VkBuffer>().expect("Invalid Buffer backend type");
		let (width, height) = src.extent();
		let range = vk::ImageSubresourceRange::default()
			.aspect_mask(vk::ImageAspectFlags::COLOR)
			.level_count(1)
			.layer_count(1);
		let to_transfer = vk::ImageMemoryBarrier::default()
			.src_access_mask(vk::AccessFlags::COLOR_ATTACHMENT_WRITE | vk::AccessFlags::SHADER_READ)
			.dst_access_mask(vk::AccessFlags::TRANSFER_READ)
			.old_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
			.new_layout(vk::ImageLayout::TRANSFER_SRC_OPTIMAL)
			.src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
			.dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
			.image(src_vk.handle())
			.subresource_range(range);
		let to_shader = to_transfer
			.src_access_mask(vk::AccessFlags::TRANSFER_READ)
			.dst_access_mask(vk::AccessFlags::SHADER_READ)
			.old_layout(vk::ImageLayout::TRANSFER_SRC_OPTIMAL)
			.new_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL);
		let copy = vk::BufferImageCopy::default()
			.buffer_row_length(row_pitch / 4)
			.image_subresource(vk::ImageSubresourceLayers {
				aspect_mask: vk::ImageAspectFlags::COLOR,
				mip_level: 0,
				base_array_layer: 0,
				layer_count: 1,
			})
			.image_extent(vk::Extent3D { width, height, depth: 1 });
		unsafe {
			self.device.cmd_pipeline_barrier(
				self.handle,
				vk::PipelineStageFlags::ALL_COMMANDS,
				vk::PipelineStageFlags::TRANSFER,
				vk::DependencyFlags::empty(),
				&[],
				&[],
				&[to_transfer],
			);
			self.device.cmd_copy_image_to_buffer(self.handle, src_vk.handle(), vk::ImageLayout::TRANSFER_SRC_OPTIMAL, dst_vk.handle(), &[copy]);
			self.device.cmd_pipeline_barrier(
				self.handle,
				vk::PipelineStageFlags::TRANSFER,
				vk::PipelineStageFlags::ALL_COMMANDS,
				vk::DependencyFlags::empty(),
				&[],
				&[],
				&[to_shader],
			);
		}
	}

	fn blit_image(&mut self, src: &dyn Image2, dst: &dyn Image2, region: ImageBlitRegion, filter: SamplerFilter) {
		let src_vk = src.as_any().downcast_ref::<VkImage2>().expect("Invalid Image2 backend type");
		let dst_vk = dst.as_any().downcast_ref::<VkImage2>().expect("Invalid Image2 backend type");
		let blit = vk::ImageBlit::default()
			.src_subresource(vk::ImageSubresourceLayers {
				aspect_mask: vk::ImageAspectFlags::COLOR,
				mip_level: region.src_mip_level,
				base_array_layer: region.src_array_layer,
				layer_count: region.layer_count,
			})
			.src_offsets([
				vk::Offset3D {
					x: region.src_bounds[0].0,
					y: region.src_bounds[0].1,
					z: 0,
				},
				vk::Offset3D {
					x: region.src_bounds[1].0,
					y: region.src_bounds[1].1,
					z: 1,
				},
			])
			.dst_subresource(vk::ImageSubresourceLayers {
				aspect_mask: vk::ImageAspectFlags::COLOR,
				mip_level: region.dst_mip_level,
				base_array_layer: region.dst_array_layer,
				layer_count: region.layer_count,
			})
			.dst_offsets([
				vk::Offset3D {
					x: region.dst_bounds[0].0,
					y: region.dst_bounds[0].1,
					z: 0,
				},
				vk::Offset3D {
					x: region.dst_bounds[1].0,
					y: region.dst_bounds[1].1,
					z: 1,
				},
			]);

		unsafe {
			self.device.cmd_blit_image(
				self.handle,
				src_vk.handle(),
				vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
				dst_vk.handle(),
				vk::ImageLayout::TRANSFER_DST_OPTIMAL,
				&[blit],
				to_vk_filter(filter),
			);
		}
	}

	fn reset_query_pool(&mut self, pool: &dyn QueryPool, first: u32, count: u32) {
		let vk_pool = pool.as_any().downcast_ref::<VkQueryPool>().expect("Invalid QueryPool backend type");
		unsafe {
			self.device.cmd_reset_query_pool(self.handle, vk_pool.handle(), first, count);
		}
	}

	fn write_timestamp(&mut self, pool: &dyn QueryPool, stage: PipelineStage, query_index: u32) {
		let vk_pool = pool.as_any().downcast_ref::<VkQueryPool>().expect("Invalid QueryPool backend type");
		unsafe {
			self
				.device
				.cmd_write_timestamp(self.handle, to_vk_pipeline_stage1(stage), vk_pool.handle(), query_index);
		}
	}

	fn begin_debug_label(&mut self, name: &str, color: [f32; 4]) {
		if let Some(du) = &self.compat.debug_utils_device
			&& let Ok(c_name) = CString::new(name)
		{
			let info = vk::DebugUtilsLabelEXT::default().label_name(&c_name).color(color);
			unsafe {
				du.cmd_begin_debug_utils_label(self.handle, &info);
			}
		}
	}

	fn end_debug_label(&mut self) {
		if let Some(du) = &self.compat.debug_utils_device {
			unsafe {
				du.cmd_end_debug_utils_label(self.handle);
			}
		}
	}

	fn insert_debug_label(&mut self, name: &str, color: [f32; 4]) {
		if let Some(du) = &self.compat.debug_utils_device
			&& let Ok(c_name) = CString::new(name)
		{
			let info = vk::DebugUtilsLabelEXT::default().label_name(&c_name).color(color);
			unsafe {
				du.cmd_insert_debug_utils_label(self.handle, &info);
			}
		}
	}
}

impl RecordGraphics for VkCommand {
	fn set_viewport(&mut self, x: f32, y: f32, width: f32, height: f32, min_depth: f32, max_depth: f32) {
		// Flip viewport height (Vulkan 1.1 maintenance1) so Vulkan shares Y-up NDC with DX12.
		let viewport = vk::Viewport {
			x,
			y: y + height,
			width,
			height: -height,
			min_depth,
			max_depth,
		};
		unsafe {
			self.device.cmd_set_viewport(self.handle, 0, &[viewport]);
		}
	}

	fn set_scissor(&mut self, x: i32, y: i32, width: u32, height: u32) {
		let scissor = vk::Rect2D {
			offset: vk::Offset2D { x, y },
			extent: vk::Extent2D { width, height },
		};
		unsafe {
			self.device.cmd_set_scissor(self.handle, 0, &[scissor]);
		}
	}

	fn bind_pipeline(&mut self, pipeline: &dyn PipelineGraphics) {
		let vk_pipe = pipeline
			.as_any()
			.downcast_ref::<VkPipelineGraphics>()
			.expect("Invalid PipelineGraphics backend type");

		self.current_pipeline_layout = vk_pipe.layout();
		unsafe {
			self
				.device
				.cmd_bind_pipeline(self.handle, vk::PipelineBindPoint::GRAPHICS, vk_pipe.handle());
			if let Some(set) = vk_pipe.descriptor_set() {
				self
					.device
					.cmd_bind_descriptor_sets(self.handle, vk::PipelineBindPoint::GRAPHICS, vk_pipe.layout(), 0, &[set], &[]);
			}
		}
	}

	fn bind_descriptor_heap(
		&mut self,
		_resource_heap: Option<&dyn Buffer>,
		_sampler_heap: Option<&dyn Buffer>,
		_resource_size: u64,
		_sampler_size: u64,
	) {
	}

	fn push_constant_bytes(&mut self, stage: ShaderStage, offset: u32, bytes: &[u8]) {
		self.push_constant_impl(stage, offset, bytes);
	}

	fn bind_index_buffer(&mut self, buffer: &dyn Buffer, offset: u64, index_type: IndexType) {
		let vk_buf = buffer.as_any().downcast_ref::<VkBuffer>().expect("Invalid Buffer backend type");

		unsafe {
			self
				.device
				.cmd_bind_index_buffer(self.handle, vk_buf.handle(), offset, to_vk_index_type(index_type));
		}
	}

	fn draw(&mut self, vertex_count: u32, instance_count: u32, first_vertex: u32, first_instance: u32) {
		unsafe {
			self
				.device
				.cmd_draw(self.handle, vertex_count, instance_count, first_vertex, first_instance);
		}
	}

	fn draw_indexed(&mut self, index_count: u32, instance_count: u32, first_index: u32, vertex_offset: i32, first_instance: u32) {
		unsafe {
			self
				.device
				.cmd_draw_indexed(self.handle, index_count, instance_count, first_index, vertex_offset, first_instance);
		}
	}

	fn draw_indirect(&mut self, buffer: &dyn Buffer, offset: u64, draw_count: u32, stride: u32) {
		let vk_buf = buffer.as_any().downcast_ref::<VkBuffer>().expect("Invalid Buffer backend type");
		unsafe {
			self
				.device
				.cmd_draw_indirect(self.handle, vk_buf.handle(), offset, draw_count, stride);
		}
	}

	fn draw_indexed_indirect(&mut self, buffer: &dyn Buffer, offset: u64, draw_count: u32, stride: u32) {
		let vk_buf = buffer.as_any().downcast_ref::<VkBuffer>().expect("Invalid Buffer backend type");
		unsafe {
			self
				.device
				.cmd_draw_indexed_indirect(self.handle, vk_buf.handle(), offset, draw_count, stride);
		}
	}

	fn draw_indexed_indirect_count(
		&mut self,
		buffer: &dyn Buffer,
		offset: u64,
		count_buffer: &dyn Buffer,
		count_offset: u64,
		max_draw_count: u32,
		stride: u32,
	) {
		let vk_buf = buffer.as_any().downcast_ref::<VkBuffer>().expect("Invalid Buffer backend type");
		let vk_cnt = count_buffer
			.as_any()
			.downcast_ref::<VkBuffer>()
			.expect("Invalid Buffer backend type");
		unsafe {
			self.device.cmd_draw_indexed_indirect_count(
				self.handle,
				vk_buf.handle(),
				offset,
				vk_cnt.handle(),
				count_offset,
				max_draw_count,
				stride,
			);
		}
	}
}

impl RecordCompute for VkCommand {
	fn bind_pipeline(&mut self, pipeline: &dyn PipelineCompute) {
		let vk_pipe = pipeline
			.as_any()
			.downcast_ref::<VkPipelineCompute>()
			.expect("Invalid PipelineCompute backend type");

		self.current_pipeline_layout = vk_pipe.layout();
		unsafe {
			self
				.device
				.cmd_bind_pipeline(self.handle, vk::PipelineBindPoint::COMPUTE, vk_pipe.handle());
			if let Some(set) = vk_pipe.descriptor_set() {
				self
					.device
					.cmd_bind_descriptor_sets(self.handle, vk::PipelineBindPoint::COMPUTE, vk_pipe.layout(), 0, &[set], &[]);
			}
		}
	}

	fn bind_descriptor_heap(
		&mut self,
		_resource_heap: Option<&dyn Buffer>,
		_sampler_heap: Option<&dyn Buffer>,
		_resource_size: u64,
		_sampler_size: u64,
	) {
	}

	fn push_constant_bytes(&mut self, stage: ShaderStage, offset: u32, bytes: &[u8]) {
		self.push_constant_impl(stage, offset, bytes);
	}

	fn dispatch(&mut self, group_count_x: u32, group_count_y: u32, group_count_z: u32) {
		unsafe {
			self.device.cmd_dispatch(self.handle, group_count_x, group_count_y, group_count_z);
		}
	}

	fn dispatch_indirect(&mut self, buffer: &dyn Buffer, offset: u64) {
		let vk_buf = buffer.as_any().downcast_ref::<VkBuffer>().expect("Invalid Buffer backend type");
		unsafe {
			self.device.cmd_dispatch_indirect(self.handle, vk_buf.handle(), offset);
		}
	}

	fn barrier(&mut self) {
		let memory_barrier = vk::MemoryBarrier2::default()
			.src_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
			.src_access_mask(vk::AccessFlags2::SHADER_WRITE)
			.dst_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER | vk::PipelineStageFlags2::FRAGMENT_SHADER)
			.dst_access_mask(vk::AccessFlags2::SHADER_READ | vk::AccessFlags2::SHADER_WRITE);

		cmd_barriers(
			&self.device,
			self.handle,
			&self.compat,
			&[memory_barrier],
			&[],
			vk::DependencyFlags::empty(),
		);
	}
}
