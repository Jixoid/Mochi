// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::Arc;
use mochi_material::{BlendMode, MaterialInstance, MaterialStorage, MaterialTemplate, PassKind, TextureManager};
use crate::AntiAliasingMode;
use crate::ClusterManager;
use crate::Fsr3FrameGenPushConstants;
use crate::FsrFrameGenManager;
use crate::FullscreenBlitPushConstants;
use crate::{
	DebugDraw, DebugDrawRenderer, EnvironmentManager, HDR_COLOR_FORMAT, HudDraw, HudRenderer, ParticleRenderer, PostProcessManager,
	SsaoManager, srgb_to_linear_rgba,
};
use crate::{MAX_DIRECTIONAL_LIGHTS, SceneFrameBuffer};
use crate::{DepthPrepass, GpuPass, GpuPassTimings, GpuProfiler, RenderQueue};
use crate::{
	CASCADE_COUNT, MAX_SHADOW_CASTING_POINT_LIGHTS, MAX_SHADOW_CASTING_SPOT_LIGHTS, POINT_SHADOW_MAP_SIZE, SHADOW_MAP_SIZE,
	SPOT_SHADOW_MAP_SIZE, ShadowManager, record_shadow_casters,
};
use crate::{SmaaBlendPushConstants, SmaaEdgePushConstants, SmaaManager, SmaaNeighborPushConstants, SmaaResolvePushConstants};
use crate::{Fsr3UpscalePushConstants, FsrManager, FsrRcasPushConstants};
use crate::{TaaManager, TaaPushConstants, TaaSharpenPushConstants};
use crate::{VelocityManager, VelocityPushConstants};
use mochi_rhi::{
	self as rhi, BlendState, ColorAttachmentBuilder, DepthAttachmentBuilder, Format, Image2Builder, LoadOp, PipelineGraphics,
	PipelineGraphicsBuilder, PipelineLayout, PipelineLayoutBuilder, PushConstantSlot, RenderTargetBuilder, Sampler2Builder, ShaderBuilder,
	ShaderStage, StoreOp, VT, View2Builder,
};
use mochi_scene::{
	CameraComponent, DirectionalLightComponent, PointLightComponent, Scene, SkeletonComponent, SpotLightComponent, TransformComponent,
};
mod offscreen;
mod render;
use mochi_except::*;

type MsaaAttachments = (Box<dyn rhi::Image2>, Box<dyn rhi::View2>, Box<dyn rhi::Image2>, Box<dyn rhi::View2>);


static PBR_VERT_SPV: &[u8] = include_bytes!("../../../../res/shaders/pbr.vert.spv");
static PBR_FRAG_SPV: &[u8] = include_bytes!("../../../../res/shaders/pbr.frag.spv");
static FULLSCREEN_VERT_SPV: &[u8] = include_bytes!("../../../../res/shaders/fullscreen.vert.spv");
static FXAA_FRAG_SPV: &[u8] = include_bytes!("../../../../res/shaders/fxaa.frag.spv");


#[repr(C, align(16))]
#[derive(Copy, Clone, Debug)]
pub struct ObjectPushConstants {
	pub scene_addr: u64,
	pub vertex_addr: u64,
	pub material_addr: u64,
	pub instance_addr: u64,
	pub material_id: u32,
	pub flags: u32,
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

pub struct MsaaOffscreenAttachments {
	pub color_image: Box<dyn rhi::Image2>,
	pub color_view: Box<dyn rhi::View2>,
	pub depth_image: Box<dyn rhi::Image2>,
	pub depth_view: Box<dyn rhi::View2>,
}

pub struct OffscreenSceneTarget {
	pub color_image: Box<dyn rhi::Image2>,
	pub color_view: Box<dyn rhi::View2>,
	pub depth_image: Box<dyn rhi::Image2>,
	pub depth_view: Box<dyn rhi::View2>,
	pub descriptor_id: u32,
	pub depth_descriptor_id: u32,
	pub width: u32,
	pub height: u32,
	pub color_format: Format,
	pub depth_format: Format,
	pub msaa_samples: rhi::MsaaSamples,
	pub msaa_attachments: Option<MsaaOffscreenAttachments>,
}

pub struct HistoryTarget {
	pub image: Box<dyn rhi::Image2>,
	pub view: Box<dyn rhi::View2>,
	pub descriptor_id: u32,
	pub width: u32,
	pub height: u32,
	pub format: Format,
}


#[derive(Copy, Clone, Debug, Default)]
pub struct CpuWaitTimes {
	pub acquire_ns: u64,
	pub present_ns: u64,
}

pub struct RenderingSystem {
	cmd_buffers: Vec<Box<dyn rhi::Command>>,
	frame_buffers: [SceneFrameBuffer; Self::MAX_FRAMES_IN_FLIGHT as usize],
	prev_view_proj: Option<[f32; 16]>,
	prev_jitter: [f32; 2],
	material_storage: MaterialStorage,
	render_queue: RenderQueue,
	texture_manager: Option<TextureManager>,
	default_template: Option<Arc<MaterialTemplate>>,
	transparent_template: Option<Arc<MaterialTemplate>>,
	custom_object_templates: HashMap<(u64, bool), Arc<MaterialTemplate>>,
	pipeline_depth_format: Format,
	pipeline_samples: rhi::MsaaSamples,
	default_material: Option<Arc<MaterialInstance>>,
	transparent_material: Option<Arc<MaterialInstance>>,
	aa_mode: AntiAliasingMode,
	offscreen_targets: [Option<OffscreenSceneTarget>; Self::MAX_FRAMES_IN_FLIGHT as usize],
	history_target: Option<HistoryTarget>,
	fxaa_pipeline: Option<Arc<dyn PipelineGraphics>>,
	fxaa_layout: Option<Arc<dyn PipelineLayout>>,
	fxaa_sampler: Option<Box<dyn rhi::Sampler2>>,
	point_sampler: Option<Box<dyn rhi::Sampler2>>,
	smaa_manager: Option<SmaaManager>,
	velocity_manager: Option<VelocityManager>,
	taa_manager: Option<TaaManager>,
	fsr_manager: Option<FsrManager>,
	frame_gen_manager: Option<FsrFrameGenManager>,
	post_process: Option<PostProcessManager>,
	environment: Option<EnvironmentManager>,
	ssao: Option<SsaoManager>,
	depth_prepass: Option<DepthPrepass>,
	particle_renderer: Option<ParticleRenderer>,
	frame_gen_enabled: bool,
	frame_gen_phase: FrameGenPhase,
	fg_curr_idx: usize,
	fg_prev_idx: usize,
	last_phase_a_time: Option<std::time::Instant>,
	phase_a_duration: std::time::Duration,
	cluster_manager: Option<ClusterManager>,
	shadow_manager: Option<ShadowManager>,
	shadow_queue: RenderQueue,
	gpu_profiler: GpuProfiler,
	cpu_wait: CpuWaitTimes,
	debug_draw: DebugDraw,
	debug_renderer: Option<DebugDrawRenderer>,
	hud_draw: HudDraw,
	hud_renderer: Option<HudRenderer>,
	frame_index: u64,
	// Kept last so all GPU resources owned by RenderingSystem drop before the RHI context.
	gpu: Arc<rhi::GpuContext>,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum FrameGenPhase {
	Generate,
	PresentReal,
}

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
			frame_buffers: [SceneFrameBuffer::new(), SceneFrameBuffer::new()],
			prev_view_proj: None,
			prev_jitter: [0.0; 2],
			material_storage: MaterialStorage::new(),
			render_queue: RenderQueue::new(),
			texture_manager: None,
			default_template: None,
			transparent_template: None,
			custom_object_templates: HashMap::new(),
			pipeline_depth_format: Format::Depth32f,
			pipeline_samples: rhi::MsaaSamples::Off,
			default_material: None,
			transparent_material: None,
			aa_mode: AntiAliasingMode::Off,
			offscreen_targets: [None, None],
			history_target: None,
			fxaa_pipeline: None,
			fxaa_layout: None,
			fxaa_sampler: None,
			point_sampler: None,
			smaa_manager: None,
			velocity_manager: None,
			taa_manager: None,
			fsr_manager: None,
			frame_gen_manager: None,
			post_process: None,
			environment: None,
			ssao: None,
			depth_prepass: None,
			particle_renderer: None,
			frame_gen_enabled: false,
			frame_gen_phase: FrameGenPhase::Generate,
			fg_curr_idx: 0,
			fg_prev_idx: 1,
			last_phase_a_time: None,
			phase_a_duration: std::time::Duration::from_millis(16),
			cluster_manager: None,
			shadow_manager: None,
			shadow_queue: RenderQueue::new(),
			gpu_profiler: GpuProfiler::new(Self::MAX_FRAMES_IN_FLIGHT as usize),
			cpu_wait: CpuWaitTimes::default(),
			debug_draw: DebugDraw::new(),
			debug_renderer: None,
			hud_draw: HudDraw::new(),
			hud_renderer: None,
			frame_index: 0,
			gpu,
		})
	}

	/// Controlled escape hatch to the underlying RHI context.
	pub fn gpu(&self) -> &Arc<rhi::GpuContext> {
		&self.gpu
	}

	pub fn debug_draw(&self) -> &DebugDraw {
		&self.debug_draw
	}

	pub fn debug_draw_mut(&mut self) -> &mut DebugDraw {
		&mut self.debug_draw
	}

	pub fn hud_draw(&self) -> &HudDraw {
		&self.hud_draw
	}

	pub fn hud_draw_mut(&mut self) -> &mut HudDraw {
		&mut self.hud_draw
	}

	pub fn set_hdri_equirect_tex(&mut self, tex_id: Option<u32>) {
		if let Some(env) = &mut self.environment {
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

		let template = MaterialTemplate::new_forward(
			pipemng,
			PBR_VERT_SPV,
			PBR_FRAG_SPV,
			BlendMode::Opaque,
			HDR_COLOR_FORMAT,
			depth_format,
			std::mem::size_of::<ObjectPushConstants>() as u32,
			samples,
		);

		let transparent_template = MaterialTemplate::new_forward(
			pipemng,
			PBR_VERT_SPV,
			PBR_FRAG_SPV,
			BlendMode::Transparent,
			HDR_COLOR_FORMAT,
			depth_format,
			std::mem::size_of::<ObjectPushConstants>() as u32,
			samples,
		);

		let default_mat = MaterialInstance::new_default(Arc::clone(&template));
		let transparent_mat = MaterialInstance::new_default(Arc::clone(&transparent_template));
		self.material_storage.register(Arc::clone(&default_mat));
		self.material_storage.register(Arc::clone(&transparent_mat));
		self.material_storage.update_gpu(alloc, uploader);

		let fxaa_vert = ShaderBuilder::new(ShaderStage::Vertex, FULLSCREEN_VERT_SPV, "main")
			.build(pipemng)
			.expect("Failed to create FXAA vertex shader");
		let fxaa_frag = ShaderBuilder::new(ShaderStage::Pixel, FXAA_FRAG_SPV, "main")
			.build(pipemng)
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
		let fxaa_sampler = Sampler2Builder::new(
			[rhi::SamplerAddressMode::ClampToEdge; 3],
			rhi::SamplerFilter::Linear,
			rhi::SamplerFilter::Linear,
		)
		.build(alloc);

		self.fxaa_layout = Some(fxaa_layout);
		self.fxaa_pipeline = Some(fxaa_pipeline);
		self.fxaa_sampler = Some(fxaa_sampler);

		let smaa_manager = SmaaManager::new(device, alloc, pipemng, uploader, color_format);
		self.smaa_manager = Some(smaa_manager);

		let point_sampler = Sampler2Builder::new(
			[rhi::SamplerAddressMode::ClampToEdge; 3],
			rhi::SamplerFilter::Nearest,
			rhi::SamplerFilter::Nearest,
		)
		.build(alloc);
		self.point_sampler = Some(point_sampler);

		let velocity_manager = VelocityManager::new(pipemng, alloc);
		self.velocity_manager = Some(velocity_manager);

		let taa_manager = TaaManager::new(pipemng, alloc, color_format);
		self.taa_manager = Some(taa_manager);

		let fsr_manager = FsrManager::new(pipemng, alloc, color_format);
		self.fsr_manager = Some(fsr_manager);

		let frame_gen_manager = FsrFrameGenManager::new(pipemng, alloc, color_format);
		self.frame_gen_manager = Some(frame_gen_manager);

		let post_process = PostProcessManager::new(pipemng, alloc, color_format);
		self.post_process = Some(post_process);

		let environment = EnvironmentManager::new(device, alloc, pipemng, depth_format, samples);
		self.environment = Some(environment);

		let ssao = SsaoManager::new(pipemng, alloc);
		self.ssao = Some(ssao);
		self.depth_prepass = Some(DepthPrepass::new(pipemng));
		self.particle_renderer = Some(ParticleRenderer::new(pipemng));

		self.debug_renderer = Some(DebugDrawRenderer::new(pipemng, color_format, depth_format, rhi::MsaaSamples::Off));
		self.hud_renderer = Some(HudRenderer::new(pipemng, color_format));

		match ClusterManager::new(pipemng, alloc) {
			Ok(cm) => {
				mochi_verb!("Clustered Forward light manager initialized");
				self.cluster_manager = Some(cm);
			}
			Err(err) => {
				mochi_error!("Failed to initialize Clustered Forward manager: {err}");
			}
		}

		match ShadowManager::new(pipemng, alloc) {
			Ok(sm) => {
				mochi_verb!("Cascaded Shadow Map manager initialized (4 cascades, 2048x2048)");
				self.shadow_manager = Some(sm);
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

	pub fn aa_mode(&self) -> AntiAliasingMode {
		self.aa_mode
	}

	pub fn draw_stats(&self) -> (crate::DrawStats, crate::DrawStats) {
		(self.render_queue.stats(), self.shadow_queue.view_stats())
	}

	/// Per-pass GPU time of the most recently completed frame (one or two frames behind in the swapchain path).
	pub fn gpu_timings(&self) -> GpuPassTimings {
		self.gpu_profiler.latest()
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
		let gpu = Arc::clone(&self.gpu);
		let pipemng = gpu.pipeline_manager.as_ref();

		if self.frame_gen_enabled != enabled {
			self.frame_gen_enabled = enabled;
			self.frame_gen_phase = FrameGenPhase::Generate;
			self.fg_curr_idx = 0;
			self.fg_prev_idx = 1;
			if let Some(fg) = &mut self.frame_gen_manager {
				fg.has_history = false;
			}

			let msaa_samples = self.aa_mode.required_msaa();
			if display.msaa_samples() != rhi::MsaaSamples::Off {
				display.set_msaa(rhi::MsaaSamples::Off);
			}

			if let Some(template) = &self.default_template {
				template.set_msaa(pipemng, msaa_samples);
			}
			if let Some(transparent_template) = &self.transparent_template {
				transparent_template.set_msaa(pipemng, msaa_samples);
			}

			let width = display.width();
			let height = display.height();
			let (render_w, render_h) = self.aa_mode.render_extent(width, height);
			if let Some(target) = display.render_target(0) {
				let depth_fmt = target.depth_format().unwrap_or(Format::Depth32f);
				for frame_idx in 0..Self::MAX_FRAMES_IN_FLIGHT as usize {
					self.ensure_offscreen_target(render_w, render_h, HDR_COLOR_FORMAT, depth_fmt, msaa_samples, frame_idx);
				}
			}

			mochi_log!(
				"FSR 3.1 Frame Generation toggled: {}",
				if enabled { "ENABLED (Paced 2-Phase)" } else { "DISABLED" }
			);
		}
	}

	pub fn velocity_target(&self) -> Option<&crate::velocity::VelocityTarget> {
		self.velocity_manager.as_ref().and_then(|v| v.target(0))
	}

	pub fn history_target(&self) -> Option<&HistoryTarget> {
		self.history_target.as_ref()
	}

	pub fn set_aa_mode(&mut self, display: &mut dyn rhi::RenderSurface, mode: AntiAliasingMode) {
		if self.aa_mode == mode {
			return;
		}

		let gpu = Arc::clone(&self.gpu);
		let device = gpu.device.as_ref();
		let pipemng = gpu.pipeline_manager.as_ref();

		device.wait_idle();

		self.aa_mode = mode;

		let msaa_samples = mode.required_msaa();
		if display.msaa_samples() != rhi::MsaaSamples::Off {
			display.set_msaa(rhi::MsaaSamples::Off);
		}

		self.pipeline_samples = msaa_samples;
		if let Some(template) = &self.default_template {
			template.set_msaa(pipemng, msaa_samples);
		}
		if let Some(transparent_template) = &self.transparent_template {
			transparent_template.set_msaa(pipemng, msaa_samples);
		}
		for tpl in self.custom_object_templates.values() {
			tpl.set_msaa(pipemng, msaa_samples);
		}

		let width = display.width();
		let height = display.height();
		let (render_w, render_h) = mode.render_extent(width, height);
		if let Some(target) = display.render_target(0) {
			let depth_fmt = target.depth_format().unwrap_or(Format::Depth32f);
			for frame_idx in 0..Self::MAX_FRAMES_IN_FLIGHT as usize {
				self.ensure_offscreen_target(render_w, render_h, HDR_COLOR_FORMAT, depth_fmt, msaa_samples, frame_idx);
			}
		}

		if let Some(smaa) = &mut self.smaa_manager {
			smaa.has_history = false;
		}

		if let Some(taa) = &mut self.taa_manager {
			taa.has_history = false;
		}

		if let Some(fsr) = &mut self.fsr_manager {
			fsr.free_targets();
		}

		if let Some(fg) = &mut self.frame_gen_manager {
			fg.free_targets();
		}

		mochi_log!("Anti-Aliasing mode set to: {}", mode.name());
	}

	pub fn ensure_offscreen_target(
		&mut self,
		width: u32,
		height: u32,
		color_format: Format,
		depth_format: Format,
		msaa_samples: rhi::MsaaSamples,
		frame_idx: usize,
	) {
		let gpu = Arc::clone(&self.gpu);
		let device = gpu.device.as_ref();
		let alloc = gpu.allocator.as_ref();
		let needs_msaa = msaa_samples.count() > 1;

		if let Some(target) = &mut self.offscreen_targets[frame_idx]
			&& target.width == width
			&& target.height == height
			&& target.color_format == color_format
			&& target.depth_format == depth_format
		{
			if target.msaa_samples == msaa_samples {
				return;
			}

			target.msaa_samples = msaa_samples;
			if needs_msaa {
				let (msaa_col_img, msaa_col_view, msaa_depth_img, msaa_depth_view) =
					Self::create_msaa_attachments(alloc, width, height, color_format, depth_format, msaa_samples);
				target.msaa_attachments = Some(MsaaOffscreenAttachments {
					color_image: msaa_col_img,
					color_view: msaa_col_view,
					depth_image: msaa_depth_img,
					depth_view: msaa_depth_view,
				});
			} else {
				target.msaa_attachments = None;
			}
			return;
		}

		let color_image = Image2Builder::new(width, height, color_format)
			.usage(rhi::ImageUsage::ColorAttachment | rhi::ImageUsage::Sampled)
			.build(alloc);
		let color_view = View2Builder::new(color_image.as_ref(), color_format).build(alloc);

		let depth_image = Image2Builder::new(width, height, depth_format)
			.usage(rhi::ImageUsage::DepthStencilAttachment | rhi::ImageUsage::Sampled)
			.build(alloc);
		let depth_view = View2Builder::new(depth_image.as_ref(), depth_format).build(alloc);

		let descriptor_id = if let Some(sampler) = &self.fxaa_sampler {
			device.write_texture_descriptor(color_view.as_ref(), sampler.as_ref())
		} else {
			0
		};

		let depth_descriptor_id = if let Some(sampler) = &self.point_sampler {
			device.write_texture_descriptor(depth_view.as_ref(), sampler.as_ref())
		} else {
			0
		};

		let msaa_attachments = if needs_msaa {
			let (msaa_col_img, msaa_col_view, msaa_depth_img, msaa_depth_view) =
				Self::create_msaa_attachments(alloc, width, height, color_format, depth_format, msaa_samples);
			Some(MsaaOffscreenAttachments {
				color_image: msaa_col_img,
				color_view: msaa_col_view,
				depth_image: msaa_depth_img,
				depth_view: msaa_depth_view,
			})
		} else {
			None
		};

		self.offscreen_targets[frame_idx] = Some(OffscreenSceneTarget {
			color_image,
			color_view,
			depth_image,
			depth_view,
			descriptor_id,
			depth_descriptor_id,
			width,
			height,
			color_format,
			depth_format,
			msaa_samples,
			msaa_attachments,
		});
	}

	fn create_msaa_attachments(
		alloc: &dyn rhi::Allocator,
		width: u32,
		height: u32,
		color_format: Format,
		depth_format: Format,
		samples: rhi::MsaaSamples,
	) -> MsaaAttachments {
		let col_img = Image2Builder::new(width, height, color_format)
			.usage(rhi::ImageUsage::ColorAttachment | rhi::ImageUsage::TransientAttachment)
			.samples(samples)
			.build(alloc);
		let col_view = View2Builder::new(col_img.as_ref(), color_format).build(alloc);

		let depth_img = Image2Builder::new(width, height, depth_format)
			.usage(rhi::ImageUsage::DepthStencilAttachment | rhi::ImageUsage::TransientAttachment)
			.samples(samples)
			.build(alloc);
		let depth_view = View2Builder::new(depth_img.as_ref(), depth_format).build(alloc);

		(col_img, col_view, depth_img, depth_view)
	}

	pub fn set_msaa(&mut self, display: &mut dyn rhi::RenderSurface, samples: rhi::MsaaSamples) {
		let gpu = Arc::clone(&self.gpu);
		let pipemng = gpu.pipeline_manager.as_ref();

		if display.msaa_samples() != rhi::MsaaSamples::Off {
			display.set_msaa(rhi::MsaaSamples::Off);
		}

		if let Some(template) = &self.default_template {
			template.set_msaa(pipemng, samples);
		}
		if let Some(transparent_template) = &self.transparent_template {
			transparent_template.set_msaa(pipemng, samples);
		}

		let width = display.width();
		let height = display.height();
		let (render_w, render_h) = self.aa_mode.render_extent(width, height);
		if let Some(target) = display.render_target(0) {
			let depth_fmt = target.depth_format().unwrap_or(Format::Depth32f);
			for frame_idx in 0..Self::MAX_FRAMES_IN_FLIGHT as usize {
				self.ensure_offscreen_target(render_w, render_h, HDR_COLOR_FORMAT, depth_fmt, samples, frame_idx);
			}
		}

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

	pub fn get_or_create_custom_material_template(
		&mut self,
		frag_spv: &[u8],
		is_transparent: bool,
	) -> Result<Arc<MaterialTemplate>, String> {
		let mut h = std::hash::DefaultHasher::new();
		frag_spv.hash(&mut h);
		let key = (h.finish(), is_transparent);
		if let Some(tpl) = self.custom_object_templates.get(&key) {
			return Ok(Arc::clone(tpl));
		}

		let pipemng = self.gpu.pipeline_manager.as_ref();
		let blend = if is_transparent {
			BlendMode::Transparent
		} else {
			BlendMode::Opaque
		};
		let tpl = MaterialTemplate::try_new_forward(
			pipemng,
			PBR_VERT_SPV,
			frag_spv,
			blend,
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
			"ObjectPushConstants must be 48 bytes (40 B shader block padded to 16) to match pbr.vert and pbr.frag"
		);

		let dummy = ObjectPushConstants {
			scene_addr: 0,
			vertex_addr: 0,
			material_addr: 0,
			instance_addr: 0,
			material_id: 0,
			flags: 0,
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
	}
}
