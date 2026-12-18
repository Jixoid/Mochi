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


use crate::shaders::{FULLSCREEN_VERT, VELOCITY_FRAG};


#[repr(C)]
#[derive(Copy, Clone, Debug)]
pub struct VelocityPushConstants {
	pub scene_addr: u64,
	pub depth_tex_id: u32,
	pub _pad: u32,
}

unsafe impl rhi::NoUninit for VelocityPushConstants {}

pub struct VelocityManager {
	pub pipeline: Arc<dyn PipelineGraphics>,
	pub layout: Arc<dyn PipelineLayout>,
}

impl VelocityManager {
	pub fn new(pipemng: &dyn rhi::PipelineManager, alloc: &dyn rhi::Allocator) -> Self {
		let fmt = pipemng.shader_format();
		let vert = ShaderBuilder::new(ShaderStage::Vertex, FULLSCREEN_VERT.for_format(fmt), "main")
			.build(pipemng)
			.expect("Failed to create velocity vertex shader");
		let frag = ShaderBuilder::new(ShaderStage::Pixel, VELOCITY_FRAG.for_format(fmt), "main")
			.build(pipemng)
			.expect("Failed to create velocity fragment shader");
		let layout = PipelineLayoutBuilder::new(vec![PushConstantSlot {
			stage: ShaderStage::Pixel,
			types: vec![VT::new(
				std::mem::size_of::<VelocityPushConstants>() as u64,
				4,
				Format::Undefined,
				1,
			)],
		}])
		.build(pipemng)
		.expect("Failed to create velocity pipeline layout");
		let pipeline = PipelineGraphicsBuilder::new(layout.as_ref(), vec![vert.as_ref(), frag.as_ref()])
			.color_targets(&[rhi::ColorTargetState::new(Format::V2Float16, BlendState::DISABLED)])
			.build(pipemng)
			.expect("Failed to create velocity pipeline");

		let _ = alloc;
		Self {
			pipeline,
			layout,
		}
	}

}
