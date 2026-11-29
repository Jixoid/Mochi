/*
	This file is part of QAOS

	This file is licensed under the GNU General Public License version 3 (GPL3).

	You should have received a copy of the GNU General Public License
	along with QAOS. If not, see <https://www.gnu.org/licenses/>.

	Copyright (c) 2025-2026 by Kadir Aydın.
*/


use std::ffi::CString;
use std::sync::Arc;
use ash::vk;

use mochi_rhi::{Format, MsaaSamples, PipelineGraphics, PipelineGraphicsBuilder, PolygonMode, PrimitiveTopology, RhiError, RhiResult};

use crate::convert::{to_vk_cull_mode, to_vk_format, to_vk_polygon_mode, to_vk_primitive_topology, to_vk_sample_count, to_vk_shader_stage};
use crate::manager::DeviceCompat;
use crate::pipeline::{VkPipelineLayout, VkShader};
use crate::render_pass_cache::RenderPassKey;


pub struct PipelineGraphicsInner {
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
pub struct VkPipelineGraphics {
	inner: Arc<PipelineGraphicsInner>,
}

unsafe impl Send for VkPipelineGraphics {}
unsafe impl Sync for VkPipelineGraphics {}

impl VkPipelineGraphics {
	pub fn create(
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
		let color_format = desc.color_format.unwrap_or(Format::Undefined);
		let depth_format = desc.depth_format.unwrap_or(Format::Undefined);
		let blend_enable = desc.blend_enable.unwrap_or(false);
		let depth_write = desc.depth_write.unwrap_or(true);
		let samples = desc.samples.unwrap_or(MsaaSamples::Off);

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

		let is_depth_only = color_format == Format::Undefined;
		let (depth_bias_enable, depth_bias_constant, depth_bias_slope) = if is_depth_only { (true, 1.25, 1.75) } else { (false, 0.0, 0.0) };

		let rasterizer = vk::PipelineRasterizationStateCreateInfo::default()
			.depth_clamp_enable(is_depth_only && compat.caps.has_depth_clamp)
			.rasterizer_discard_enable(false)
			.polygon_mode(to_vk_polygon_mode(polymode))
			.cull_mode(cull_mode)
			.front_face(vk::FrontFace::COUNTER_CLOCKWISE)
			.depth_bias_enable(depth_bias_enable)
			.depth_bias_constant_factor(depth_bias_constant)
			.depth_bias_slope_factor(depth_bias_slope)
			.line_width(1.0);

		let multisampling = vk::PipelineMultisampleStateCreateInfo::default()
			.sample_shading_enable(false)
			.rasterization_samples(to_vk_sample_count(samples));

		let has_depth = depth_format != Format::Undefined;
		let depth_stencil = vk::PipelineDepthStencilStateCreateInfo::default()
			.depth_test_enable(has_depth)
			.depth_write_enable(has_depth && depth_write)
			.depth_compare_op(if has_depth {
				vk::CompareOp::LESS_OR_EQUAL
			} else {
				vk::CompareOp::ALWAYS
			})
			.depth_bounds_test_enable(false)
			.stencil_test_enable(false);

		let color_blend_attachment = if blend_enable {
			vk::PipelineColorBlendAttachmentState::default()
				.color_write_mask(vk::ColorComponentFlags::RGBA)
				.blend_enable(true)
				.src_color_blend_factor(vk::BlendFactor::SRC_ALPHA)
				.dst_color_blend_factor(vk::BlendFactor::ONE_MINUS_SRC_ALPHA)
				.color_blend_op(vk::BlendOp::ADD)
				.src_alpha_blend_factor(vk::BlendFactor::ONE)
				.dst_alpha_blend_factor(vk::BlendFactor::ONE_MINUS_SRC_ALPHA)
				.alpha_blend_op(vk::BlendOp::ADD)
		} else {
			vk::PipelineColorBlendAttachmentState::default()
				.color_write_mask(vk::ColorComponentFlags::RGBA)
				.blend_enable(false)
		};

		let color_formats = if !is_depth_only {
			vec![to_vk_format(color_format)]
		} else {
			Vec::new()
		};

		let color_attachments = if !is_depth_only { vec![color_blend_attachment] } else { Vec::new() };

		let color_blending = vk::PipelineColorBlendStateCreateInfo::default()
			.logic_op_enable(false)
			.attachments(&color_attachments);

		let vk_color_fmt = to_vk_format(color_format);
		let vk_depth_fmt = to_vk_format(depth_format);
		let vk_samples = to_vk_sample_count(samples);

		let mut rendering_info = vk::PipelineRenderingCreateInfo::default()
			.color_attachment_formats(&color_formats)
			.depth_attachment_format(vk_depth_fmt);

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

	pub fn handle(&self) -> vk::Pipeline {
		self.inner.handle
	}

	pub fn layout(&self) -> vk::PipelineLayout {
		self.inner.layout.handle()
	}

	pub fn descriptor_set(&self) -> Option<vk::DescriptorSet> {
		self.inner.descriptor_set
	}
}

impl PipelineGraphics for VkPipelineGraphics {}
