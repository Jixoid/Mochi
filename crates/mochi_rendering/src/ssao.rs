// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::sync::Arc;
use mochi_rhi::{
	self as rhi, BlendState, CompareOp, DepthStateBuilder, Format, PipelineGraphics, PipelineGraphicsBuilder, PipelineLayout,
	PipelineLayoutBuilder, PushConstantSlot, ShaderBuilder, ShaderStage, VT,
};
use crate::AmbientOcclusionSettings;
use crate::graph::GraphTexture;


use crate::shaders::{DEPTH_DOWNSAMPLE_FRAG, FULLSCREEN_VERT, SSAO_BLUR_FRAG, SSAO_FRAG};


#[repr(C)]
#[derive(Copy, Clone, Debug)]
struct SsaoPushConstants {
	scene_address: u64,
	depth_tex_id: u32,
	_pad: u32,
	texel_size: [f32; 2],
	radius: f32,
	bias: f32,
	intensity: f32,
	_pad1: f32,
}

#[repr(C)]
#[derive(Copy, Clone, Debug)]
struct SsaoBlurPushConstants {
	direction_texel: [f32; 2],
	ssao_tex_id: u32,
	depth_tex_id: u32,
}

#[repr(C)]
#[derive(Copy, Clone, Debug)]
struct DepthDownsamplePushConstants {
	src_depth_tex_id: u32,
}

unsafe impl rhi::NoUninit for DepthDownsamplePushConstants {}
unsafe impl rhi::NoUninit for SsaoPushConstants {}
unsafe impl rhi::NoUninit for SsaoBlurPushConstants {}


/// The half-resolution textures of SSAO: the depth it reads, raw occlusion, horizontal blur and the result.
pub struct SsaoTextures<'a> {
	pub depth: &'a GraphTexture,
	pub raw: &'a GraphTexture,
	pub blur_h: &'a GraphTexture,
	pub ao: &'a GraphTexture,
}

pub struct SsaoManager {
	_downsample_layout: Arc<dyn PipelineLayout>,
	downsample_pipeline: Arc<dyn PipelineGraphics>,

	_ssao_layout: Arc<dyn PipelineLayout>,
	ssao_pipeline: Arc<dyn PipelineGraphics>,

	_blur_layout: Arc<dyn PipelineLayout>,
	blur_pipeline: Arc<dyn PipelineGraphics>,

}

impl SsaoManager {
	pub fn new(pipemng: &dyn rhi::PipelineManager, alloc: &dyn rhi::Allocator) -> Self {
		let _ = alloc;
		let fmt = pipemng.shader_format();
		let fs_vert = ShaderBuilder::new(ShaderStage::Vertex, FULLSCREEN_VERT.for_format(fmt), "main")
			.build(pipemng)
			.expect("Failed to create SSAO fullscreen vert shader");

		// Half-resolution copy of the depth prepass
		let downsample_frag = ShaderBuilder::new(ShaderStage::Pixel, DEPTH_DOWNSAMPLE_FRAG.for_format(fmt), "main")
			.build(pipemng)
			.expect("Failed to create depth downsample frag shader");
		let downsample_layout = PipelineLayoutBuilder::new(vec![PushConstantSlot {
			stage: ShaderStage::Pixel,
			types: vec![VT::new(
				std::mem::size_of::<DepthDownsamplePushConstants>() as u64,
				4,
				Format::Undefined,
				1,
			)],
		}])
		.build(pipemng)
		.expect("Failed to create depth downsample layout");
		let downsample_pipeline = PipelineGraphicsBuilder::new(downsample_layout.as_ref(), vec![fs_vert.as_ref(), downsample_frag.as_ref()])
			.depth(DepthStateBuilder::new(Format::Depth32f, true).compare_op(CompareOp::Always).build())
			.build(pipemng)
			.expect("Failed to create depth downsample pipeline");

		// SSAO Evaluation pipeline (R8_UNORM)
		let ssao_frag = ShaderBuilder::new(ShaderStage::Pixel, SSAO_FRAG.for_format(fmt), "main")
			.build(pipemng)
			.expect("Failed to create SSAO frag shader");
		let ssao_layout = PipelineLayoutBuilder::new(vec![PushConstantSlot {
			stage: ShaderStage::Pixel,
			types: vec![VT::new(std::mem::size_of::<SsaoPushConstants>() as u64, 4, Format::Undefined, 1)],
		}])
		.build(pipemng)
		.expect("Failed to create SSAO layout");
		let ssao_pipeline = PipelineGraphicsBuilder::new(ssao_layout.as_ref(), vec![fs_vert.as_ref(), ssao_frag.as_ref()])
			.color_targets(&[rhi::ColorTargetState::new(Format::Norm8U, BlendState::DISABLED)])
			.build(pipemng)
			.expect("Failed to create SSAO pipeline");

		// Separable Bilateral Blur pipeline (R8_UNORM)
		let blur_frag = ShaderBuilder::new(ShaderStage::Pixel, SSAO_BLUR_FRAG.for_format(fmt), "main")
			.build(pipemng)
			.expect("Failed to create SSAO blur frag shader");
		let blur_layout = PipelineLayoutBuilder::new(vec![PushConstantSlot {
			stage: ShaderStage::Pixel,
			types: vec![VT::new(
				std::mem::size_of::<SsaoBlurPushConstants>() as u64,
				4,
				Format::Undefined,
				1,
			)],
		}])
		.build(pipemng)
		.expect("Failed to create SSAO blur layout");
		let blur_pipeline = PipelineGraphicsBuilder::new(blur_layout.as_ref(), vec![fs_vert.as_ref(), blur_frag.as_ref()])
			.color_targets(&[rhi::ColorTargetState::new(Format::Norm8U, BlendState::DISABLED)])
			.build(pipemng)
			.expect("Failed to create SSAO blur pipeline");

		Self {
			_downsample_layout: downsample_layout,
			downsample_pipeline,
			_ssao_layout: ssao_layout,
			ssao_pipeline,
			_blur_layout: blur_layout,
			blur_pipeline,
		}
	}

	pub fn active(settings: &AmbientOcclusionSettings) -> bool {
		settings.enabled && settings.intensity > 0.0
	}

	/// SSAO runs at half resolution.
	pub fn extent(width: u32, height: u32) -> (u32, u32) {
		(width.div_ceil(2).max(1), height.div_ceil(2).max(1))
	}

	/// Copies the full-resolution prepass depth to `half`.
	pub fn record_half_depth(&self, cmd: &mut dyn rhi::Command, device: &dyn rhi::Device, half: &GraphTexture, full_depth_tex_id: u32) {
		let rt = half.render_target(device, Some([1.0; 4]));
		cmd.record_graphics(rt.as_ref(), |pass| {
			pass.set_viewport_and_scissor(half.desc.width, half.desc.height);
			pass.bind_pipeline(self.downsample_pipeline.as_ref());
			let pc = DepthDownsamplePushConstants {
				src_depth_tex_id: full_depth_tex_id,
			};
			pass.push_constant(ShaderStage::Pixel, 0, &pc);
			pass.draw(3, 1, 0, 0);
		});
	}

	/// Records SSAO -> separable depth-aware blur (H + V).
	pub fn record(
		&self,
		cmd: &mut dyn rhi::Command,
		device: &dyn rhi::Device,
		t: SsaoTextures<'_>,
		scene_addr: u64,
		settings: &AmbientOcclusionSettings,
	) {
		let (width, height) = (t.ao.desc.width, t.ao.desc.height);
		let texel_w = 1.0 / width as f32;
		let texel_h = 1.0 / height as f32;

		// SSAO Evaluation Pass
		let raw_rt = t.raw.render_target(device, Some([1.0; 4]));

		cmd.record_graphics(raw_rt.as_ref(), |pass| {
			pass.set_viewport_and_scissor(width, height);
			pass.bind_pipeline(self.ssao_pipeline.as_ref());

			let pc = SsaoPushConstants {
				scene_address: scene_addr,
				depth_tex_id: t.depth.descriptor_id(),
				_pad: 0,
				texel_size: [texel_w, texel_h],
				radius: settings.radius.max(0.01),
				bias: settings.bias.max(0.001),
				intensity: settings.intensity.max(0.01),
				_pad1: 0.0,
			};
			pass.push_constant(ShaderStage::Pixel, 0, &pc);
			pass.draw(3, 1, 0, 0);
		});

		// Bilateral Blur (Horizontal)
		let blur_h_rt = t.blur_h.render_target(device, Some([1.0; 4]));

		cmd.record_graphics(blur_h_rt.as_ref(), |pass| {
			pass.set_viewport_and_scissor(width, height);
			pass.bind_pipeline(self.blur_pipeline.as_ref());

			let pc = SsaoBlurPushConstants {
				direction_texel: [texel_w, 0.0],
				ssao_tex_id: t.raw.descriptor_id(),
				depth_tex_id: t.depth.descriptor_id(),
			};
			pass.push_constant(ShaderStage::Pixel, 0, &pc);
			pass.draw(3, 1, 0, 0);
		});

		// Bilateral Blur (Vertical -> Final)
		let final_rt = t.ao.render_target(device, Some([1.0; 4]));

		cmd.record_graphics(final_rt.as_ref(), |pass| {
			pass.set_viewport_and_scissor(width, height);
			pass.bind_pipeline(self.blur_pipeline.as_ref());

			let pc = SsaoBlurPushConstants {
				direction_texel: [0.0, texel_h],
				ssao_tex_id: t.blur_h.descriptor_id(),
				depth_tex_id: t.depth.descriptor_id(),
			};
			pass.push_constant(ShaderStage::Pixel, 0, &pc);
			pass.draw(3, 1, 0, 0);
		});
	}
}
