// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::sync::atomic::{AtomicU16, AtomicU32, Ordering};
use std::sync::{Arc, RwLock};
use crate::types::{BlendMode, PassKind};
use mochi_files::mshader::EntryPoint;
use mochi_rhi::{
	self as rhi, BlendState, ColorTargetState, CullMode, DepthBias, DepthStateBuilder, Format, PipelineGraphics, PipelineGraphicsBuilder, PipelineLayout,
	PipelineLayoutBuilder, PolygonMode, PrimitiveTopology, PushConstantSlot, Shader, ShaderBuilder, ShaderStage, VT,
};


/// Of the depth prepass. It is pushed slightly back: without position invariance (DXIL has none) the main pass may land
/// a few ulps behind and fail.
pub const PREPASS_BIAS: DepthBias = DepthBias::new(2.0, 1.0, 0.0);
/// Of the shadow maps.
pub const SHADOW_BIAS: DepthBias = DepthBias::new(1.25, 1.75, 0.0);
pub const SHADOW_FORMAT: Format = Format::Depth32f;

static NEXT_TEMPLATE_ID: AtomicU16 = AtomicU16::new(1);

pub struct MaterialTemplate {
	id: u16,
	blend_mode: BlendMode,
	cull_mode: CullMode,
	moves_vertices: bool,
	forward_pipeline: RwLock<Arc<dyn PipelineGraphics>>,
	masked_pipeline: RwLock<Option<Arc<dyn PipelineGraphics>>>,
	shadow_pipeline: Option<Arc<dyn PipelineGraphics>>,
	depth_pipeline: RwLock<Option<Arc<dyn PipelineGraphics>>>,
	layout: Arc<dyn PipelineLayout>,
	vert_shader: Box<dyn Shader>,
	frag_shader: Box<dyn Shader>,
	color_format: Format,
	depth_format: Format,
	samples: AtomicU32,
}

impl MaterialTemplate {
	/// `moves_vertices` says that `vert` is a project's vertex shader, which the depth and shadow passes have to run too;
	/// without it they draw the object with the engine's fast path, if it is not `double_sided`.
	#[allow(clippy::too_many_arguments)]
	pub fn new(
		pipe_mng: &dyn rhi::PipelineManager,
		vert: &EntryPoint,
		moves_vertices: bool,
		frag: &EntryPoint,
		blend_mode: BlendMode,
		double_sided: bool,
		color_format: Format,
		depth_format: Format,
		push_constant_size: u32,
		samples: rhi::MsaaSamples,
	) -> Result<Arc<Self>, String> {
		let id = NEXT_TEMPLATE_ID.fetch_add(1, Ordering::Relaxed);

		let vert = ShaderBuilder::new(ShaderStage::Vertex, &vert.code, &vert.name)
			.build(pipe_mng)
			.map_err(|e| format!("Failed to create vertex shader: {e}"))?;
		let frag = ShaderBuilder::new(ShaderStage::Pixel, &frag.code, &frag.name)
			.build(pipe_mng)
			.map_err(|e| format!("Failed to create fragment shader: {e}"))?;

		let layout = PipelineLayoutBuilder::new(vec![PushConstantSlot {
			stage: ShaderStage::Vertex | ShaderStage::Pixel,
			types: vec![VT::new(push_constant_size as u64, 4, Format::Undefined, 1)],
		}])
		.build(pipe_mng)
		.map_err(|e| format!("Failed to create pipeline layout: {e}"))?;

		let cull_mode = if double_sided { CullMode::None } else { CullMode::Back };
		let own_depth = moves_vertices || double_sided;
		let (forward, masked) = Self::build_forward_pipelines(
			pipe_mng,
			layout.as_ref(),
			vert.as_ref(),
			frag.as_ref(),
			blend_mode,
			cull_mode,
			color_format,
			depth_format,
			samples,
		);

		let shadow = own_depth.then(|| {
			let depth = DepthStateBuilder::new(SHADOW_FORMAT, true).depth_clamp(true).bias(SHADOW_BIAS).build();
			PipelineGraphicsBuilder::new(layout.as_ref(), vec![vert.as_ref()]).cull_mode(cull_mode).depth(depth).build(pipe_mng)
		});
		let shadow = shadow.transpose().map_err(|e| format!("Failed to create the shadow pipeline: {e}"))?;
		let depth = own_depth.then(|| Self::build_depth_pipeline(pipe_mng, layout.as_ref(), vert.as_ref(), cull_mode, depth_format, samples));

		Ok(Arc::new(Self {
			id,
			blend_mode,
			cull_mode,
			moves_vertices,
			forward_pipeline: RwLock::new(forward),
			masked_pipeline: RwLock::new(masked),
			shadow_pipeline: shadow,
			depth_pipeline: RwLock::new(depth),
			layout,
			vert_shader: vert,
			frag_shader: frag,
			color_format,
			depth_format,
			samples: AtomicU32::new(samples.count()),
		}))
	}

	/// Opaque geometry is already in the depth buffer from the depth prepass, so the opaque pipeline only tests depth:
	/// with writes off, early-Z keeps working even though pbr.qw may `discard`. Alpha-masked surfaces are not in the
	/// prepass and need a second pipeline that writes depth.
	#[allow(clippy::too_many_arguments)]
	fn build_forward_pipelines(
		pipe_mng: &dyn rhi::PipelineManager,
		layout: &dyn PipelineLayout,
		vert: &dyn Shader,
		frag: &dyn Shader,
		blend_mode: BlendMode,
		cull_mode: CullMode,
		color_format: Format,
		depth_format: Format,
		samples: rhi::MsaaSamples,
	) -> (Arc<dyn PipelineGraphics>, Option<Arc<dyn PipelineGraphics>>) {
		let blend_state = match blend_mode {
			BlendMode::Opaque | BlendMode::Masked { .. } => BlendState::DISABLED,
			BlendMode::Transparent => BlendState::ALPHA_BLEND,
			BlendMode::Additive => BlendState::ADDITIVE,
		};
		let build = |depth_write: bool| {
			let mut builder = PipelineGraphicsBuilder::new(layout, vec![vert, frag])
				.polygon_mode(PolygonMode::Fill)
				.cull_mode(cull_mode)
				.topology(PrimitiveTopology::TriangleList)
				.color_targets(&[ColorTargetState::new(color_format, blend_state)])
				.samples(samples);
			if depth_format != Format::Undefined {
				builder = builder.depth(DepthStateBuilder::new(depth_format, depth_write).build());
			}
			builder.build(pipe_mng).expect("Failed to create forward pipeline")
		};
		let opaque_like = matches!(blend_mode, BlendMode::Opaque | BlendMode::Masked { .. });
		(build(false), opaque_like.then(|| build(true)))
	}

	fn build_depth_pipeline(
		pipe_mng: &dyn rhi::PipelineManager,
		layout: &dyn PipelineLayout,
		vert: &dyn Shader,
		cull_mode: CullMode,
		format: Format,
		samples: rhi::MsaaSamples,
	) -> Arc<dyn PipelineGraphics> {
		PipelineGraphicsBuilder::new(layout, vec![vert])
			.cull_mode(cull_mode)
			.samples(samples)
			.depth(DepthStateBuilder::new(format, true).bias(PREPASS_BIAS).build())
			.build(pipe_mng)
			.expect("Failed to create depth prepass pipeline")
	}

	/// Whether the depth and shadow passes draw with [`Self::pipeline`] and not with the engine's fast path.
	pub fn draws_own_depth(&self) -> bool {
		self.shadow_pipeline.is_some()
	}

	/// Whether a project's vertex shader can change the shape from frame to frame.
	pub fn moves_vertices(&self) -> bool {
		self.moves_vertices
	}

	pub fn id(&self) -> u16 {
		self.id
	}

	pub fn blend_mode(&self) -> BlendMode {
		self.blend_mode
	}

	pub fn set_msaa(&self, pipe_mng: &dyn rhi::PipelineManager, samples: rhi::MsaaSamples) {
		let (forward, masked) = Self::build_forward_pipelines(
			pipe_mng,
			self.layout.as_ref(),
			self.vert_shader.as_ref(),
			self.frag_shader.as_ref(),
			self.blend_mode,
			self.cull_mode,
			self.color_format,
			self.depth_format,
			samples,
		);
		*self.forward_pipeline.write().unwrap() = forward;
		*self.masked_pipeline.write().unwrap() = masked;
		if self.draws_own_depth() {
			let depth = Self::build_depth_pipeline(pipe_mng, self.layout.as_ref(), self.vert_shader.as_ref(), self.cull_mode, self.depth_format, samples);
			*self.depth_pipeline.write().unwrap() = Some(depth);
		}
		self.samples.store(samples.count(), Ordering::Relaxed);
	}

	/// Forward pipeline for an alpha-masked surface (writes depth); falls back to the regular one.
	pub fn masked_forward_pipeline(&self) -> Arc<dyn PipelineGraphics> {
		self
			.masked_pipeline
			.read()
			.unwrap()
			.clone()
			.unwrap_or_else(|| self.forward_pipeline.read().unwrap().clone())
	}

	/// The depth passes have a pipeline only when the template [`Self::draws_own_depth`].
	pub fn pipeline(&self, pass: PassKind) -> Option<Arc<dyn PipelineGraphics>> {
		match pass {
			PassKind::ForwardLit => Some(self.forward_pipeline.read().unwrap().clone()),
			PassKind::ShadowCaster => self.shadow_pipeline.clone(),
			PassKind::DepthPrepass => self.depth_pipeline.read().unwrap().clone(),
		}
	}
}
