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
	self as rhi, BlendState, ColorTargetState, DepthStateBuilder, Format, PipelineGraphics, PipelineGraphicsBuilder, PipelineLayout,
	PipelineLayoutBuilder, PolygonMode, PrimitiveTopology, PushConstantSlot, Shader, ShaderBuilder, ShaderStage, VT,
};


static NEXT_TEMPLATE_ID: AtomicU16 = AtomicU16::new(1);

pub struct MaterialTemplate {
	id: u16,
	blend_mode: BlendMode,
	forward_pipeline: RwLock<Arc<dyn PipelineGraphics>>,
	masked_pipeline: RwLock<Option<Arc<dyn PipelineGraphics>>>,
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
		vert: &EntryPoint,
		frag: &EntryPoint,
		blend_mode: BlendMode,
		color_format: Format,
		depth_format: Format,
		push_constant_size: u32,
		samples: rhi::MsaaSamples,
	) -> Arc<Self> {
		Self::try_new_forward(
			pipe_mng,
			vert,
			frag,
			blend_mode,
			color_format,
			depth_format,
			push_constant_size,
			samples,
		)
		.expect("Failed to create MaterialTemplate")
	}

	#[allow(clippy::too_many_arguments)]
	pub fn try_new_forward(
		pipe_mng: &dyn rhi::PipelineManager,
		vert: &EntryPoint,
		frag: &EntryPoint,
		blend_mode: BlendMode,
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

		let (forward, masked) = Self::build_forward_pipelines(
			pipe_mng,
			layout.as_ref(),
			vert.as_ref(),
			frag.as_ref(),
			blend_mode,
			color_format,
			depth_format,
			samples,
		);

		Ok(Arc::new(Self {
			id,
			blend_mode,
			forward_pipeline: RwLock::new(forward),
			masked_pipeline: RwLock::new(masked),
			shadow_pipeline: None,
			depth_pipeline: None,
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
			self.color_format,
			self.depth_format,
			samples,
		);
		*self.forward_pipeline.write().unwrap() = forward;
		*self.masked_pipeline.write().unwrap() = masked;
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
