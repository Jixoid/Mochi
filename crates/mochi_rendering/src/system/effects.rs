// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın



use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use mochi_except::mochi_warn;
use mochi_files::mpost::{INPUT_COLOR, INPUT_DEPTH, INPUT_VELOCITY, MAX_PASS_INPUTS, PostStage, TextureFormat};
use mochi_rhi::{
	self as rhi, AllocationCreate, AllocationLocation, BlendState, BufferBuilder, BufferUsage, Format, PipelineGraphics,
	PipelineGraphicsBuilder, PipelineLayout, PipelineLayoutBuilder, PushConstantSlot, ShaderBuilder, ShaderStage, TransferTime,
	UploadBufferBuilder, VT,
};

use super::frame_graph::FrameGraph;
use crate::graph::{Handle, TextureDesc};
use crate::post_process::HDR_COLOR_FORMAT;
use crate::shaders::FULLSCREEN_VERT;
use crate::{PostEffectCode, PostEffectSlot, PostProcessSettings};


/// The push constants of every post effect pass (scalar layout).
#[repr(C)]
#[derive(Copy, Clone, Debug)]
struct PostPushConstants {
	scene_addr: u64,
	params_addr: u64,
	inputs: [u32; MAX_PASS_INPUTS],
	width: u32,
	height: u32,
	time: f32,
	delta_time: f32,
	frame: u32,
	/// 0 on the first frame a history texture the pass reads exists (it holds nothing yet).
	history_valid: u32,
}

unsafe impl rhi::NoUninit for PostPushConstants {}

/// Each effect's parameters start at a multiple of this and get at least this many bytes, so a shader reading a few
/// floats past its last parameter stays in the buffer.
const PARAM_BLOCK: usize = 64;

/// An enabled effect, its pipelines built and parameters uploaded for this frame.
pub(super) struct PreparedEffect {
	stage: PostStage,
	/// Unique per effect slot, for history texture keys and pass names.
	key: String,
	name: String,
	code: Arc<PostEffectCode>,
	pipelines: Vec<Arc<dyn PipelineGraphics>>,
	params_addr: u64,
}

pub(super) struct PostEffectRenderer {
	layout: Arc<dyn PipelineLayout>,
	pipelines: HashMap<(u64, Format), Arc<dyn PipelineGraphics>>,
	failed: HashSet<(u64, Format)>,
	params: Vec<Option<Box<dyn rhi::Buffer>>>,
}

impl PreparedEffect {
	pub(super) fn stage(&self) -> PostStage {
		self.stage
	}
}

impl PostEffectRenderer {
	pub(super) fn new(pipemng: &dyn rhi::PipelineManager) -> Self {
		let layout = PipelineLayoutBuilder::new(vec![PushConstantSlot {
			stage: ShaderStage::Pixel,
			types: vec![VT::new(size_of::<PostPushConstants>() as u64, 4, Format::Undefined, 1)],
		}])
		.build(pipemng)
		.expect("Failed to create the post effect layout");
		Self { layout, pipelines: HashMap::new(), failed: HashSet::new(), params: Vec::new() }
	}

	fn pipeline(&mut self, pipemng: &dyn rhi::PipelineManager, code: &[u8], format: Format, who: &str) -> Option<Arc<dyn PipelineGraphics>> {
		let mut h = std::hash::DefaultHasher::new();
		code.hash(&mut h);
		let key = (h.finish(), format);
		if let Some(p) = self.pipelines.get(&key) {
			return Some(Arc::clone(p));
		}
		if self.failed.contains(&key) {
			return None;
		}
		let built = (|| {
			let vert = ShaderBuilder::new(ShaderStage::Vertex, FULLSCREEN_VERT.for_format(pipemng.shader_format()), "main").build(pipemng)?;
			let frag = ShaderBuilder::new(ShaderStage::Pixel, code, "main").build(pipemng)?;
			PipelineGraphicsBuilder::new(self.layout.as_ref(), vec![vert.as_ref(), frag.as_ref()])
				.color_targets(&[rhi::ColorTargetState::new(format, BlendState::DISABLED)])
				.build(pipemng)
		})();
		match built {
			Ok(p) => {
				self.pipelines.insert(key, Arc::clone(&p));
				Some(p)
			}
			Err(e) => {
				mochi_warn!("Post effect '{who}': pipeline build failed: {e}");
				self.failed.insert(key);
				None
			}
		}
	}

	/// Builds the pipelines of the enabled effects and uploads their parameters into `slot`'s buffer. Effects whose
	/// shaders have no code for this backend or fail to build are left out.
	pub(super) fn prepare(
		&mut self,
		pipemng: &dyn rhi::PipelineManager,
		alloc: &dyn rhi::Allocator,
		uploader: &dyn rhi::Uploader,
		slot: usize,
		pp: &PostProcessSettings,
		ldr_format: Format,
	) -> Vec<PreparedEffect> {
		let mut bytes = Vec::new();
		let mut out = Vec::new();
		let active = pp.effects.iter().enumerate().filter(|(_, s)| s.enabled).filter_map(|(i, s)| Some((i, s, s.loaded.as_ref()?.0.as_ref())));
		for (index, s, code) in active {
			let name = effect_name(s);
			let stage = code.effect.stage;
			let mut pipelines = Vec::new();
			for (pass, pass_code) in code.effect.passes.iter().zip(&code.passes) {
				let bytecode = match pipemng.shader_format() {
					rhi::ShaderFormat::Spirv => &pass_code.spirv,
					rhi::ShaderFormat::Dxil => &pass_code.dxil,
				};
				let format = texture_format(code.effect.texture(&pass.output).map_or(TextureFormat::Stage, |t| t.format), stage, ldr_format);
				match (!bytecode.is_empty()).then(|| self.pipeline(pipemng, bytecode, format, &name)).flatten() {
					Some(p) => pipelines.push(p),
					None => break,
				}
			}
			if pipelines.len() != code.effect.passes.len() {
				continue;
			}
			let offset = bytes.len();
			let mut params = s.param_bytes();
			params.resize(params.len().max(PARAM_BLOCK).next_multiple_of(PARAM_BLOCK), 0);
			bytes.extend_from_slice(&params);
			out.push((
				offset,
				PreparedEffect {
					stage,
					key: format!("post {index} {}", s.effect),
					name,
					code: Arc::clone(&s.loaded.as_ref().expect("active effects are loaded").0),
					pipelines,
					params_addr: 0,
				},
			));
		}
		if bytes.is_empty() {
			return Vec::new();
		}

		if self.params.len() <= slot {
			self.params.resize_with(slot + 1, || None);
		}
		let buffer = &mut self.params[slot];
		if buffer.as_ref().is_none_or(|b| b.size() < bytes.len() as u64) {
			*buffer = Some(
				BufferBuilder::new((bytes.len() as u64).next_power_of_two().max(1024))
					.usage(BufferUsage::StorageBuffer | BufferUsage::DeviceAddress)
					.create(AllocationCreate::Mapped)
					.location(AllocationLocation::Auto)
					.build(alloc),
			);
		}
		let buffer = buffer.as_mut().expect("created above");
		UploadBufferBuilder::new(buffer.as_mut(), &bytes).time(TransferTime::Now).upload(uploader);
		let base = buffer.address();
		out.into_iter()
			.map(|(offset, mut e)| {
				e.params_addr = base + offset as u64;
				e
			})
			.collect()
	}
}

/// The file name without folders and extension: `post/glow.mpost.ron` -> `glow`.
fn effect_name(slot: &PostEffectSlot) -> String {
	let file = slot.effect.rsplit('/').next().unwrap_or(&slot.effect);
	file.split('.').next().unwrap_or(file).to_string()
}

fn texture_format(format: TextureFormat, stage: PostStage, ldr_format: Format) -> Format {
	match format {
		TextureFormat::Stage if stage == PostStage::Ldr => ldr_format,
		TextureFormat::Stage | TextureFormat::Rgba16F => HDR_COLOR_FORMAT,
		TextureFormat::Rgba8 => Format::V4Norm8U,
		TextureFormat::Rg16F => Format::V2Float16,
		TextureFormat::R16F => Format::Float16,
		TextureFormat::R32F => Format::Float32,
	}
}

/// What the effects at a stage read besides their own textures.
pub(super) struct EffectInputs {
	pub color: Handle,
	pub width: u32,
	pub height: u32,
	pub depth: Handle,
	pub velocity: Option<Handle>,
	pub ldr_format: Format,
	pub time: f32,
	pub delta_time: f32,
	pub frame: u32,
}

/// Adds the passes of the effects at `stage`; returns the image after them.
pub(super) fn add_effects<'g>(g: &mut FrameGraph<'g, '_>, effects: &'g [PreparedEffect], stage: PostStage, i: &EffectInputs) -> Handle {
	let mut color = i.color;
	for e in effects.iter().filter(|e| e.stage == stage) {
		let desc = |format: TextureFormat, scale: f32| {
			let size = |n: u32| ((n as f32 * scale).round() as u32).max(1);
			TextureDesc::new(size(i.width), size(i.height), texture_format(format, stage, i.ldr_format))
		};
		let mut names: HashMap<&str, Handle> = HashMap::from([(INPUT_COLOR, color), (INPUT_DEPTH, i.depth)]);
		if let Some(v) = i.velocity {
			names.insert(INPUT_VELOCITY, v);
		}
		let mut current = HashMap::new();
		let mut previous = Vec::new();
		for t in e.code.effect.textures.iter().filter(|t| t.history) {
			let (prev, curr) = g.history(format!("{}#{}", e.key, t.name), desc(t.format, t.scale));
			names.insert(&t.name, prev);
			current.insert(t.name.as_str(), curr);
			previous.push(prev);
		}
		let many = e.code.effect.passes.len() > 1;
		for (index, (pass, pipeline)) in e.code.effect.passes.iter().zip(&e.pipelines).enumerate() {
			let inputs: Vec<Option<Handle>> = pass.inputs.iter().map(|n| names.get(n.as_str()).copied()).collect();
			let reads_history: Vec<Handle> = inputs.iter().flatten().copied().filter(|h| previous.contains(h)).collect();
			let texture = e.code.effect.texture(&pass.output);
			let out_desc = texture.map_or(desc(TextureFormat::Stage, 1.0), |t| desc(t.format, t.scale));
			let pass_name = if many { format!("{} {index}", e.name) } else { e.name.clone() };
			let out = match current.get(pass.output.as_str()) {
				Some(&h) => h,
				None => g.texture(format!("{pass_name} {}", pass.output), out_desc),
			};
			let (pipeline, params_addr) = (Arc::clone(pipeline), e.params_addr);
			let (time, delta_time, frame) = (i.time, i.delta_time, i.frame);
			let reads: Vec<Handle> = inputs.iter().flatten().copied().collect();
			g.add_pass(pass_name, |p| {
				for h in reads {
					p.read(h);
				}
				p.write(out);
			}, move |ctx, s| {
				let mut ids = [0; MAX_PASS_INPUTS];
				for (id, h) in ids.iter_mut().zip(&inputs) {
					*id = ctx.res.descriptor_id(*h);
				}
				let pc = PostPushConstants {
					scene_addr: s.info().scene_addr,
					params_addr,
					inputs: ids,
					width: out_desc.width,
					height: out_desc.height,
					time,
					delta_time,
					frame,
					history_valid: reads_history.iter().all(|h| ctx.res.has_history(*h)) as u32,
				};
				let rt = ctx.res.texture(out).render_target(ctx.res.device(), Some([0.0; 4]));
				ctx.cmd.record_graphics(rt.as_ref(), |pass| {
					pass.set_viewport_and_scissor(out_desc.width, out_desc.height);
					pass.bind_pipeline(pipeline.as_ref());
					pass.push_constant(ShaderStage::Pixel, 0, &pc);
					pass.draw(3, 1, 0, 0);
				});
			});
			names.insert(&pass.output, out);
		}
		color = names[INPUT_COLOR];
	}
	color
}
