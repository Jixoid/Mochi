// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::sync::Arc;

use mochi_rhi::{
	self as rhi, DepthStateBuilder, Format, LoadOp, PipelineGraphics, PipelineGraphicsBuilder, PipelineLayout, PipelineLayoutBuilder,
	PushConstantSlot, RenderTargetBuilder, Shader, ShaderBuilder, ShaderStage, StoreOp, VT,
};

use crate::graph::GraphTexture;
use crate::queue::RenderQueue;
use crate::shaders::SHADOW_VERT;
use crate::shadow::ShadowPushConstants;


/// Fills the main depth buffer with opaque, non-masked geometry before the forward pass, which then only
/// shades visible fragments. SSAO reads the same depth.
pub struct DepthPrepass {
	layout: Arc<dyn PipelineLayout>,
	vert: Box<dyn Shader>,
	pipeline: Option<(Format, u32, Arc<dyn PipelineGraphics>)>,
}

impl DepthPrepass {
	pub fn new(pipemng: &dyn rhi::PipelineManager) -> Self {
		let vert = ShaderBuilder::new(ShaderStage::Vertex, SHADOW_VERT.for_format(pipemng.shader_format()), "main")
			.build(pipemng)
			.expect("Failed to create depth prepass vert shader");
		let layout = PipelineLayoutBuilder::new(vec![PushConstantSlot {
			stage: ShaderStage::Vertex,
			types: vec![VT::new(std::mem::size_of::<ShadowPushConstants>() as u64, 4, Format::Undefined, 1)],
		}])
		.build(pipemng)
		.expect("Failed to create depth prepass layout");
		Self {
			layout,
			vert,
			pipeline: None,
		}
	}

	fn pipeline(&mut self, pipemng: &dyn rhi::PipelineManager, format: Format, samples: rhi::MsaaSamples) -> Arc<dyn PipelineGraphics> {
		if let Some((f, s, p)) = &self.pipeline
			&& *f == format
			&& *s == samples.count()
		{
			return Arc::clone(p);
		}
		let pipeline = PipelineGraphicsBuilder::new(self.layout.as_ref(), vec![self.vert.as_ref()])
			.samples(samples)
			// Pushed slightly back: without position invariance (DXIL has none) the main pass may land a few ulps behind and fail.
			.depth(
				DepthStateBuilder::new(format, true)
					.bias(rhi::DepthBias::new(2.0, 1.0, 0.0))
					.build(),
			)
			.build(pipemng)
			.expect("Failed to create depth prepass pipeline");
		self.pipeline = Some((format, samples.count(), Arc::clone(&pipeline)));
		pipeline
	}

	/// Clears and fills `depth` (through `msaa_depth`, resolved into it, when MSAA is on).
	#[allow(clippy::too_many_arguments)]
	pub fn record(
		&mut self,
		pipemng: &dyn rhi::PipelineManager,
		cmd: &mut dyn rhi::Command,
		device: &dyn rhi::Device,
		depth: &GraphTexture,
		msaa_depth: Option<&GraphTexture>,
		queue: &RenderQueue,
		view_proj: [f32; 16],
	) {
		let (width, height) = (depth.desc.width, depth.desc.height);
		let samples = msaa_depth.map_or(rhi::MsaaSamples::Off, |m| m.desc.samples);
		let pipeline = self.pipeline(pipemng, depth.desc.format, samples);
		let attachment = match msaa_depth {
			Some(msaa) => msaa.depth_attachment().resolve(depth.image(), depth.view()),
			None => depth.depth_attachment(),
		}
		.load_op(LoadOp::Clear)
		.store_op(StoreOp::Store)
		.build();
		let rt = RenderTargetBuilder::new(width, height).samples(samples).depth(attachment).build(device);

		cmd.record_graphics(rt.as_ref(), |pass| {
			pass.set_viewport_and_scissor(width, height);
			pass.bind_pipeline(pipeline.as_ref());
			for batch in &queue.batches {
				let packet = queue.batch_packet(batch);
				if packet.is_transparent() || packet.alpha_masked {
					continue;
				}
				let pc = ShadowPushConstants {
					view_proj,
					vertex_addr: packet.vertex_buffer_addr,
					instance_addr: queue.batch_instance_address(batch),
					position_addr: packet.mesh.position_address(),
				};
				pass.push_constant(ShaderStage::Vertex, 0, &pc);
				packet.record_draw(pass, batch.count);
			}
		});
	}
}
