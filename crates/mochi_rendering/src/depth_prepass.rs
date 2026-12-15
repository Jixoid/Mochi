// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use std::sync::Arc;

use mochi_rhi::{
	self as rhi, DepthAttachmentBuilder, DepthStateBuilder, Format, LoadOp, PipelineGraphics, PipelineGraphicsBuilder, PipelineLayout,
	PipelineLayoutBuilder, PushConstantSlot, RenderTargetBuilder, Shader, ShaderBuilder, ShaderStage, StoreOp, VT,
};

use crate::queue::RenderQueue;
use crate::shaders::SHADOW_VERT;
use crate::shadow::ShadowPushConstants;
use crate::system::OffscreenSceneTarget;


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

	/// Clears and fills `target`'s depth (the MSAA depth, resolved into the single-sample one, when MSAA is on).
	#[allow(clippy::too_many_arguments)]
	pub fn record(
		&mut self,
		pipemng: &dyn rhi::PipelineManager,
		cmd: &mut dyn rhi::Command,
		device: &dyn rhi::Device,
		target: &OffscreenSceneTarget,
		width: u32,
		height: u32,
		queue: &RenderQueue,
		view_proj: [f32; 16],
	) {
		let pipeline = self.pipeline(pipemng, target.depth_format, target.msaa_samples);
		let depth = match &target.msaa_attachments {
			Some(msaa) => DepthAttachmentBuilder::new(msaa.depth_image.as_ref(), msaa.depth_view.as_ref(), target.depth_format)
				.resolve(target.depth_image.as_ref(), target.depth_view.as_ref()),
			None => DepthAttachmentBuilder::new(target.depth_image.as_ref(), target.depth_view.as_ref(), target.depth_format),
		}
		.load_op(LoadOp::Clear)
		.store_op(StoreOp::Store)
		.build();
		let rt = RenderTargetBuilder::new(width, height).depth(depth).build(device);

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
