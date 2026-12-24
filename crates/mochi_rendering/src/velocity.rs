// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::sync::Arc;
use mochi_rhi::{
	self as rhi, BlendState, Format, PipelineGraphics, PipelineGraphicsBuilder, PipelineLayoutBuilder, PushConstantSlot,
	ShaderStage, VT,
};


use crate::queue::RenderQueue;
use crate::shaders::{BuiltinShader, FULLSCREEN_VERT, OBJECT_VELOCITY_FRAG, OBJECT_VELOCITY_VERT, VELOCITY_FRAG};


#[repr(C)]
#[derive(Copy, Clone, Debug)]
pub struct VelocityPushConstants {
	pub scene_addr: u64,
	pub depth_tex_id: u32,
	pub _pad: u32,
}

unsafe impl rhi::NoUninit for VelocityPushConstants {}

#[repr(C)]
#[derive(Copy, Clone, Debug)]
struct ObjectVelocityPushConstants {
	scene_addr: u64,
	vertex_addr: u64,
	instance_addr: u64,
	depth_tex_id: u32,
	_pad: u32,
}

unsafe impl rhi::NoUninit for ObjectVelocityPushConstants {}

/// How far each pixel moved since the last frame: by the camera, then by the objects that moved.
pub struct VelocityManager {
	pub pipeline: Arc<dyn PipelineGraphics>,
	objects: Arc<dyn PipelineGraphics>,
}

impl VelocityManager {
	pub fn new(pipemng: &dyn rhi::PipelineManager) -> Self {
		let build = |vert: BuiltinShader, frag: BuiltinShader, stage, size: usize| {
			let layout = PipelineLayoutBuilder::new(vec![PushConstantSlot {
				stage,
				types: vec![VT::new(size as u64, 4, Format::Undefined, 1)],
			}])
			.build(pipemng)
			.expect("Failed to create velocity pipeline layout");
			let vert = vert.build(pipemng).expect("Failed to create velocity vertex shader");
			let frag = frag.build(pipemng).expect("Failed to create velocity fragment shader");
			PipelineGraphicsBuilder::new(layout.as_ref(), vec![vert.as_ref(), frag.as_ref()])
				.color_targets(&[rhi::ColorTargetState::new(Format::V2Float16, BlendState::DISABLED)])
				.build(pipemng)
				.expect("Failed to create velocity pipeline")
		};
		Self {
			pipeline: build(FULLSCREEN_VERT, VELOCITY_FRAG, ShaderStage::Pixel, std::mem::size_of::<VelocityPushConstants>()),
			objects: build(
				OBJECT_VELOCITY_VERT,
				OBJECT_VELOCITY_FRAG,
				ShaderStage::Vertex | ShaderStage::Pixel,
				std::mem::size_of::<ObjectVelocityPushConstants>(),
			),
		}
	}

	/// Draws the objects of `queue` that moved over the motion of the camera.
	pub fn record_objects(&self, pass: &mut dyn rhi::RecordGraphics, queue: &RenderQueue, scene_addr: u64, depth_tex_id: u32) {
		pass.bind_pipeline(self.objects.as_ref());
		for batch in queue.moved_batches() {
			let packet = queue.batch_packet(batch);
			let pc = ObjectVelocityPushConstants {
				scene_addr,
				vertex_addr: packet.vertex_buffer_addr,
				instance_addr: queue.batch_instance_address(batch),
				depth_tex_id,
				_pad: 0,
			};
			pass.push_constant(ShaderStage::Vertex | ShaderStage::Pixel, 0, &pc);
			packet.record_draw(pass, batch.count);
		}
	}
}
