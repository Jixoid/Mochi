// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::sync::Arc;
use mochi_rhi::{
	self as rhi, BlendState, Format, PipelineGraphics, PipelineGraphicsBuilder, PipelineLayout, PipelineLayoutBuilder, PushConstantSlot,
	ShaderStage, VT,
};
use mochi_except::mochi_warn;
use crate::ExposureSettings;
use crate::auto_exposure::AutoExposure;
use crate::shaders::{FULLSCREEN_BLIT_FRAG, FULLSCREEN_VERT};


/// Floating-point linear HDR format used for all scene and HDR post-processing targets.
pub const HDR_COLOR_FORMAT: Format = Format::V4Float16;


/// What post-processing keeps outside the effects: auto exposure, and the copy used when nothing tonemaps or
/// anti-aliases into the output.
pub struct PostProcessManager {
	blit_layout: Arc<dyn PipelineLayout>,
	blit_pipeline: Arc<dyn PipelineGraphics>,
	output_color_format: Format,
	auto_exposure: Option<AutoExposure>,
	exposure_state_address: Option<u64>,
}

/// Converts an sRGB color (e.g. camera clear color) into linear HDR space.
pub fn srgb_to_linear_channel(c: f32) -> f32 {
	let c = c.clamp(0.0, 1.0);
	if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

pub fn srgb_to_linear_rgba(rgba: [f32; 4]) -> [f32; 4] {
	[
		srgb_to_linear_channel(rgba[0]),
		srgb_to_linear_channel(rgba[1]),
		srgb_to_linear_channel(rgba[2]),
		rgba[3],
	]
}

impl PostProcessManager {
	pub fn new(pipemng: &dyn rhi::PipelineManager, alloc: &dyn rhi::Allocator, output_color_format: Format) -> Self {
		let blit_layout = PipelineLayoutBuilder::new(vec![PushConstantSlot {
			stage: ShaderStage::Pixel,
			types: vec![VT::new(size_of::<crate::FullscreenBlitPushConstants>() as u64, 4, Format::Undefined, 1)],
		}])
		.build(pipemng)
		.expect("Failed to create post-process blit layout");
		let blit_pipeline = Self::build_blit_pipeline(pipemng, blit_layout.as_ref(), output_color_format);
		let auto_exposure = AutoExposure::new(pipemng, alloc).inspect_err(|err| mochi_warn!("Auto-exposure unavailable: {err}")).ok();
		Self { blit_layout, blit_pipeline, output_color_format, auto_exposure, exposure_state_address: None }
	}

	fn build_blit_pipeline(
		pipemng: &dyn rhi::PipelineManager,
		layout: &dyn PipelineLayout,
		output_color_format: Format,
	) -> Arc<dyn PipelineGraphics> {
		let vert = FULLSCREEN_VERT.build(pipemng)
			.expect("Failed to create post-process blit vert shader");
		let frag = FULLSCREEN_BLIT_FRAG.build(pipemng)
			.expect("Failed to create post-process blit frag shader");
		PipelineGraphicsBuilder::new(layout, vec![vert.as_ref(), frag.as_ref()])
			.color_targets(&[rhi::ColorTargetState::new(output_color_format, BlendState::DISABLED)])
			.build(pipemng)
			.expect("Failed to create post-process blit pipeline")
	}

	pub fn update_output_format(&mut self, pipemng: &dyn rhi::PipelineManager, output_color_format: Format) {
		if output_color_format == Format::Undefined || self.output_color_format == output_color_format {
			return;
		}
		self.output_color_format = output_color_format;
		self.blit_pipeline = Self::build_blit_pipeline(pipemng, self.blit_layout.as_ref(), output_color_format);
	}

	pub fn record_blit(&self, cmd: &mut dyn rhi::Command, target: &dyn rhi::RenderTarget, width: u32, height: u32, tex_id: u32) {
		let target_no_depth = target.without_depth().clear_color([0.0, 0.0, 0.0, 1.0]);
		cmd.record_graphics(target_no_depth.as_ref(), |pass| {
			pass.set_viewport_and_scissor(width, height);
			pass.bind_pipeline(self.blit_pipeline.as_ref());

			let pc = crate::FullscreenBlitPushConstants {
				texture_id: tex_id,
				to_linear: 0,
				_pad1: 0,
				_pad2: 0,
			};
			pass.push_constant(ShaderStage::Pixel, 0, &pc);
			pass.draw(3, 1, 0, 0);
		});
	}

	/// Goes on with the exposure of another view.
	pub(crate) fn swap_exposure(&mut self, other: &mut crate::auto_exposure::ExposureState) {
		if let Some(ae) = &mut self.auto_exposure {
			std::mem::swap(&mut ae.state, other);
		}
	}

	/// Measures the HDR image and adapts the exposure (when `settings.auto` is on). Record before the effects that read
	/// the exposure, outside of any render pass.
	pub fn record_auto_exposure(
		&mut self,
		cmd: &mut dyn rhi::Command,
		hdr_tex_id: u32,
		width: u32,
		height: u32,
		delta_time: f32,
		settings: &ExposureSettings,
	) {
		self.exposure_state_address = self.auto_exposure.as_mut().and_then(|ae| ae.record(cmd, hdr_tex_id, width, height, delta_time, settings));
	}

	/// The auto exposure state of this frame, once [`Self::record_auto_exposure`] ran with auto exposure on.
	pub fn exposure_state_address(&self) -> Option<u64> {
		self.exposure_state_address
	}
}
