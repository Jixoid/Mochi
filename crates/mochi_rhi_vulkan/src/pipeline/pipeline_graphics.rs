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
	Format, FrontFace, MsaaSamples, PipelineGraphics, PipelineGraphicsBuilder, PolygonMode, PrimitiveTopology, RhiError, RhiResult,
};

use crate::convert::{
	to_vk_blend_factor, to_vk_blend_op, to_vk_color_write_mask, to_vk_compare_op, to_vk_cull_mode, to_vk_format, to_vk_front_face,
	to_vk_polygon_mode, to_vk_primitive_topology, to_vk_sample_count, to_vk_shader_stage, to_vk_stencil_op_state,
};
use crate::manager::DeviceCompat;
use crate::pipeline::{VkPipelineLayout, VkShader};
use crate::render_pass_cache::RenderPassKey;


pub(crate) struct PipelineGraphicsInner {
	device: ash::Device,
	handle: vk::Pipeline,
	layout: VkPipelineLayout,
	descriptor_set: Option<vk::DescriptorSet>,
}

unsafe impl Send for PipelineGraphicsInner {}
unsafe impl Sync for PipelineGraphicsInner {}

impl Drop for PipelineGraphicsInner {
	fn drop(&mut self) {
		if self.handle != vk::Pipeline::null() {
			unsafe {
				self.device.destroy_pipeline(self.handle, None);
			}
			self.handle = vk::Pipeline::null();
		}
	}
}

#[derive(Clone)]
pub(crate) struct VkPipelineGraphics {
	inner: Arc<PipelineGraphicsInner>,
}

unsafe impl Send for VkPipelineGraphics {}
unsafe impl Sync for VkPipelineGraphics {}

impl VkPipelineGraphics {
	pub(crate) fn create(
		device: &ash::Device,
		compat: &DeviceCompat,
		descriptor_set: Option<vk::DescriptorSet>,
		desc: PipelineGraphicsBuilder<'_>,
	) -> RhiResult<Self> {
		let layout = desc
			.layout
			.as_any()
			.downcast_ref::<VkPipelineLayout>()
			.ok_or_else(|| RhiError::PipelineCreation("Invalid PipelineLayout backend type".into()))?
			.clone();

		let mut shaders = Vec::with_capacity(desc.shaders.len());
		for sh in &desc.shaders {
			let vk_sh = sh
				.as_any()
				.downcast_ref::<VkShader>()
				.ok_or_else(|| RhiError::PipelineCreation("Invalid Shader backend type".into()))?;
			shaders.push(vk_sh);
		}

		let polymode = desc.polymode.unwrap_or(PolygonMode::Fill);
		let topology = desc.topology.unwrap_or(PrimitiveTopology::TriangleList);
		let front_face = desc.front_face.unwrap_or(FrontFace::CounterClockwise);
		let samples = desc.samples.unwrap_or(MsaaSamples::Off);
		let depth_format = desc.depth.map(|d| d.format).unwrap_or(Format::Undefined);

		let mut c_entries = Vec::with_capacity(shaders.len());
		for sh in &shaders {
			let c_entry = CString::new(sh.entry()).map_err(|e| RhiError::PipelineCreation(format!("Invalid shader entry name: {e}")))?;
			c_entries.push(c_entry);
		}

		let mut shader_stages = Vec::with_capacity(shaders.len());
		for (i, sh) in shaders.iter().enumerate() {
			let stage_info = vk::PipelineShaderStageCreateInfo::default()
				.stage(to_vk_shader_stage(sh.stage()))
				.module(sh.handle())
				.name(&c_entries[i]);
			shader_stages.push(stage_info);
		}

		let dynamic_states = [vk::DynamicState::VIEWPORT, vk::DynamicState::SCISSOR];
		let dynamic_state = vk::PipelineDynamicStateCreateInfo::default().dynamic_states(&dynamic_states);

		let vertex_input = vk::PipelineVertexInputStateCreateInfo::default();

		let input_assembly = vk::PipelineInputAssemblyStateCreateInfo::default()
			.topology(to_vk_primitive_topology(topology))
			.primitive_restart_enable(false);

		let viewport_state = vk::PipelineViewportStateCreateInfo::default().viewport_count(1).scissor_count(1);

		let cull_mode = match desc.cull_mode {
			Some(c) => to_vk_cull_mode(c),
			None => {
				if depth_format == Format::Undefined
					|| matches!(
						topology,
						PrimitiveTopology::LineList | PrimitiveTopology::LineStrip | PrimitiveTopology::PointList
					) {
					vk::CullModeFlags::NONE
				} else {
					vk::CullModeFlags::BACK
				}
			}
		};

		let depth_clamp_enable = desc.depth.is_some_and(|d| d.depth_clamp) && compat.caps.has_depth_clamp;
		let (depth_bias_enable, depth_bias_constant, depth_bias_slope, depth_bias_clamp) = match desc.depth.and_then(|d| d.bias) {
			Some(bias) => (true, bias.constant_factor, bias.slope_factor, bias.clamp),
			None => (false, 0.0, 0.0, 0.0),
		};

		let rasterizer = vk::PipelineRasterizationStateCreateInfo::default()
			.depth_clamp_enable(depth_clamp_enable)
			.rasterizer_discard_enable(false)
			.polygon_mode(to_vk_polygon_mode(polymode))
			.cull_mode(cull_mode)
			.front_face(to_vk_front_face(front_face))
			.depth_bias_enable(depth_bias_enable)
			.depth_bias_constant_factor(depth_bias_constant)
			.depth_bias_slope_factor(depth_bias_slope)
			.depth_bias_clamp(depth_bias_clamp)
			.line_width(1.0);

		let multisampling = vk::PipelineMultisampleStateCreateInfo::default()
			.sample_shading_enable(false)
			.rasterization_samples(to_vk_sample_count(samples))
			.alpha_to_coverage_enable(desc.alpha_to_coverage);

		let mut depth_stencil = match desc.depth {
			Some(d) if d.format != Format::Undefined => vk::PipelineDepthStencilStateCreateInfo::default()
				.depth_test_enable(d.test_enable)
				.depth_write_enable(d.write_enable)
				.depth_compare_op(to_vk_compare_op(d.compare_op))
				.depth_bounds_test_enable(false),
			_ => vk::PipelineDepthStencilStateCreateInfo::default()
				.depth_test_enable(false)
				.depth_write_enable(false)
				.depth_compare_op(vk::CompareOp::ALWAYS)
				.depth_bounds_test_enable(false),
		};

		depth_stencil = match desc.stencil {
			Some(s) => depth_stencil
				.stencil_test_enable(true)
				.front(to_vk_stencil_op_state(s.front))
				.back(to_vk_stencil_op_state(s.back)),
			None => depth_stencil.stencil_test_enable(false),
		};

		let color_formats: Vec<vk::Format> = desc
			.color_targets
			.iter()
			.filter(|ct| ct.format != Format::Undefined)
			.map(|ct| to_vk_format(ct.format))
			.collect();

		let color_attachments: Vec<vk::PipelineColorBlendAttachmentState> = desc
			.color_targets
			.iter()
			.filter(|ct| ct.format != Format::Undefined)
			.map(|ct| {
				let b = ct.blend;
				vk::PipelineColorBlendAttachmentState::default()
					.color_write_mask(to_vk_color_write_mask(b.write_mask))
					.blend_enable(b.enable)
					.src_color_blend_factor(to_vk_blend_factor(b.src_color))
					.dst_color_blend_factor(to_vk_blend_factor(b.dst_color))
					.color_blend_op(to_vk_blend_op(b.color_op))
					.src_alpha_blend_factor(to_vk_blend_factor(b.src_alpha))
					.dst_alpha_blend_factor(to_vk_blend_factor(b.dst_alpha))
					.alpha_blend_op(to_vk_blend_op(b.alpha_op))
			})
			.collect();

		let color_blending = vk::PipelineColorBlendStateCreateInfo::default()
			.logic_op_enable(false)
			.attachments(&color_attachments);

		let vk_color_fmt = color_formats.first().copied().unwrap_or(vk::Format::UNDEFINED);
		let vk_depth_fmt = to_vk_format(depth_format);
		let vk_samples = to_vk_sample_count(samples);

		let mut rendering_info = vk::PipelineRenderingCreateInfo::default()
			.color_attachment_formats(&color_formats)
			.depth_attachment_format(vk_depth_fmt);

		if matches!(depth_format, Format::Depth24Stencil8 | Format::Depth32fStencil8) {
			rendering_info = rendering_info.stencil_attachment_format(vk_depth_fmt);
		}

		let mut pipeline_info = vk::GraphicsPipelineCreateInfo::default()
			.stages(&shader_stages)
			.vertex_input_state(&vertex_input)
			.input_assembly_state(&input_assembly)
			.viewport_state(&viewport_state)
			.rasterization_state(&rasterizer)
			.multisample_state(&multisampling)
			.depth_stencil_state(&depth_stencil)
			.color_blend_state(&color_blending)
			.dynamic_state(&dynamic_state)
			.layout(layout.handle());

		if compat.caps.use_dynamic_rendering() {
			pipeline_info = pipeline_info.push_next(&mut rendering_info);
		} else {
			let rp_key = RenderPassKey::for_pipeline(vk_color_fmt, vk_depth_fmt, vk_samples);
			let render_pass = compat.render_pass_cache.get_or_create_render_pass(device, rp_key)?;
			pipeline_info = pipeline_info.render_pass(render_pass).subpass(0);
		}

		let pipelines = unsafe {
			device
				.create_graphics_pipelines(vk::PipelineCache::null(), &[pipeline_info], None)
				.map_err(|(_, e)| RhiError::PipelineCreation(format!("Failed to create graphics pipeline: {e}")))?
		};

		Ok(Self {
			inner: Arc::new(PipelineGraphicsInner {
				device: device.clone(),
				handle: pipelines[0],
				layout,
				descriptor_set,
			}),
		})
	}

	pub(crate) fn handle(&self) -> vk::Pipeline {
		self.inner.handle
	}

	pub(crate) fn layout(&self) -> vk::PipelineLayout {
		self.inner.layout.handle()
	}

	pub(crate) fn descriptor_set(&self) -> Option<vk::DescriptorSet> {
		self.inner.descriptor_set
	}
}

impl PipelineGraphics for VkPipelineGraphics {}
