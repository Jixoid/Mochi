// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::Arc;
use mochi_files::mshader::EntryPoint;
use mochi_material::{BlendMode, MaterialInstance, MaterialStorage, MaterialTemplate, PassKind, TextureManager};
use crate::AntiAliasingMode;
use crate::ClusterManager;
use crate::Fsr3FrameGenPushConstants;
use crate::FsrFrameGenManager;
use crate::FullscreenBlitPushConstants;
use crate::{DebugDraw, DebugDrawRenderer, EnvironmentManager, GiManager, VolumetricFog, WorldGi, HDR_COLOR_FORMAT, HudDraw, HudRenderer, ParticleRenderer, PostProcessManager, SsaoManager, srgb_to_linear_rgba};
use crate::{MAX_DIRECTIONAL_LIGHTS, SceneFrameBuffer};
use crate::{DepthPrepass, GpuPassTimings, GpuProfiler, RenderQueue};
use crate::graph::TexturePool;
use crate::{CASCADE_COUNT, MAX_SHADOW_CASTING_POINT_LIGHTS, MAX_SHADOW_CASTING_SPOT_LIGHTS, POINT_SHADOW_MAP_SIZE, SHADOW_MAP_SIZE, SPOT_SHADOW_MAP_SIZE, ShadowManager, record_depth};
use crate::{SmaaBlendPushConstants, SmaaEdgePushConstants, SmaaManager, SmaaNeighborPushConstants, SmaaResolvePushConstants};
use crate::{Fsr3UpscalePushConstants, FsrManager, FsrRcasPushConstants};
use crate::{TaaManager, TaaPushConstants, TaaSharpenPushConstants};
use crate::{VelocityManager, VelocityPushConstants};
use mochi_rhi::{
	self as rhi, BlendState, ColorAttachmentBuilder, Format, LoadOp, PipelineGraphics, PipelineGraphicsBuilder, PipelineLayout,
	PipelineLayoutBuilder, PushConstantSlot, RenderTargetBuilder, ShaderStage, StoreOp, VT,
};
use crate::{Camera, DirectionalLight, PointLight, SpotLight};
use mochi_ecs::{WorldTransform, Scene, LocalTransform};
mod effects;
mod views;
mod frame_graph;
mod nodes;
mod render;
pub use nodes::{FrameInfo, NodeFrame, NodeGraph, NodeStage, RenderNode};
use mochi_except::*;



use crate::shaders::{FULLSCREEN_VERT, FXAA_FRAG, PBR_FRAG, PBR_VERT};


#[repr(C, align(16))]
#[derive(Copy, Clone, Debug)]
pub struct ObjectPushConstants {
	pub scene_addr: u64,
	pub vertex_addr: u64,
	pub material_addr: u64,
	pub instance_addr: u64,
	pub material_id: u32,
	pub flags: u32,
	/// The view-projection matrix of the pass.
	pub view_addr: u64,
}

/// The buffers of a frame that every object draw refers to.
#[derive(Copy, Clone, Debug)]
pub struct FrameAddresses {
	/// [`SceneFrameData`](crate::SceneFrameData).
	pub scene: u64,
	pub materials: u64,
}

impl FrameAddresses {
	/// The view-projection matrix of the camera.
	pub fn camera_view(&self) -> u64 {
		self.scene + std::mem::offset_of!(crate::SceneFrameData, view_proj) as u64
	}
}

#[repr(C, align(16))]
#[derive(Copy, Clone, Debug, Default)]
pub struct FxaaPushConstants {
	pub texture_id: u32,
	pub texel_w: f32,
	pub texel_h: f32,
	pub _pad: f32,
}

unsafe impl rhi::NoUninit for ObjectPushConstants {}
unsafe impl rhi::NoUninit for FxaaPushConstants {}

#[derive(Copy, Clone, Debug, Default)]
pub struct CpuWaitTimes {
	pub acquire_ns: u64,
	pub present_ns: u64,
}

/// What the frame graph's passes record with: pipelines, settings and this frame's draw lists.
struct Renderers {
	render_queue: RenderQueue,
	shadow_queue: RenderQueue,
	fxaa_pipeline: Option<Arc<dyn PipelineGraphics>>,
	fxaa_layout: Option<Arc<dyn PipelineLayout>>,
	smaa_manager: Option<SmaaManager>,
	velocity_manager: Option<VelocityManager>,
	taa_manager: Option<TaaManager>,
	fsr_manager: Option<FsrManager>,
	frame_gen_manager: Option<FsrFrameGenManager>,
	post_process: Option<PostProcessManager>,
	effects: Option<effects::PostEffectRenderer>,
	environment: Option<EnvironmentManager>,
	ssao: Option<SsaoManager>,
	gi: Option<GiManager>,
	fog: Option<VolumetricFog>,
	world_gi: Option<WorldGi>,
	depth_prepass: Option<DepthPrepass>,
	particle_renderer: Option<ParticleRenderer>,
	sprite_renderer: Option<crate::SpriteRenderer>,
	cluster_manager: Option<ClusterManager>,
	shadow_manager: Option<ShadowManager>,
	debug_draw: DebugDraw,
	debug_renderer: Option<DebugDrawRenderer>,
	hud_draw: HudDraw,
	hud_renderer: Option<HudRenderer>,
}

pub struct RenderingSystem {
	cmd_buffers: Vec<Box<dyn rhi::Command>>,
	frame_buffers: [SceneFrameBuffer; FRAME_SLOTS],
	prev_view_proj: Option<[f32; 16]>,
	prev_jitter: [f32; 2],
	views: views::Views,
	material_storage: MaterialStorage,
	skins: crate::scene::SkinCache,
	texture_manager: Option<TextureManager>,
	default_template: Option<Arc<MaterialTemplate>>,
	transparent_template: Option<Arc<MaterialTemplate>>,
	custom_object_templates: HashMap<(u64, bool, bool), Arc<MaterialTemplate>>,
	pipeline_depth_format: Format,
	pipeline_samples: rhi::MsaaSamples,
	default_material: Option<Arc<MaterialInstance>>,
	transparent_material: Option<Arc<MaterialInstance>>,
	aa_mode: AntiAliasingMode,
	renderers: Renderers,
	graph_pool: TexturePool,
	default_tonemap: Option<crate::LoadedPostEffect>,
	nodes: Vec<(NodeStage, Box<dyn RenderNode>)>,
	frame_gen_enabled: bool,
	frame_gen_phase: FrameGenPhase,
	fg_curr_idx: usize,
	fg_prev_idx: usize,
	last_phase_a_time: Option<std::time::Instant>,
	phase_a_duration: std::time::Duration,
	gpu_profiler: GpuProfiler,
	cpu_wait: CpuWaitTimes,
	frame_index: u64,
	/// Presents so far. Frame generation presents twice for each `frame_index`.
	presents: u64,
	// Kept last so all GPU resources owned by RenderingSystem drop before the RHI context.
	gpu: Arc<rhi::GpuContext>,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum FrameGenPhase {
	Generate,
	PresentReal,
}

/// The buffers that the CPU writes for a view are there once for each view and frame in flight: first those of the frame's own
/// image, then those of each [`SubViewport`](crate::SubViewport).
pub(crate) const FRAME_SLOTS: usize = RenderingSystem::MAX_FRAMES_IN_FLIGHT as usize * (1 + views::MAX_SUB_VIEWPORTS);

impl RenderingSystem {
	/// The engine architecture is fixed at MAX_FRAMES_IN_FLIGHT = 2 for full double buffering.
	pub const MAX_FRAMES_IN_FLIGHT: u32 = 2;

	pub fn new(gpu: Arc<rhi::GpuContext>) -> Result<Self, String> {
		let mut cmd_buffers = Vec::with_capacity(Self::MAX_FRAMES_IN_FLIGHT as usize);
		for _ in 0..Self::MAX_FRAMES_IN_FLIGHT {
			cmd_buffers.push(
				gpu
					.command_manager
					.allocate_graphics_command()
					.map_err(|e| format!("Failed to allocate graphics command: {e}"))?,
			);
		}

		Ok(Self {
			cmd_buffers,
			frame_buffers: std::array::from_fn(|_| SceneFrameBuffer::new()),
			views: views::Views::default(),
			prev_view_proj: None,
			prev_jitter: [0.0; 2],
			material_storage: MaterialStorage::new(),
			skins: crate::scene::SkinCache::default(),
			texture_manager: None,
			default_template: None,
			transparent_template: None,
			custom_object_templates: HashMap::new(),
			pipeline_depth_format: Format::Depth32f,
			pipeline_samples: rhi::MsaaSamples::Off,
			default_material: None,
			transparent_material: None,
			aa_mode: AntiAliasingMode::Off,
			renderers: Renderers {
				render_queue: RenderQueue::new(),
				shadow_queue: RenderQueue::new(),
				fxaa_pipeline: None,
				fxaa_layout: None,
				smaa_manager: None,
				velocity_manager: None,
				taa_manager: None,
				fsr_manager: None,
				frame_gen_manager: None,
				post_process: None,
				effects: None,
				environment: None,
				ssao: None,
				gi: None,
				fog: None,
				world_gi: None,
				depth_prepass: None,
				particle_renderer: None,
				sprite_renderer: None,
				cluster_manager: None,
				shadow_manager: None,
				debug_draw: DebugDraw::new(),
				debug_renderer: None,
				hud_draw: HudDraw::new(),
				hud_renderer: None,
			},
			graph_pool: TexturePool::new(),
			default_tonemap: None,
			nodes: Vec::new(),
			frame_gen_enabled: false,
			frame_gen_phase: FrameGenPhase::Generate,
			fg_curr_idx: 0,
			fg_prev_idx: 1,
			last_phase_a_time: None,
			phase_a_duration: std::time::Duration::from_millis(16),
			gpu_profiler: GpuProfiler::new(Self::MAX_FRAMES_IN_FLIGHT as usize),
			cpu_wait: CpuWaitTimes::default(),
			frame_index: 0,
			presents: 0,
			gpu,
		})
	}

	/// Controlled escape hatch to the underlying RHI context.
	pub fn gpu(&self) -> &Arc<rhi::GpuContext> {
		&self.gpu
	}

	pub fn debug_draw(&self) -> &DebugDraw {
		&self.renderers.debug_draw
	}

	pub fn debug_draw_mut(&mut self) -> &mut DebugDraw {
		&mut self.renderers.debug_draw
	}

	pub fn hud_draw(&self) -> &HudDraw {
		&self.renderers.hud_draw
	}

	pub fn hud_draw_mut(&mut self) -> &mut HudDraw {
		&mut self.renderers.hud_draw
	}

	pub fn set_hdri_equirect_tex(&mut self, tex_id: Option<u32>) {
		if let Some(env) = &mut self.renderers.environment {
			env.set_hdri_equirect_tex(tex_id);
		}
	}

	pub fn init_pipeline(&mut self, color_format: Format, depth_format: Format, samples: rhi::MsaaSamples) {
		mochi_verb!("Initializing PBR graphics pipeline");
		self.pipeline_depth_format = depth_format;
		self.pipeline_samples = samples;

		let gpu = Arc::clone(&self.gpu);
		let device = gpu.device.as_ref();
		let alloc = gpu.allocator.as_ref();
		let pipemng = gpu.pipeline_manager.as_ref();
		let uploader = gpu.uploader.as_ref();

		let texture_manager = TextureManager::new(device, alloc, uploader);
		self.texture_manager = Some(texture_manager);

		let template = MaterialTemplate::new(
			pipemng,
			PBR_VERT.entry_point(pipemng.shader_format()),
			false,
			PBR_FRAG.entry_point(pipemng.shader_format()),
			BlendMode::Opaque,
			false,
			HDR_COLOR_FORMAT,
			depth_format,
			std::mem::size_of::<ObjectPushConstants>() as u32,
			samples,
		)
		.expect("Failed to create the PBR material template");

		let transparent_template = MaterialTemplate::new(
			pipemng,
			PBR_VERT.entry_point(pipemng.shader_format()),
			false,
			PBR_FRAG.entry_point(pipemng.shader_format()),
			BlendMode::Transparent,
			false,
			HDR_COLOR_FORMAT,
			depth_format,
			std::mem::size_of::<ObjectPushConstants>() as u32,
			samples,
		)
		.expect("Failed to create the PBR material template");

		let default_mat = MaterialInstance::new_default(Arc::clone(&template));
		let transparent_mat = MaterialInstance::new_default(Arc::clone(&transparent_template));
		self.material_storage.register(Arc::clone(&default_mat));
		self.material_storage.register(Arc::clone(&transparent_mat));
		self.material_storage.update_gpu(alloc, uploader);

		let fxaa_vert = FULLSCREEN_VERT.build(pipemng)
			.expect("Failed to create FXAA vertex shader");
		let fxaa_frag = FXAA_FRAG.build(pipemng)
			.expect("Failed to create FXAA fragment shader");
		let fxaa_layout = PipelineLayoutBuilder::new(vec![PushConstantSlot {
			stage: ShaderStage::Pixel,
			types: vec![VT::new(std::mem::size_of::<FxaaPushConstants>() as u64, 4, Format::Undefined, 1)],
		}])
		.build(pipemng)
		.expect("Failed to create FXAA layout");
		let fxaa_pipeline = PipelineGraphicsBuilder::new(fxaa_layout.as_ref(), vec![fxaa_vert.as_ref(), fxaa_frag.as_ref()])
			.color_targets(&[rhi::ColorTargetState::new(color_format, BlendState::DISABLED)])
			.build(pipemng)
			.expect("Failed to create FXAA pipeline");
		self.renderers.fxaa_layout = Some(fxaa_layout);
		self.renderers.fxaa_pipeline = Some(fxaa_pipeline);

		let smaa_manager = SmaaManager::new(device, alloc, pipemng, uploader, color_format);
		self.renderers.smaa_manager = Some(smaa_manager);

		let velocity_manager = VelocityManager::new(pipemng);
		self.renderers.velocity_manager = Some(velocity_manager);

		let taa_manager = TaaManager::new(pipemng, alloc, color_format);
		self.renderers.taa_manager = Some(taa_manager);

		let fsr_manager = FsrManager::new(pipemng, alloc, color_format);
		self.renderers.fsr_manager = Some(fsr_manager);

		let frame_gen_manager = FsrFrameGenManager::new(pipemng, alloc, color_format);
		self.renderers.frame_gen_manager = Some(frame_gen_manager);

		let post_process = PostProcessManager::new(pipemng, alloc, color_format);
		self.renderers.post_process = Some(post_process);
		self.renderers.effects = Some(effects::PostEffectRenderer::new(pipemng));

		let environment = EnvironmentManager::new(device, alloc, pipemng, depth_format, samples);
		self.renderers.environment = Some(environment);

		let ssao = SsaoManager::new(pipemng, alloc);
		self.renderers.ssao = Some(ssao);
		self.renderers.gi = Some(GiManager::new(pipemng));
		self.renderers.fog = Some(VolumetricFog::new(pipemng));
		self.renderers.world_gi = Some(WorldGi::new(pipemng));
		self.renderers.depth_prepass = Some(DepthPrepass::new(pipemng));
		self.renderers.particle_renderer = Some(ParticleRenderer::new(pipemng));
		self.renderers.sprite_renderer = Some(crate::SpriteRenderer::new(pipemng));

		self.renderers.debug_renderer = Some(DebugDrawRenderer::new(pipemng, color_format, depth_format, rhi::MsaaSamples::Off));
		self.renderers.hud_renderer = Some(HudRenderer::new(pipemng, color_format));

		match ClusterManager::new(pipemng) {
			Ok(cm) => {
				mochi_verb!("Clustered Forward light manager initialized");
				self.renderers.cluster_manager = Some(cm);
			}
			Err(err) => {
				mochi_error!("Failed to initialize Clustered Forward manager: {err}");
			}
		}

		match ShadowManager::new(pipemng, alloc) {
			Ok(sm) => {
				mochi_verb!("Cascaded Shadow Map manager initialized (4 cascades, 2048x2048)");
				self.renderers.shadow_manager = Some(sm);
			}
			Err(err) => {
				mochi_error!("Failed to initialize Cascaded Shadow Map manager: {err}");
			}
		}

		mochi_verb!(
			"PBR graphics pipeline initialized. Opaque Template ID: {}, Transparent Template ID: {}, Samples: {:?}",
			template.id(),
			transparent_template.id(),
			samples
		);

		self.default_template = Some(template);
		self.transparent_template = Some(transparent_template);
		self.default_material = Some(default_mat);
		self.transparent_material = Some(transparent_mat);
	}

	/// The tonemapping effect used when a scene's effect list has none (the asset manager sets the engine's).
	pub fn set_default_tonemap(&mut self, effect: Option<crate::LoadedPostEffect>) {
		self.default_tonemap = effect;
	}

	pub fn has_default_tonemap(&self) -> bool {
		self.default_tonemap.is_some()
	}

	/// Adds `node`'s passes to every frame at `stage`, after the nodes already there. Replaces a node of the same name.
	pub fn add_node(&mut self, stage: NodeStage, node: Box<dyn RenderNode>) {
		self.remove_node(node.name());
		self.nodes.push((stage, node));
	}

	/// Removes the node named `name`; returns whether there was one.
	pub fn remove_node(&mut self, name: &str) -> bool {
		let before = self.nodes.len();
		self.nodes.retain(|(_, n)| n.name() != name);
		self.nodes.len() != before
	}

	pub fn aa_mode(&self) -> AntiAliasingMode {
		self.aa_mode
	}

	pub fn draw_stats(&self) -> (crate::DrawStats, crate::DrawStats) {
		(self.renderers.render_queue.stats(), self.renderers.shadow_queue.view_stats())
	}

	/// Per-pass GPU time of the most recently completed frame (one or two frames behind in the swapchain path).
	pub fn gpu_timings(&self) -> GpuPassTimings {
		self.gpu_profiler.latest().clone()
	}

	/// CPU time the last `render` call spent blocked in swapchain acquire and present.
	pub fn cpu_wait_times(&self) -> CpuWaitTimes {
		self.cpu_wait
	}

	pub fn frame_gen_enabled(&self) -> bool {
		self.frame_gen_enabled
	}

	pub fn is_frame_gen_present_phase(&self) -> bool {
		self.frame_gen_enabled && self.frame_gen_phase == FrameGenPhase::PresentReal
	}

	pub fn set_frame_generation(&mut self, display: &mut dyn rhi::RenderSurface, enabled: bool) {
		if self.frame_gen_enabled != enabled {
			self.frame_gen_enabled = enabled;
			self.frame_gen_phase = FrameGenPhase::Generate;
			self.fg_curr_idx = 0;
			self.fg_prev_idx = 1;
			if let Some(fg) = &mut self.renderers.frame_gen_manager {
				fg.has_history = false;
			}

			let msaa_samples = self.aa_mode.required_msaa();
			if display.msaa_samples() != rhi::MsaaSamples::Off {
				display.set_msaa(rhi::MsaaSamples::Off);
			}

			self.set_template_samples(msaa_samples);

			mochi_log!(
				"FSR 3.1 Frame Generation toggled: {}",
				if enabled { "ENABLED (Paced 2-Phase)" } else { "DISABLED" }
			);
		}
	}

	pub fn set_aa_mode(&mut self, display: &mut dyn rhi::RenderSurface, mode: AntiAliasingMode) {
		if self.aa_mode == mode {
			return;
		}

		let gpu = Arc::clone(&self.gpu);
		let device = gpu.device.as_ref();

		device.wait_idle();

		self.aa_mode = mode;

		let msaa_samples = mode.required_msaa();
		if display.msaa_samples() != rhi::MsaaSamples::Off {
			display.set_msaa(rhi::MsaaSamples::Off);
		}

		self.set_template_samples(msaa_samples);

		if let Some(fg) = &mut self.renderers.frame_gen_manager {
			fg.free_targets();
		}

		mochi_log!("Anti-Aliasing mode set to: {}", mode.name());
	}

	fn set_template_samples(&mut self, samples: rhi::MsaaSamples) {
		let pipemng = self.gpu.pipeline_manager.as_ref();
		let builtin = self.default_template.iter().chain(&self.transparent_template);
		for template in builtin.chain(self.custom_object_templates.values()) {
			template.set_msaa(pipemng, samples);
		}
		self.pipeline_samples = samples;
	}

	pub fn set_msaa(&mut self, display: &mut dyn rhi::RenderSurface, samples: rhi::MsaaSamples) {
		if display.msaa_samples() != rhi::MsaaSamples::Off {
			display.set_msaa(rhi::MsaaSamples::Off);
		}

		self.set_template_samples(samples);

		mochi_log!("MSAA changed to {:?}", samples);
	}

	pub fn texture_manager(&self) -> Option<&TextureManager> {
		self.texture_manager.as_ref()
	}

	pub fn texture_manager_mut(&mut self) -> Option<&mut TextureManager> {
		self.texture_manager.as_mut()
	}

	pub fn default_material(&self) -> Option<Arc<MaterialInstance>> {
		self.default_material.as_ref().map(Arc::clone)
	}

	pub fn default_template(&self) -> Option<Arc<MaterialTemplate>> {
		self.default_template.as_ref().map(Arc::clone)
	}

	pub fn transparent_template(&self) -> Option<Arc<MaterialTemplate>> {
		self.transparent_template.as_ref().map(Arc::clone)
	}

	/// The template of a project's shaders; the engine's stand in for the ones that are `None`.
	pub fn get_or_create_custom_material_template(
		&mut self,
		vert: Option<&EntryPoint>,
		frag: Option<&EntryPoint>,
		is_transparent: bool,
		double_sided: bool,
	) -> Result<Arc<MaterialTemplate>, String> {
		let mut h = std::hash::DefaultHasher::new();
		[vert, frag].map(|e| e.map(|e| (&e.name, &e.code))).hash(&mut h);
		let key = (h.finish(), is_transparent, double_sided);
		if let Some(tpl) = self.custom_object_templates.get(&key) {
			return Ok(Arc::clone(tpl));
		}

		let pipemng = self.gpu.pipeline_manager.as_ref();
		let blend = if is_transparent {
			BlendMode::Transparent
		} else {
			BlendMode::Opaque
		};
		let format = pipemng.shader_format();
		let tpl = MaterialTemplate::new(
			pipemng,
			vert.unwrap_or_else(|| PBR_VERT.entry_point(format)),
			vert.is_some(),
			frag.unwrap_or_else(|| PBR_FRAG.entry_point(format)),
			blend,
			double_sided,
			HDR_COLOR_FORMAT,
			self.pipeline_depth_format,
			std::mem::size_of::<ObjectPushConstants>() as u32,
			self.pipeline_samples,
		)?;
		self.custom_object_templates.insert(key, Arc::clone(&tpl));
		Ok(tpl)
	}

	pub fn transparent_material(&self) -> Option<Arc<MaterialInstance>> {
		self.transparent_material.as_ref().map(Arc::clone)
	}

	pub fn material_storage_mut(&mut self) -> &mut MaterialStorage {
		&mut self.material_storage
	}
}


#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn test_object_push_constants_layout() {
		assert_eq!(
			std::mem::size_of::<ObjectPushConstants>(),
			48,
			"ObjectPushConstants must be 48 bytes to match mesh.qw and pbr.qw"
		);

		let dummy = ObjectPushConstants {
			scene_addr: 0,
			vertex_addr: 0,
			material_addr: 0,
			instance_addr: 0,
			material_id: 0,
			flags: 0,
			view_addr: 0,
		};

		let base = &dummy as *const _ as usize;
		let scene_addr_offset = &dummy.scene_addr as *const _ as usize - base;
		let vertex_addr_offset = &dummy.vertex_addr as *const _ as usize - base;
		let material_addr_offset = &dummy.material_addr as *const _ as usize - base;
		let instance_addr_offset = &dummy.instance_addr as *const _ as usize - base;
		let material_id_offset = &dummy.material_id as *const _ as usize - base;

		assert_eq!(scene_addr_offset, 0);
		assert_eq!(vertex_addr_offset, 8);
		assert_eq!(material_addr_offset, 16);
		assert_eq!(instance_addr_offset, 24);
		assert_eq!(material_id_offset, 32);
		assert_eq!(std::mem::offset_of!(ObjectPushConstants, view_addr), 40);
	}
}
