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
	ShaderBuilder, ShaderStage, VT,
};
use crate::{GlobalIlluminationSettings, HDR_COLOR_FORMAT};
use crate::graph::GraphTexture;
use crate::shaders::{BuiltinShader, FULLSCREEN_BLIT_FRAG, FULLSCREEN_VERT, GI_BLUR_FRAG, GI_FRAG};


#[repr(C)]
#[derive(Copy, Clone, Debug)]
struct GiPushConstants {
	scene_address: u64,
	depth_tex_id: u32,
	light_tex_id: u32,
	history_tex_id: u32,
	has_light: u32,
	has_history: u32,
	frame: u32,
	texel_size: [f32; 2],
	radius: f32,
	_pad: f32,
}

#[repr(C)]
#[derive(Copy, Clone, Debug)]
struct GiBlurPushConstants {
	direction_texel: [f32; 2],
	gi_tex_id: u32,
	intensity: f32,
}

#[repr(C)]
#[derive(Copy, Clone, Debug)]
struct CopyPushConstants {
	texture_id: u32,
	_pad: [u32; 3],
}

unsafe impl rhi::NoUninit for GiPushConstants {}
unsafe impl rhi::NoUninit for GiBlurPushConstants {}
unsafe impl rhi::NoUninit for CopyPushConstants {}


struct Stage {
	_layout: Arc<dyn PipelineLayout>,
	pipeline: Arc<dyn PipelineGraphics>,
}

impl Stage {
	fn new<P>(pipemng: &dyn rhi::PipelineManager, frag: BuiltinShader) -> Self {
		let fmt = pipemng.shader_format();
		let vert = ShaderBuilder::new(ShaderStage::Vertex, FULLSCREEN_VERT.for_format(fmt), "main").build(pipemng).expect("fullscreen shader");
		let frag = ShaderBuilder::new(ShaderStage::Pixel, frag.for_format(fmt), "main").build(pipemng).expect("GI shader");
		let layout = PipelineLayoutBuilder::new(vec![PushConstantSlot {
			stage: ShaderStage::Pixel,
			types: vec![VT::new(std::mem::size_of::<P>() as u64, 4, Format::Undefined, 1)],
		}])
		.build(pipemng)
		.expect("GI pipeline layout");
		let pipeline = PipelineGraphicsBuilder::new(layout.as_ref(), vec![vert.as_ref(), frag.as_ref()])
			.color_targets(&[rhi::ColorTargetState::new(HDR_COLOR_FORMAT, BlendState::DISABLED)])
			.build(pipemng)
			.expect("GI pipeline");
		Self { _layout: layout, pipeline }
	}

	fn draw<P: rhi::NoUninit>(&self, cmd: &mut dyn rhi::Command, device: &dyn rhi::Device, target: &GraphTexture, pc: &P) {
		let rt = target.render_target(device, Some([0.0; 4]));
		cmd.record_graphics(rt.as_ref(), |pass| {
			pass.set_viewport_and_scissor(target.desc.width, target.desc.height);
			pass.bind_pipeline(self.pipeline.as_ref());
			pass.push_constant(ShaderStage::Pixel, 0, pc);
			pass.draw(3, 1, 0, 0);
		});
	}
}

/// What tracing reads; the last two are of the last frame.
pub struct GiInputs<'a> {
	/// Depth at the size of the result.
	pub depth: &'a GraphTexture,
	pub light: &'a GraphTexture,
	pub history: &'a GraphTexture,
}

/// Screen-space global illumination: rays through the depth buffer find surfaces, whose light is read from the last
/// frame. That frame has indirect light too, so light goes on from surface to surface.
pub struct GiManager {
	copy: Stage,
	trace: Stage,
	blur: Stage,
}

impl GiManager {
	pub fn new(pipemng: &dyn rhi::PipelineManager) -> Self {
		Self {
			copy: Stage::new::<CopyPushConstants>(pipemng, FULLSCREEN_BLIT_FRAG),
			trace: Stage::new::<GiPushConstants>(pipemng, GI_FRAG),
			blur: Stage::new::<GiBlurPushConstants>(pipemng, GI_BLUR_FRAG),
		}
	}

	pub fn active(settings: &GlobalIlluminationSettings) -> bool {
		settings.enabled && settings.intensity > 0.0
	}

	/// Traces into `out`, mixed with the history.
	#[allow(clippy::too_many_arguments)]
	pub fn record_trace(
		&self,
		cmd: &mut dyn rhi::Command,
		device: &dyn rhi::Device,
		inputs: GiInputs<'_>,
		out: &GraphTexture,
		scene_addr: u64,
		frame: u32,
		settings: &GlobalIlluminationSettings,
	) {
		let pc = GiPushConstants {
			scene_address: scene_addr,
			depth_tex_id: inputs.depth.descriptor_id(),
			light_tex_id: inputs.light.descriptor_id(),
			history_tex_id: inputs.history.descriptor_id(),
			has_light: u32::from(inputs.light.has_history),
			has_history: u32::from(inputs.history.has_history),
			frame,
			texel_size: [1.0 / out.desc.width as f32, 1.0 / out.desc.height as f32],
			radius: settings.radius.max(0.1),
			_pad: 0.0,
		};
		self.trace.draw(cmd, device, out, &pc);
	}

	/// Blurs `gi` into `out` by way of `half`.
	pub fn record_blur(
		&self,
		cmd: &mut dyn rhi::Command,
		device: &dyn rhi::Device,
		gi: &GraphTexture,
		half: &GraphTexture,
		out: &GraphTexture,
		settings: &GlobalIlluminationSettings,
	) {
		let texel = [1.0 / out.desc.width as f32, 1.0 / out.desc.height as f32];
		let across = GiBlurPushConstants { direction_texel: [texel[0], 0.0], gi_tex_id: gi.descriptor_id(), intensity: 1.0 };
		self.blur.draw(cmd, device, half, &across);
		let down = GiBlurPushConstants {
			direction_texel: [0.0, texel[1]],
			gi_tex_id: half.descriptor_id(),
			intensity: settings.intensity.max(0.0),
		};
		self.blur.draw(cmd, device, out, &down);
	}

	/// Keeps the lit image for the next frame.
	pub fn record_keep_light(&self, cmd: &mut dyn rhi::Command, device: &dyn rhi::Device, color: &GraphTexture, out: &GraphTexture) {
		self.copy.draw(cmd, device, out, &CopyPushConstants { texture_id: color.descriptor_id(), _pad: [0; 3] });
	}
}
