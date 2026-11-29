/*
	This file is part of QAOS

	This file is licensed under the GNU General Public License version 3 (GPL3).

	You should have received a copy of the GNU General Public License
	along with QAOS. If not, see <https://www.gnu.org/licenses/>.

	Copyright (c) 2025-2026 by Kadir Aydın.
*/


use std::sync::Arc;
use ash::vk;

use mochi_math::Vec4;
use mochi_rhi::{
	Buffer, Command, CommandState, IndexType, PipelineCompute, PipelineGraphics, RecordCompute, RecordGraphics, RenderTarget, ShaderStage,
};

use crate::command::cmd_barriers;
use crate::convert::{to_vk_index_type, to_vk_shader_stage};
use crate::manager::DeviceCompat;
use crate::object::VkBuffer;
use crate::pipeline::{VkPipelineCompute, VkPipelineGraphics};
use crate::render_pass_cache::{FramebufferKey, RenderPassKey};
use crate::render_target::VkRenderTarget;


pub struct VkCommand {
	device: ash::Device,
	handle: vk::CommandBuffer,
	state: CommandState,
	current_pipeline_layout: vk::PipelineLayout,
	compat: Arc<DeviceCompat>,
}

unsafe impl Send for VkCommand {}
unsafe impl Sync for VkCommand {}

impl VkCommand {
	pub fn new(device: &ash::Device, handle: vk::CommandBuffer, compat: Arc<DeviceCompat>) -> Self {
		Self {
			device: device.clone(),
			handle,
			state: CommandState::Initial,
			current_pipeline_layout: vk::PipelineLayout::null(),
			compat,
		}
	}

	pub fn handle(&self) -> vk::CommandBuffer {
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

	fn begin_graphics(&mut self, target: &dyn RenderTarget, clear_color: Option<Vec4<f32>>) -> &mut dyn RecordGraphics {
		let target = target
			.as_any()
			.downcast_ref::<VkRenderTarget>()
			.expect("Invalid RenderTarget backend type");

		let is_clear = clear_color.is_some();
		let clear_rgba = clear_color.map(|c| [c.x, c.y, c.z, c.w]).unwrap_or([0.0; 4]);

		let depth_layout = if self.compat.caps.use_dynamic_rendering() {
			vk::ImageLayout::DEPTH_ATTACHMENT_OPTIMAL
		} else {
			vk::ImageLayout::DEPTH_STENCIL_ATTACHMENT_OPTIMAL
		};

		let old_color_layout = if is_clear {
			vk::ImageLayout::UNDEFINED
		} else {
			target.final_layout
		};
		let old_depth_layout = if is_clear { vk::ImageLayout::UNDEFINED } else { depth_layout };

		// 1. Image barriers: Color -> COLOR_ATTACHMENT_OPTIMAL, Depth -> depth_layout
		let mut barriers = Vec::with_capacity(4);

		if target.color_image != vk::Image::null() {
			barriers.push(
				vk::ImageMemoryBarrier2::default()
					.src_stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT | vk::PipelineStageFlags2::FRAGMENT_SHADER)
					.src_access_mask(vk::AccessFlags2::COLOR_ATTACHMENT_WRITE | vk::AccessFlags2::SHADER_READ)
					.dst_stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT)
					.dst_access_mask(vk::AccessFlags2::COLOR_ATTACHMENT_READ | vk::AccessFlags2::COLOR_ATTACHMENT_WRITE)
					.old_layout(old_color_layout)
					.new_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
					.image(target.color_image)
					.subresource_range(
						vk::ImageSubresourceRange::default()
							.aspect_mask(vk::ImageAspectFlags::COLOR)
							.base_mip_level(0)
							.level_count(1)
							.base_array_layer(0)
							.layer_count(1),
					),
			);
		}

		if target.resolve_image != vk::Image::null() {
			barriers.push(
				vk::ImageMemoryBarrier2::default()
					.src_stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT)
					.src_access_mask(vk::AccessFlags2::NONE)
					.dst_stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT)
					.dst_access_mask(vk::AccessFlags2::COLOR_ATTACHMENT_WRITE)
					.old_layout(vk::ImageLayout::UNDEFINED)
					.new_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
					.image(target.resolve_image)
					.subresource_range(
						vk::ImageSubresourceRange::default()
							.aspect_mask(vk::ImageAspectFlags::COLOR)
							.base_mip_level(0)
							.level_count(1)
							.base_array_layer(0)
							.layer_count(1),
					),
			);
		}

		if target.depth_image != vk::Image::null() {
			barriers.push(
				vk::ImageMemoryBarrier2::default()
					.src_stage_mask(
						vk::PipelineStageFlags2::EARLY_FRAGMENT_TESTS
							| vk::PipelineStageFlags2::LATE_FRAGMENT_TESTS
							| vk::PipelineStageFlags2::FRAGMENT_SHADER,
					)
					.src_access_mask(vk::AccessFlags2::DEPTH_STENCIL_ATTACHMENT_WRITE | vk::AccessFlags2::SHADER_READ)
					.dst_stage_mask(vk::PipelineStageFlags2::EARLY_FRAGMENT_TESTS | vk::PipelineStageFlags2::LATE_FRAGMENT_TESTS)
					.dst_access_mask(vk::AccessFlags2::DEPTH_STENCIL_ATTACHMENT_READ | vk::AccessFlags2::DEPTH_STENCIL_ATTACHMENT_WRITE)
					.old_layout(old_depth_layout)
					.new_layout(depth_layout)
					.image(target.depth_image)
					.subresource_range(
						vk::ImageSubresourceRange::default()
							.aspect_mask(vk::ImageAspectFlags::DEPTH)
							.base_mip_level(0)
							.level_count(1)
							.base_array_layer(0)
							.layer_count(1),
					),
			);
		}

		if target.resolve_depth_image != vk::Image::null() {
			barriers.push(
				vk::ImageMemoryBarrier2::default()
					.src_stage_mask(
						vk::PipelineStageFlags2::EARLY_FRAGMENT_TESTS
							| vk::PipelineStageFlags2::LATE_FRAGMENT_TESTS
							| vk::PipelineStageFlags2::FRAGMENT_SHADER,
					)
					.src_access_mask(vk::AccessFlags2::DEPTH_STENCIL_ATTACHMENT_WRITE | vk::AccessFlags2::SHADER_READ)
					.dst_stage_mask(vk::PipelineStageFlags2::EARLY_FRAGMENT_TESTS | vk::PipelineStageFlags2::LATE_FRAGMENT_TESTS)
					.dst_access_mask(vk::AccessFlags2::DEPTH_STENCIL_ATTACHMENT_WRITE)
					.old_layout(vk::ImageLayout::UNDEFINED)
					.new_layout(depth_layout)
					.image(target.resolve_depth_image)
					.subresource_range(
						vk::ImageSubresourceRange::default()
							.aspect_mask(vk::ImageAspectFlags::DEPTH)
							.base_mip_level(0)
							.level_count(1)
							.base_array_layer(0)
							.layer_count(1),
					),
			);
		}

		cmd_barriers(
			&self.device,
			self.handle,
			&self.compat,
			&[],
			&barriers,
			vk::DependencyFlags::BY_REGION,
		);

		// 2. Begin Rendering
		let is_depth_only = target.color_image == vk::Image::null();
		let render_area = vk::Rect2D {
			offset: vk::Offset2D { x: 0, y: 0 },
			extent: target.extent,
		};

		let load_op = if is_clear {
			vk::AttachmentLoadOp::CLEAR
		} else {
			vk::AttachmentLoadOp::LOAD
		};

		if self.compat.caps.use_dynamic_rendering() {
			let color_attachments = if !is_depth_only {
				let clear_val = vk::ClearValue {
					color: vk::ClearColorValue { float32: clear_rgba },
				};

				let has_resolve = target.resolve_view != vk::ImageView::null();
				let mut color_attachment = vk::RenderingAttachmentInfo::default()
					.image_view(target.color_view)
					.image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
					.load_op(load_op)
					.store_op(if has_resolve {
						vk::AttachmentStoreOp::DONT_CARE
					} else {
						vk::AttachmentStoreOp::STORE
					})
					.clear_value(clear_val);

				if has_resolve {
					color_attachment = color_attachment
						.resolve_mode(vk::ResolveModeFlags::AVERAGE)
						.resolve_image_view(target.resolve_view)
						.resolve_image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL);
				}

				vec![color_attachment]
			} else {
				Vec::new()
			};

			let has_depth_resolve = target.resolve_depth_view != vk::ImageView::null();
			let depth_store_op = if is_depth_only || (!has_depth_resolve && target.final_layout == vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL) {
				vk::AttachmentStoreOp::STORE
			} else {
				vk::AttachmentStoreOp::DONT_CARE
			};

			let mut depth_attachment = vk::RenderingAttachmentInfo::default()
				.image_view(target.depth_view)
				.image_layout(depth_layout)
				.load_op(load_op)
				.store_op(depth_store_op)
				.clear_value(vk::ClearValue {
					depth_stencil: vk::ClearDepthStencilValue { depth: 1.0, stencil: 0 },
				});

			if has_depth_resolve {
				depth_attachment = depth_attachment
					.resolve_mode(vk::ResolveModeFlags::SAMPLE_ZERO)
					.resolve_image_view(target.resolve_depth_view)
					.resolve_image_layout(depth_layout);
			}

			let mut rendering_info = vk::RenderingInfo::default()
				.render_area(render_area)
				.layer_count(1)
				.color_attachments(&color_attachments);

			if target.depth_image != vk::Image::null() {
				rendering_info = rendering_info.depth_attachment(&depth_attachment);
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
			let rp_key = RenderPassKey::for_target(target, is_clear);
			let render_pass = self
				.compat
				.render_pass_cache
				.get_or_create_render_pass(&self.device, rp_key)
				.expect("Failed to get/create fallback render pass");
			let fb_key = FramebufferKey {
				render_pass,
				color_view: if is_depth_only { vk::ImageView::null() } else { target.color_view },
				resolve_view: if is_depth_only {
					vk::ImageView::null()
				} else {
					target.resolve_view
				},
				depth_view: if target.depth_image != vk::Image::null() {
					target.depth_view
				} else {
					vk::ImageView::null()
				},
				width: target.extent.width,
				height: target.extent.height,
			};
			let framebuffer = self
				.compat
				.render_pass_cache
				.get_or_create_framebuffer(&self.device, fb_key)
				.expect("Failed to get/create fallback framebuffer");

			let mut clear_values = Vec::with_capacity(3);
			if !is_depth_only {
				clear_values.push(vk::ClearValue {
					color: vk::ClearColorValue { float32: clear_rgba },
				});
				if target.resolve_view != vk::ImageView::null() {
					clear_values.push(vk::ClearValue {
						color: vk::ClearColorValue { float32: [0.0; 4] },
					});
				}
			}
			if target.depth_image != vk::Image::null() {
				clear_values.push(vk::ClearValue {
					depth_stencil: vk::ClearDepthStencilValue { depth: 1.0, stencil: 0 },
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
		let is_depth_only = target.color_image == vk::Image::null();

		if !is_depth_only {
			let present_image = if target.resolve_image != vk::Image::null() {
				target.resolve_image
			} else {
				target.color_image
			};

			let (dst_stage, dst_access) = if target.final_layout == vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL {
				(vk::PipelineStageFlags2::FRAGMENT_SHADER, vk::AccessFlags2::SHADER_READ)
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
							.base_mip_level(0)
							.level_count(1)
							.base_array_layer(0)
							.layer_count(1),
					),
			);
		}

		let depth_image_to_transition = if target.resolve_depth_image != vk::Image::null() {
			target.resolve_depth_image
		} else {
			target.depth_image
		};

		if depth_image_to_transition != vk::Image::null() && (is_depth_only || target.final_layout == vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
		{
			barriers.push(
				vk::ImageMemoryBarrier2::default()
					.src_stage_mask(vk::PipelineStageFlags2::LATE_FRAGMENT_TESTS)
					.src_access_mask(vk::AccessFlags2::DEPTH_STENCIL_ATTACHMENT_WRITE)
					.dst_stage_mask(vk::PipelineStageFlags2::FRAGMENT_SHADER)
					.dst_access_mask(vk::AccessFlags2::SHADER_READ)
					.old_layout(depth_layout)
					.new_layout(target.final_layout)
					.image(depth_image_to_transition)
					.subresource_range(
						vk::ImageSubresourceRange::default()
							.aspect_mask(vk::ImageAspectFlags::DEPTH)
							.base_mip_level(0)
							.level_count(1)
							.base_array_layer(0)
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
}

impl RecordGraphics for VkCommand {
	fn set_viewport(&mut self, x: f32, y: f32, width: f32, height: f32, min_depth: f32, max_depth: f32) {
		let viewport = vk::Viewport {
			x,
			y,
			width,
			height,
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
