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
use mochi_files::mpost::{Blend, INPUT_COLOR, INPUT_DEPTH, INPUT_VELOCITY, MAX_PASS_INPUTS, MipLoop, PostStage, TextureFormat};
use mochi_rhi::{
	self as rhi, AllocationCreate, AllocationLocation, BlendFactor, BlendOp, BlendState, BufferBuilder, BufferUsage, ColorWriteMask,
	Format, PipelineGraphics, PipelineGraphicsBuilder, PipelineLayout, PipelineLayoutBuilder, PushConstantSlot, ShaderBuilder,
	ShaderStage, TransferTime, UploadBufferBuilder, VT,
};

use super::frame_graph::FrameGraph;
use crate::graph::{Handle, TextureDesc};
use crate::post_process::HDR_COLOR_FORMAT;
use crate::shaders::FULLSCREEN_VERT;
use crate::{LoadedPostEffect, PostEffectCode, PostEffectSlot, PostProcessSettings};


/// The push constants of every post effect pass (scalar layout).
#[repr(C)]
#[derive(Copy, Clone, Debug)]
struct PostPushConstants {
	scene_addr: u64,
	params_addr: u64,
	/// The auto exposure state (`lib/auto_exposure.qw`), when `auto_exposure` is set.
	exposure_addr: u64,
	inputs: [u32; MAX_PASS_INPUTS],
	width: u32,
	height: u32,
	/// Size of `inputs[0]`.
	src_width: u32,
	src_height: u32,
	time: f32,
	delta_time: f32,
	frame: u32,
	/// Bit `i` is set when input `i` exists and holds an image (not an absent import, missing velocity or an empty
	/// history texture).
	valid: u32,
	/// The level a mip loop is writing; 0 otherwise.
	mip: u32,
	/// The scene's exposure multiplier.
	exposure: f32,
	auto_exposure: u32,
	_pad: u32,
}

unsafe impl rhi::NoUninit for PostPushConstants {}

/// Each effect's parameters start at a multiple of this and get at least this many bytes, so a shader reading a few
/// floats past its last parameter stays in the buffer.
const PARAM_BLOCK: usize = 64;

const ADDITIVE: BlendState = BlendState {
	enable: true,
	src_color: BlendFactor::One,
	dst_color: BlendFactor::One,
	color_op: BlendOp::Add,
	src_alpha: BlendFactor::One,
	dst_alpha: BlendFactor::Zero,
	alpha_op: BlendOp::Add,
	write_mask: ColorWriteMask::all(),
};

/// An enabled effect, its pipelines built and parameters uploaded for this frame.
pub(super) struct PreparedEffect {
	stage: PostStage,
	/// Unique per effect slot, for history texture keys.
	key: String,
	name: String,
	code: Arc<PostEffectCode>,
	pipelines: Vec<Arc<dyn PipelineGraphics>>,
	params_addr: u64,
}

impl PreparedEffect {
	pub(super) fn stage(&self) -> PostStage {
		self.stage
	}

	pub(super) fn reads(&self, name: &str) -> bool {
		self.code.effect.reads(name)
	}
}

type PipelineKey = (u64, Format, Blend);

pub(super) struct PostEffectRenderer {
	layout: Arc<dyn PipelineLayout>,
	pipelines: HashMap<PipelineKey, Arc<dyn PipelineGraphics>>,
	failed: HashSet<PipelineKey>,
	params: Vec<Option<Box<dyn rhi::Buffer>>>,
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

	fn pipeline(&mut self, pipemng: &dyn rhi::PipelineManager, code: &[u8], format: Format, blend: Blend, who: &str) -> Option<Arc<dyn PipelineGraphics>> {
		let mut h = std::hash::DefaultHasher::new();
		code.hash(&mut h);
		let key = (h.finish(), format, blend);
		if let Some(p) = self.pipelines.get(&key) {
			return Some(Arc::clone(p));
		}
		if self.failed.contains(&key) {
			return None;
		}
		let state = match blend {
			Blend::Replace => BlendState::DISABLED,
			Blend::Add => ADDITIVE,
		};
		let built = (|| {
			let vert = ShaderBuilder::new(ShaderStage::Vertex, FULLSCREEN_VERT.for_format(pipemng.shader_format()), "main").build(pipemng)?;
			let frag = ShaderBuilder::new(ShaderStage::Pixel, code, "main").build(pipemng)?;
			PipelineGraphicsBuilder::new(self.layout.as_ref(), vec![vert.as_ref(), frag.as_ref()])
				.color_targets(&[rhi::ColorTargetState::new(format, state)])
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

	/// Builds the pipelines of the effects that run this frame and uploads their parameters into `slot`'s buffer:
	/// the enabled effects, with only the first at the `Tonemap` stage (`default_tonemap` when there is none). Effects
	/// whose shaders have no code for this backend or fail to build are left out.
	#[allow(clippy::too_many_arguments)]
	pub(super) fn prepare(
		&mut self,
		pipemng: &dyn rhi::PipelineManager,
		alloc: &dyn rhi::Allocator,
		uploader: &dyn rhi::Uploader,
		slot: usize,
		pp: &PostProcessSettings,
		default_tonemap: Option<&LoadedPostEffect>,
		ldr_format: Format,
	) -> Vec<PreparedEffect> {
		let mut slots: Vec<(String, &PostEffectSlot)> = Vec::new();
		let mut has_tonemap = false;
		for (index, s) in pp.effects.iter().enumerate() {
			let Some(loaded) = s.loaded.as_ref().filter(|_| s.enabled) else { continue };
			if loaded.0.effect.stage == PostStage::Tonemap {
				if has_tonemap {
					continue;
				}
				has_tonemap = true;
			}
			slots.push((format!("post {index} {}", s.effect), s));
		}
		let fallback;
		if !has_tonemap && let Some(loaded) = default_tonemap {
			fallback = PostEffectSlot { effect: crate::ENGINE_TONEMAP.to_string(), loaded: Some(loaded.clone()), ..Default::default() };
			slots.push(("post default tonemap".to_string(), &fallback));
		}

		let mut bytes = Vec::new();
		let mut out = Vec::new();
		for (key, s) in slots {
			let code = &s.loaded.as_ref().expect("filtered above").0;
			let name = crate::effect_name(&s.effect).to_string();
			let stage = code.effect.stage;
			let mut pipelines = Vec::new();
			for (pass, pass_code) in code.effect.passes.iter().zip(&code.passes) {
				let bytecode = match pipemng.shader_format() {
					rhi::ShaderFormat::Spirv => &pass_code.spirv,
					rhi::ShaderFormat::Dxil => &pass_code.dxil,
				};
				let format = texture_format(code.effect.texture(&pass.output).map_or(TextureFormat::Stage, |t| t.format), stage, ldr_format);
				match (!bytecode.is_empty()).then(|| self.pipeline(pipemng, bytecode, format, pass.blend, &name)).flatten() {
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
			out.push((offset, PreparedEffect { stage, key, name, code: Arc::clone(code), pipelines, params_addr: 0 }));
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

fn texture_format(format: TextureFormat, stage: PostStage, ldr_format: Format) -> Format {
	match format {
		TextureFormat::Stage if !stage.is_hdr() => ldr_format,
		TextureFormat::Stage | TextureFormat::Rgba16F => HDR_COLOR_FORMAT,
		TextureFormat::Rgba8 => Format::V4Norm8U,
		TextureFormat::Rg16F => Format::V2Float16,
		TextureFormat::R16F => Format::Float16,
		TextureFormat::R32F => Format::Float32,
	}
}

/// Sizes of a chain's levels: level 0 at `scale`, each next one half the size, ending at 2x2 or after `mips`.
fn chain_sizes(width: u32, height: u32, scale: f32, mips: u32) -> Vec<(u32, u32)> {
	let (mut w, mut h) = (((width as f32 * scale) as u32).max(1), ((height as f32 * scale) as u32).max(1));
	let mut sizes = Vec::new();
	for _ in 0..mips {
		sizes.push((w, h));
		if w <= 2 && h <= 2 {
			break;
		}
		(w, h) = ((w / 2).max(1), (h / 2).max(1));
	}
	sizes
}

/// What the effects at a stage read besides their own textures.
pub(super) struct EffectInputs {
	pub color: Handle,
	pub width: u32,
	pub height: u32,
	pub depth: Handle,
	pub velocity: Option<Handle>,
	/// Ordering marker of the auto exposure pass; `Tonemap` and `Ldr` passes read it.
	pub exposure_marker: Handle,
	pub exposure: f32,
	pub ldr_format: Format,
	pub time: f32,
	pub delta_time: f32,
	pub frame: u32,
	/// `Tonemap` only: the imported target the image goes to when nothing runs after tonemapping.
	pub target: Option<Handle>,
}

/// One fullscreen draw of a pass.
#[derive(Clone)]
struct Draw {
	inputs: Vec<Option<Handle>>,
	/// Inputs that are last frame's history.
	history: Vec<Handle>,
	out: Handle,
	size: (u32, u32),
	mip: u32,
}

/// Adds the passes of the effects at `stage`, publishing and reading exported textures in `exports`; returns the
/// image after them (`i.target` when the stage wrote it).
pub(super) fn add_effects<'g>(
	g: &mut FrameGraph<'g, '_>,
	effects: &'g [PreparedEffect],
	stage: PostStage,
	i: &EffectInputs,
	exports: &mut HashMap<String, Handle>,
) -> Handle {
	let mut color = i.color;
	for e in effects.iter().filter(|e| e.stage == stage) {
		let effect = &e.code.effect;
		let desc = |format: TextureFormat, (w, h): (u32, u32)| TextureDesc::new(w, h, texture_format(format, stage, i.ldr_format));
		let stage_size = (i.width, i.height);

		// Every name maps to its levels (one, except chains); a level is `None` until a pass writes it.
		let mut names: HashMap<&str, Vec<Option<Handle>>> =
			HashMap::from([(INPUT_COLOR, vec![Some(color)]), (INPUT_DEPTH, vec![Some(i.depth)]), (INPUT_VELOCITY, vec![i.velocity])]);
		let mut sizes: HashMap<&str, Vec<(u32, u32)>> = HashMap::from([(INPUT_COLOR, vec![stage_size])]);
		for t in &effect.textures {
			let levels = chain_sizes(i.width, i.height, t.scale, t.mips);
			names.insert(&t.name, vec![None; levels.len()]);
			sizes.insert(&t.name, levels);
		}
		for name in &effect.imports {
			names.insert(name, vec![exports.get(name).copied()]);
		}
		let mut current = HashMap::new();
		let mut previous = Vec::new();
		for t in effect.textures.iter().filter(|t| t.history) {
			let (prev, curr) = g.history(format!("{}#{}", e.key, t.name), desc(t.format, sizes[t.name.as_str()][0]));
			names.insert(&t.name, vec![Some(prev)]);
			current.insert(t.name.as_str(), curr);
			previous.push(prev);
		}
		let last_color_pass = effect.passes.iter().rposition(|p| p.output == INPUT_COLOR);

		for (index, (pass, pipeline)) in effect.passes.iter().zip(&e.pipelines).enumerate() {
			let format = effect.texture(&pass.output).map_or(TextureFormat::Stage, |t| t.format);
			let levels = sizes.get(pass.output.as_str()).map_or(1, Vec::len);
			let level_sizes = sizes.get(pass.output.as_str()).cloned().unwrap_or_else(|| vec![stage_size]);
			let to_target = stage == PostStage::Tonemap && Some(index) == last_color_pass && index + 1 == effect.passes.len();
			let target = i.target.filter(|_| to_target);
			let mips: Vec<u32> = match pass.mips {
				None => vec![0],
				Some(MipLoop::Down) => (1..levels as u32).collect(),
				Some(MipLoop::Up) => (0..levels.saturating_sub(1) as u32).rev().collect(),
			};
			let mut draws = Vec::new();
			let (mut reads, mut writes, mut modifies) = (Vec::new(), Vec::new(), Vec::new());
			for mip in mips {
				let neighbor = match pass.mips {
					Some(MipLoop::Down) => mip - 1,
					Some(MipLoop::Up) => mip + 1,
					None => 0,
				} as usize;
				let inputs: Vec<Option<Handle>> = pass
					.inputs
					.iter()
					.map(|n| {
						let level = if *n == pass.output { neighbor } else { 0 };
						names.get(n.as_str()).and_then(|l| l.get(level).copied().flatten())
					})
					.collect();
				reads.extend(inputs.iter().flatten().copied());
				let size = level_sizes[mip as usize];
				let out = if let Some(t) = target {
					writes.push(t);
					t
				} else if pass.blend == Blend::Add {
					let h = names[pass.output.as_str()][mip as usize].expect("validated: written before it is added to");
					modifies.push(h);
					h
				} else if let Some(&h) = current.get(pass.output.as_str()) {
					writes.push(h);
					h
				} else {
					let h = g.texture(format!("{} {}", e.name, pass.output), desc(format, size));
					writes.push(h);
					h
				};
				let history = inputs.iter().flatten().copied().filter(|h| previous.contains(h)).collect();
				names.get_mut(pass.output.as_str()).expect("validated output")[mip as usize] = Some(out);
				draws.push(Draw { inputs, history, out, size, mip });
			}
			if draws.is_empty() {
				continue;
			}
			// Levels a loop writes are read by its next draw, inside the same graph pass.
			reads.retain(|h| !writes.contains(h));
			if !stage.is_hdr() {
				reads.push(i.exposure_marker);
			}
			let name = if effect.passes.len() > 1 { format!("{} {index}", e.name) } else { e.name.clone() };
			let (pipeline, params_addr, add) = (Arc::clone(pipeline), e.params_addr, pass.blend == Blend::Add);
			let (time, delta_time, frame, exposure) = (i.time, i.delta_time, i.frame, i.exposure);
			g.add_pass(name, |p| {
				for h in reads {
					p.read(h);
				}
				for h in writes {
					p.write(h);
				}
				for h in modifies {
					p.modify(h);
				}
			}, move |ctx, s| {
				let info = s.info();
				for d in &draws {
					let mut ids = [0; MAX_PASS_INPUTS];
					let mut valid = 0;
					for (k, h) in d.inputs.iter().enumerate() {
						ids[k] = ctx.res.descriptor_id(*h);
						if h.is_some_and(|h| !d.history.contains(&h) || ctx.res.has_history(h)) {
							valid |= 1 << k;
						}
					}
					let (src_width, src_height) = d.inputs.first().copied().flatten().map_or((0, 0), |h| {
						let desc = ctx.res.texture(h).desc;
						(desc.width, desc.height)
					});
					let pc = PostPushConstants {
						scene_addr: info.scene_addr,
						params_addr,
						exposure_addr: info.exposure_addr,
						inputs: ids,
						width: d.size.0,
						height: d.size.1,
						src_width,
						src_height,
						time,
						delta_time,
						frame,
						valid,
						mip: d.mip,
						exposure,
						auto_exposure: u32::from(info.exposure_addr != 0),
						_pad: 0,
					};
					let rt = if Some(d.out) == target {
						ctx.res.target(d.out).without_depth().clear_color([0.0, 0.0, 0.0, 1.0])
					} else {
						ctx.res.texture(d.out).render_target(ctx.res.device(), (!add).then_some([0.0; 4]))
					};
					ctx.cmd.record_graphics(rt.as_ref(), |pass| {
						pass.set_viewport_and_scissor(d.size.0, d.size.1);
						pass.bind_pipeline(pipeline.as_ref());
						pass.push_constant(ShaderStage::Pixel, 0, &pc);
						pass.draw(3, 1, 0, 0);
					});
				}
			});
		}
		color = names[INPUT_COLOR][0].expect("validated: color is written");
		for name in &effect.exports {
			if let Some(h) = names.get(name.as_str()).and_then(|l| l[0]) {
				exports.insert(name.clone(), h);
			}
		}
	}
	color
}
