// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::sync::Arc;
use mochi_rhi::{
	self as rhi, BlendState, Format, PipelineGraphics, PipelineGraphicsBuilder, PipelineLayout, PipelineLayoutBuilder,
	PushConstantSlot, ShaderBuilder, ShaderStage, VT,
};


use crate::shaders::{FSR3_UPSCALE_FRAG, FULLSCREEN_VERT, TAA_SHARPEN_FRAG};

pub const DEFAULT_FSR_BLEND_FACTOR: f32 = 0.08;
pub const DEFAULT_FSR_SHARPNESS: f32 = 0.25;

#[repr(C)]
#[derive(Copy, Clone, Debug)]
pub struct Fsr3UpscalePushConstants {
	pub render_metrics: [f32; 4],
	pub display_metrics: [f32; 4],
	pub jitter: [f32; 4],
	pub color_tex_id: u32,
	pub velocity_tex_id: u32,
	pub depth_tex_id: u32,
	pub history_tex_id: u32,
	pub has_history: u32,
	pub blend_factor: f32,
	pub _pad0: f32,
	pub _pad1: f32,
}

#[repr(C)]
#[derive(Copy, Clone, Debug)]
pub struct FsrRcasPushConstants {
	pub rt_metrics: [f32; 4],
	pub texture_id: u32,
	pub sharpness: f32,
	pub _pad0: f32,
	pub _pad1: f32,
}

unsafe impl rhi::NoUninit for Fsr3UpscalePushConstants {}
unsafe impl rhi::NoUninit for FsrRcasPushConstants {}

pub struct FsrManager {
	// AMD FSR 3.1 Temporal Super Resolution Upscale pipeline
	pub upscale_pipeline: Arc<dyn PipelineGraphics>,
	pub upscale_layout: Arc<dyn PipelineLayout>,

	// AMD RCAS (Robust Contrast Adaptive Sharpening) pipeline
	pub rcas_pipeline: Arc<dyn PipelineGraphics>,
	pub rcas_layout: Arc<dyn PipelineLayout>,

	pub swapchain_color_format: Format,
	pub blend_factor: f32,
	pub sharpness: f32,
}

impl FsrManager {
	pub fn new(pipemng: &dyn rhi::PipelineManager, alloc: &dyn rhi::Allocator, swapchain_color_format: Format) -> Self {
		let _ = alloc;
		// Pipeline: FSR 3.1 Upscale
		let upscale_vert = ShaderBuilder::new(ShaderStage::Vertex, FULLSCREEN_VERT.for_format(pipemng.shader_format()), "main")
			.build(pipemng)
			.expect("Failed to create FSR upscale vert shader");
		let upscale_frag = ShaderBuilder::new(ShaderStage::Pixel, FSR3_UPSCALE_FRAG.for_format(pipemng.shader_format()), "main")
			.build(pipemng)
			.expect("Failed to create FSR upscale frag shader");
		let upscale_layout = PipelineLayoutBuilder::new(vec![PushConstantSlot {
			stage: ShaderStage::Pixel,
			types: vec![VT::new(
				std::mem::size_of::<Fsr3UpscalePushConstants>() as u64,
				4,
				Format::Undefined,
				1,
			)],
		}])
		.build(pipemng)
		.expect("Failed to create FSR upscale layout");
		let upscale_pipeline = PipelineGraphicsBuilder::new(upscale_layout.as_ref(), vec![upscale_vert.as_ref(), upscale_frag.as_ref()])
			.color_targets(&[rhi::ColorTargetState::new(crate::HDR_COLOR_FORMAT, BlendState::DISABLED)])
			.build(pipemng)
			.expect("Failed to create FSR upscale pipeline");

		// Pipeline: RCAS
		let rcas_vert = ShaderBuilder::new(ShaderStage::Vertex, FULLSCREEN_VERT.for_format(pipemng.shader_format()), "main")
			.build(pipemng)
			.expect("Failed to create FSR RCAS vert shader");
		let rcas_frag = ShaderBuilder::new(ShaderStage::Pixel, TAA_SHARPEN_FRAG.for_format(pipemng.shader_format()), "main")
			.build(pipemng)
			.expect("Failed to create FSR RCAS frag shader");
		let rcas_layout = PipelineLayoutBuilder::new(vec![PushConstantSlot {
			stage: ShaderStage::Pixel,
			types: vec![VT::new(std::mem::size_of::<FsrRcasPushConstants>() as u64, 4, Format::Undefined, 1)],
		}])
		.build(pipemng)
		.expect("Failed to create FSR RCAS layout");
		let rcas_pipeline = PipelineGraphicsBuilder::new(rcas_layout.as_ref(), vec![rcas_vert.as_ref(), rcas_frag.as_ref()])
			.color_targets(&[rhi::ColorTargetState::new(swapchain_color_format, BlendState::DISABLED)])
			.build(pipemng)
			.expect("Failed to create FSR RCAS pipeline");

		Self {
			upscale_pipeline,
			upscale_layout,
			rcas_pipeline,
			rcas_layout,
			swapchain_color_format,
			blend_factor: DEFAULT_FSR_BLEND_FACTOR,
			sharpness: DEFAULT_FSR_SHARPNESS,
		}
	}

	pub fn update_swapchain_format(&mut self, pipemng: &dyn rhi::PipelineManager, swapchain_color_format: Format) {
		if swapchain_color_format == Format::Undefined || self.swapchain_color_format == swapchain_color_format {
			return;
		}

		self.swapchain_color_format = swapchain_color_format;

		let rcas_vert = ShaderBuilder::new(ShaderStage::Vertex, FULLSCREEN_VERT.for_format(pipemng.shader_format()), "main")
			.build(pipemng)
			.expect("Failed to create FSR RCAS vert shader");
		let rcas_frag = ShaderBuilder::new(ShaderStage::Pixel, TAA_SHARPEN_FRAG.for_format(pipemng.shader_format()), "main")
			.build(pipemng)
			.expect("Failed to create FSR RCAS frag shader");
		self.rcas_pipeline = PipelineGraphicsBuilder::new(self.rcas_layout.as_ref(), vec![rcas_vert.as_ref(), rcas_frag.as_ref()])
			.color_targets(&[rhi::ColorTargetState::new(swapchain_color_format, BlendState::DISABLED)])
			.build(pipemng)
			.expect("Failed to recreate FSR RCAS pipeline");
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn test_fsr_constants_layout() {
		assert_eq!(std::mem::size_of::<Fsr3UpscalePushConstants>(), 80);
		assert_eq!(std::mem::size_of::<FsrRcasPushConstants>(), 32);
	}
}
