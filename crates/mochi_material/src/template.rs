// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use std::sync::atomic::{AtomicU16, AtomicU32, Ordering};
use std::sync::{Arc, RwLock};
use crate::types::{BlendMode, PassKind};
use mochi_rhi::{
	self as rhi, BlendState, ColorTargetState, DepthStateBuilder, Format, PipelineGraphics, PipelineGraphicsBuilder, PipelineLayout,
	PipelineLayoutBuilder, PolygonMode, PrimitiveTopology, PushConstantSlot, Shader, ShaderBuilder, ShaderStage, VT,
};


static NEXT_TEMPLATE_ID: AtomicU16 = AtomicU16::new(1);

pub struct MaterialTemplate {
	id: u16,
	blend_mode: BlendMode,
	forward_pipeline: RwLock<Arc<dyn PipelineGraphics>>,
	shadow_pipeline: Option<Arc<dyn PipelineGraphics>>,
	depth_pipeline: Option<Arc<dyn PipelineGraphics>>,
	layout: Arc<dyn PipelineLayout>,
	vert_shader: Box<dyn Shader>,
	frag_shader: Box<dyn Shader>,
	color_format: Format,
	depth_format: Format,
	samples: AtomicU32,
}

impl MaterialTemplate {
	#[allow(clippy::too_many_arguments)]
	pub fn new_forward(
		pipe_mng: &dyn rhi::PipelineManager,
		vert_spv: &[u8],
		frag_spv: &[u8],
		blend_mode: BlendMode,
		color_format: Format,
		depth_format: Format,
		push_constant_size: u32,
		samples: rhi::MsaaSamples,
	) -> Arc<Self> {
		let id = NEXT_TEMPLATE_ID.fetch_add(1, Ordering::Relaxed);

		let vert = ShaderBuilder::new(ShaderStage::Vertex, vert_spv, "main")
			.build(pipe_mng)
			.expect("Failed to create vertex shader");
		let frag = ShaderBuilder::new(ShaderStage::Pixel, frag_spv, "main")
			.build(pipe_mng)
			.expect("Failed to create fragment shader");

		let layout = PipelineLayoutBuilder::new(vec![PushConstantSlot {
			stage: ShaderStage::Vertex | ShaderStage::Pixel,
			types: vec![VT::new(push_constant_size as u64, 4, Format::Undefined, 1)],
		}])
		.build(pipe_mng)
		.expect("Failed to create pipeline layout");

		let (blend_state, depth_write) = match blend_mode {
			BlendMode::Opaque | BlendMode::Masked { .. } => (BlendState::DISABLED, true),
			BlendMode::Transparent => (BlendState::ALPHA_BLEND, false),
			BlendMode::Additive => (BlendState::ADDITIVE, false),
		};

		let mut forward_builder = PipelineGraphicsBuilder::new(layout.as_ref(), vec![vert.as_ref(), frag.as_ref()])
			.polygon_mode(PolygonMode::Fill)
			.topology(PrimitiveTopology::TriangleList)
			.color_targets(&[ColorTargetState::new(color_format, blend_state)])
			.samples(samples);

		if depth_format != Format::Undefined {
			forward_builder = forward_builder.depth(DepthStateBuilder::new(depth_format, depth_write).build());
		}

		let forward_pipeline = forward_builder.build(pipe_mng).expect("Failed to create forward pipeline");

		Arc::new(Self {
			id,
			blend_mode,
			forward_pipeline: RwLock::new(forward_pipeline),
			shadow_pipeline: None,
			depth_pipeline: None,
			layout,
			vert_shader: vert,
			frag_shader: frag,
			color_format,
			depth_format,
			samples: AtomicU32::new(samples.count()),
		})
	}

	pub fn id(&self) -> u16 {
		self.id
	}

	pub fn blend_mode(&self) -> BlendMode {
		self.blend_mode
	}

	pub fn set_msaa(&self, pipe_mng: &dyn rhi::PipelineManager, samples: rhi::MsaaSamples) {
		let (blend_state, depth_write) = match self.blend_mode {
			BlendMode::Opaque | BlendMode::Masked { .. } => (BlendState::DISABLED, true),
			BlendMode::Transparent => (BlendState::ALPHA_BLEND, false),
			BlendMode::Additive => (BlendState::ADDITIVE, false),
		};

		let mut builder = PipelineGraphicsBuilder::new(self.layout.as_ref(), vec![self.vert_shader.as_ref(), self.frag_shader.as_ref()])
			.polygon_mode(PolygonMode::Fill)
			.topology(PrimitiveTopology::TriangleList)
			.color_targets(&[ColorTargetState::new(self.color_format, blend_state)])
			.samples(samples);

		if self.depth_format != Format::Undefined {
			builder = builder.depth(DepthStateBuilder::new(self.depth_format, depth_write).build());
		}

		let new_pipe = builder.build(pipe_mng).expect("Failed to recreate forward pipeline");

		*self.forward_pipeline.write().unwrap() = new_pipe;
		self.samples.store(samples.count(), Ordering::Relaxed);
	}

	pub fn pipeline(&self, pass: PassKind) -> Option<Arc<dyn PipelineGraphics>> {
		match pass {
			PassKind::ForwardLit => Some(self.forward_pipeline.read().unwrap().clone()),
			PassKind::ShadowCaster => self
				.shadow_pipeline
				.clone()
				.or_else(|| Some(self.forward_pipeline.read().unwrap().clone())),
			PassKind::DepthPrepass => self
				.depth_pipeline
				.clone()
				.or_else(|| Some(self.forward_pipeline.read().unwrap().clone())),
		}
	}
}
