/*
	This file is part of QAOS

	This file is licensed under the GNU General Public License version 3 (GPL3).

	You should have received a copy of the GNU General Public License
	along with QAOS. If not, see <https://www.gnu.org/licenses/>.

	Copyright (c) 2025-2026 by Kadir Aydın.
*/


use std::sync::Arc;
use mochi_material::{BlendMode, MaterialInstance, MaterialStorage, MaterialTemplate, PassKind, TextureManager};
use crate::AntiAliasingMode;
use crate::ClusterManager;
use crate::Fsr3FrameGenPushConstants;
use crate::FsrFrameGenManager;
use crate::FullscreenBlitPushConstants;
use crate::{DebugDraw, DebugDrawRenderer};
use crate::{MAX_DIRECTIONAL_LIGHTS, SceneFrameBuffer};
use crate::RenderQueue;
use crate::{CASCADE_COUNT, MAX_SHADOW_CASTING_SPOT_LIGHTS, SHADOW_MAP_SIZE, SPOT_SHADOW_MAP_SIZE, ShadowManager, ShadowPushConstants};
use crate::{SmaaBlendPushConstants, SmaaEdgePushConstants, SmaaManager, SmaaNeighborPushConstants, SmaaResolvePushConstants};
use crate::{Fsr3UpscalePushConstants, FsrManager, FsrRcasPushConstants};
use crate::{TaaManager, TaaPushConstants, TaaSharpenPushConstants};
use crate::{VelocityManager, VelocityPushConstants};
use mochi_rhi::{
	self as rhi, BlendState, ColorAttachmentBuilder, DepthAttachmentBuilder, Format, Image2Builder, LoadOp, PipelineGraphics,
	PipelineGraphicsBuilder, PipelineLayout, PipelineLayoutBuilder, PushConstantSlot, RenderTargetBuilder, Sampler2Builder, ShaderBuilder,
	ShaderStage, StoreOp, VT, View2Builder,
};
use mochi_scene::{CameraComponent, DirectionalLightComponent, Scene, SkeletonComponent, SpotLightComponent, TransformComponent};
use mochi_display::Display;
use mochi_except::*;

type MsaaAttachments = (Box<dyn rhi::Image2>, Box<dyn rhi::View2>, Box<dyn rhi::Image2>, Box<dyn rhi::View2>);


static PBR_VERT_SPV: &[u8] = include_bytes!("../../../res/shaders/pbr.vert.spv");
static PBR_FRAG_SPV: &[u8] = include_bytes!("../../../res/shaders/pbr.frag.spv");
static FULLSCREEN_VERT_SPV: &[u8] = include_bytes!("../../../res/shaders/fullscreen.vert.spv");
static FXAA_FRAG_SPV: &[u8] = include_bytes!("../../../res/shaders/fxaa.frag.spv");


#[repr(C, align(16))]
#[derive(Copy, Clone, Debug)]
pub struct ObjectPushConstants {
	pub model: [f32; 16],
	pub scene_addr: u64,
	pub vertex_addr: u64,
	pub material_addr: u64,
	pub joint_addr: u64,
	pub material_id: u32,
	pub flags: u32,
	pub _pad: [u32; 2],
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
	frame_gen_enabled: bool,
	frame_gen_phase: FrameGenPhase,
	fg_curr_idx: usize,
	fg_prev_idx: usize,
	last_phase_a_time: Option<std::time::Instant>,
	phase_a_duration: std::time::Duration,
	cluster_manager: Option<ClusterManager>,
	shadow_manager: Option<ShadowManager>,
	shadow_queue: RenderQueue,
	debug_draw: DebugDraw,
	debug_renderer: Option<DebugDrawRenderer>,
	frame_index: u64,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum FrameGenPhase {
	Generate,
	PresentReal,
}

impl RenderingSystem {
	/// The engine architecture is fixed at MAX_FRAMES_IN_FLIGHT = 2 for full double buffering.
	pub const MAX_FRAMES_IN_FLIGHT: u32 = 2;

	pub fn new(cmdmng: &dyn rhi::CommandManager) -> Result<Self, String> {
		let mut cmd_buffers = Vec::with_capacity(Self::MAX_FRAMES_IN_FLIGHT as usize);
		for _ in 0..Self::MAX_FRAMES_IN_FLIGHT {
			cmd_buffers.push(
				cmdmng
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
			frame_gen_enabled: false,
			frame_gen_phase: FrameGenPhase::Generate,
			fg_curr_idx: 0,
			fg_prev_idx: 1,
			last_phase_a_time: None,
			phase_a_duration: std::time::Duration::from_millis(16),
			cluster_manager: None,
			shadow_manager: None,
			shadow_queue: RenderQueue::new(),
			debug_draw: DebugDraw::new(),
			debug_renderer: None,
			frame_index: 0,
		})
	}

	pub fn debug_draw(&self) -> &DebugDraw {
		&self.debug_draw
	}

	pub fn debug_draw_mut(&mut self) -> &mut DebugDraw {
		&mut self.debug_draw
	}

	#[allow(clippy::too_many_arguments)]
	pub fn init_pipeline(
		&mut self,
		device: &dyn rhi::Device,
		alloc: &dyn rhi::Allocator,
		pipemng: &dyn rhi::PipelineManager,
		uploader: &dyn rhi::Uploader,
		color_format: Format,
		depth_format: Format,
		samples: rhi::MsaaSamples,
	) {
		mochi_verb!("Initializing PBR graphics pipeline");

		let texture_manager = TextureManager::new(device, alloc, uploader);
		self.texture_manager = Some(texture_manager);

		let template = MaterialTemplate::new_forward(
			pipemng,
			PBR_VERT_SPV,
			PBR_FRAG_SPV,
			BlendMode::Opaque,
			color_format,
			depth_format,
			std::mem::size_of::<ObjectPushConstants>() as u32,
			samples,
		);

		let transparent_template = MaterialTemplate::new_forward(
			pipemng,
			PBR_VERT_SPV,
			PBR_FRAG_SPV,
			BlendMode::Transparent,
			color_format,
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

		self.debug_renderer = Some(DebugDrawRenderer::new(pipemng, color_format, depth_format, samples));

		match ClusterManager::new(pipemng, alloc) {
			Ok(cm) => {
				mochi_verb!("Clustered Forward light manager initialized");
				self.cluster_manager = Some(cm);
			}
			Err(err) => {
				mochi_warn!("Failed to initialize Clustered Forward manager: {err}");
			}
		}

		match ShadowManager::new(pipemng, alloc) {
			Ok(sm) => {
				mochi_verb!("Cascaded Shadow Map manager initialized (4 cascades, 2048x2048)");
				self.shadow_manager = Some(sm);
			}
			Err(err) => {
				mochi_warn!("Failed to initialize Cascaded Shadow Map manager: {err}");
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

	pub fn frame_gen_enabled(&self) -> bool {
		self.frame_gen_enabled
	}

	pub fn is_frame_gen_present_phase(&self) -> bool {
		self.frame_gen_enabled && self.frame_gen_phase == FrameGenPhase::PresentReal
	}

	pub fn set_frame_generation(
		&mut self,
		device: &dyn rhi::Device,
		alloc: &dyn rhi::Allocator,
		pipemng: &dyn rhi::PipelineManager,
		display: &mut Display,
		enabled: bool,
	) {
		if self.frame_gen_enabled != enabled {
			self.frame_gen_enabled = enabled;
			self.frame_gen_phase = FrameGenPhase::Generate;
			self.fg_curr_idx = 0;
			self.fg_prev_idx = 1;
			if let Some(fg) = &mut self.frame_gen_manager {
				fg.has_history = false;
			}

			let msaa_samples = self.aa_mode.required_msaa();
			let display_msaa = if self.aa_mode.is_post_process() || self.frame_gen_enabled {
				rhi::MsaaSamples::Off
			} else {
				msaa_samples
			};

			if display.msaa_samples() != display_msaa {
				display.set_msaa(display_msaa);
			}

			if let Some(template) = &self.default_template {
				template.set_msaa(pipemng, msaa_samples);
			}
			if let Some(transparent_template) = &self.transparent_template {
				transparent_template.set_msaa(pipemng, msaa_samples);
			}

			if self.frame_gen_enabled || self.aa_mode.is_post_process() {
				let width = display.width();
				let height = display.height();
				let (render_w, render_h) = self.aa_mode.render_extent(width, height);
				if let Some(target) = display.render_target(0) {
					for frame_idx in 0..Self::MAX_FRAMES_IN_FLIGHT as usize {
						self.ensure_offscreen_target(
							device,
							alloc,
							render_w,
							render_h,
							target.color_formats().first().copied().unwrap_or(Format::Undefined),
							target.depth_format().unwrap_or(Format::Undefined),
							msaa_samples,
							frame_idx,
						);
					}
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

	pub fn set_aa_mode(
		&mut self,
		device: &dyn rhi::Device,
		alloc: &dyn rhi::Allocator,
		pipemng: &dyn rhi::PipelineManager,
		display: &mut Display,
		mode: AntiAliasingMode,
	) {
		if self.aa_mode == mode {
			return;
		}

		device.wait_idle();

		self.aa_mode = mode;

		let msaa_samples = mode.required_msaa();
		let display_msaa = if mode.is_post_process() || self.frame_gen_enabled {
			rhi::MsaaSamples::Off
		} else {
			msaa_samples
		};

		if display.msaa_samples() != display_msaa {
			display.set_msaa(display_msaa);
		}

		if let Some(template) = &self.default_template {
			template.set_msaa(pipemng, msaa_samples);
		}
		if let Some(transparent_template) = &self.transparent_template {
			transparent_template.set_msaa(pipemng, msaa_samples);
		}

		if mode.is_post_process() || self.frame_gen_enabled {
			let width = display.width();
			let height = display.height();
			let (render_w, render_h) = mode.render_extent(width, height);
			if let Some(target) = display.render_target(0) {
				for frame_idx in 0..Self::MAX_FRAMES_IN_FLIGHT as usize {
					self.ensure_offscreen_target(
						device,
						alloc,
						render_w,
						render_h,
						target.color_formats().first().copied().unwrap_or(Format::Undefined),
						target.depth_format().unwrap_or(Format::Undefined),
						msaa_samples,
						frame_idx,
					);
				}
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

	#[allow(clippy::too_many_arguments)]
	pub fn ensure_offscreen_target(
		&mut self,
		device: &dyn rhi::Device,
		alloc: &dyn rhi::Allocator,
		width: u32,
		height: u32,
		color_format: Format,
		depth_format: Format,
		msaa_samples: rhi::MsaaSamples,
		frame_idx: usize,
	) {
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

	pub fn set_msaa(
		&mut self,
		device: &dyn rhi::Device,
		alloc: &dyn rhi::Allocator,
		pipemng: &dyn rhi::PipelineManager,
		display: &mut Display,
		samples: rhi::MsaaSamples,
	) {
		let display_msaa = if self.frame_gen_enabled || self.aa_mode.is_post_process() {
			rhi::MsaaSamples::Off
		} else {
			samples
		};

		if display.msaa_samples() != display_msaa {
			display.set_msaa(display_msaa);
		}

		if let Some(template) = &self.default_template {
			template.set_msaa(pipemng, samples);
		}
		if let Some(transparent_template) = &self.transparent_template {
			transparent_template.set_msaa(pipemng, samples);
		}

		if self.frame_gen_enabled || self.aa_mode.is_post_process() {
			let width = display.width();
			let height = display.height();
			let (render_w, render_h) = self.aa_mode.render_extent(width, height);
			if let Some(target) = display.render_target(0) {
				for frame_idx in 0..Self::MAX_FRAMES_IN_FLIGHT as usize {
					self.ensure_offscreen_target(
						device,
						alloc,
						render_w,
						render_h,
						target.color_formats().first().copied().unwrap_or(Format::Undefined),
						target.depth_format().unwrap_or(Format::Undefined),
						samples,
						frame_idx,
					);
				}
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

	pub fn transparent_material(&self) -> Option<Arc<MaterialInstance>> {
		self.transparent_material.as_ref().map(Arc::clone)
	}

	pub fn material_storage_mut(&mut self) -> &mut MaterialStorage {
		&mut self.material_storage
	}

	#[allow(clippy::too_many_arguments)]
	pub fn render(
		&mut self,
		cmdmng: &dyn rhi::CommandManager,
		display: &mut Display,
		device: &dyn rhi::Device,
		alloc: &dyn rhi::Allocator,
		pipemng: &dyn rhi::PipelineManager,
		uploader: &dyn rhi::Uploader,
		scene: &Scene,
		time: f32,
		delta_time: f32,
	) {
		if self.frame_gen_enabled && self.frame_gen_phase == FrameGenPhase::PresentReal {
			// Optional pacing when VSync is disabled: wait until half of Phase A's duration has elapsed
			if !display.vsync()
				&& let Some(last_time) = self.last_phase_a_time
			{
				let target_half = self.phase_a_duration / 2;
				let elapsed = last_time.elapsed();
				if elapsed < target_half {
					let wait_time = target_half - elapsed;
					if wait_time.as_micros() > 500 {
						std::thread::sleep(wait_time - std::time::Duration::from_micros(200));
					}
					while last_time.elapsed() < target_half {
						std::hint::spin_loop();
					}
				}
			}

			let frame = (self.frame_index as usize) % (Self::MAX_FRAMES_IN_FLIGHT as usize);
			let img_idx = display.acquire_next_image();
			let width = display.width();
			let height = display.height();

			let cmd = &mut self.cmd_buffers[frame];
			cmd.begin();

			if let (Some(fg), Some(swapchain_target)) = (&self.frame_gen_manager, display.render_target(img_idx))
				&& let Some(fg_targets) = &fg.targets
			{
				let target_no_depth = swapchain_target.without_depth().clear_color([0.0, 0.0, 0.0, 1.0]);
				cmd.record_graphics(target_no_depth.as_ref(), |pass| {
					pass.set_viewport_and_scissor(width, height);
					pass.bind_pipeline(fg.blit_pipeline.as_ref());

					let pc = FullscreenBlitPushConstants {
						texture_id: fg_targets.color_descriptor_ids[self.fg_curr_idx],
						_pad0: 0,
						_pad1: 0,
						_pad2: 0,
					};
					pass.push_constant(rhi::ShaderStage::Pixel, 0, &pc);
					pass.draw(3, 1, 0, 0);
				});
			}

			cmd.end();
			cmdmng.submit_sync(cmd.as_ref());
			display.present(cmd.as_ref(), img_idx);

			// Transition back to Generate phase for next frame
			self.frame_gen_phase = FrameGenPhase::Generate;
			self.fg_prev_idx = self.fg_curr_idx;
			self.fg_curr_idx = 1 - self.fg_curr_idx;
			return;
		}

		let phase_a_start = std::time::Instant::now();

		let frame = (self.frame_index as usize) % (Self::MAX_FRAMES_IN_FLIGHT as usize);
		let img_idx = display.acquire_next_image();

		let width = display.width();
		let height = display.height();
		let aspect = if height > 0 { width as f32 / height as f32 } else { 1.0 };
		let is_post_process = self.aa_mode.is_post_process() || self.frame_gen_enabled;
		let (render_w, render_h) = self.aa_mode.render_extent(width, height);
		let target_w = if is_post_process { render_w } else { width };
		let target_h = if is_post_process { render_h } else { height };
		let fg_curr_idx = self.fg_curr_idx;
		let fg_prev_idx = self.fg_prev_idx;

		let (cam_transform, camera) = scene.active_camera().map(|(_e, t, c)| (t, c)).unwrap_or_else(|| {
			let default_t = TransformComponent(mochi_math::Transform::from_translation(mochi_math::Vec3::new(0.0, 1.0, 3.0)));
			(default_t, CameraComponent::default())
		});

		let clear_color = camera.clear_color;

		let mut cascade_view_proj = [[[mochi_math::Mat4x4::IDENTITY.to_array(); 4]; MAX_DIRECTIONAL_LIGHTS]; 1][0];
		let mut cascade_shadow_ids = [[0u32; 4]; MAX_DIRECTIONAL_LIGHTS];
		let cascade_split_depths = [2.5, 8.0, 24.0, 80.0];
		let mut spot_shadow_view_proj = [[mochi_math::Mat4x4::IDENTITY.to_array(); MAX_SHADOW_CASTING_SPOT_LIGHTS]; 1][0];
		let mut spot_shadow_ids = [0u32; MAX_SHADOW_CASTING_SPOT_LIGHTS];

		if let Some(sm) = &mut self.shadow_manager {
			for (light_idx, (_e, (t, light))) in scene
				.world()
				.query::<(&TransformComponent, &DirectionalLightComponent)>()
				.iter()
				.take(MAX_DIRECTIONAL_LIGHTS)
				.enumerate()
			{
				if light.cast_shadows {
					let dir = t.rotation * light.direction;
					sm.ensure_cascade_set(device, alloc, frame, light_idx).ok();
					sm.update_cascades(frame, light_idx, &camera, &cam_transform, aspect, dir);
					cascade_view_proj[light_idx] = sm.cascade_view_proj(frame, light_idx);
					cascade_shadow_ids[light_idx] = sm.cascade_shadow_ids(frame, light_idx);
				}
			}

			let mut spot_slot = 0;
			for (_e, (t, light)) in scene.world().query::<(&TransformComponent, &SpotLightComponent)>().iter() {
				if light.cast_shadows && spot_slot < MAX_SHADOW_CASTING_SPOT_LIGHTS {
					let pos = t.translation;
					let dir = t.rotation * mochi_math::Vec3::new(0.0, 0.0, -1.0);
					sm.ensure_spot_shadow_set(device, alloc, frame, spot_slot).ok();
					sm.update_spot_shadow(frame, spot_slot, pos, dir, light.outer_cone_angle_deg, light.radius);
					spot_shadow_view_proj[spot_slot] = sm.spot_shadow_view_proj(frame, spot_slot);
					spot_shadow_ids[spot_slot] = sm.spot_shadow_id(frame, spot_slot);
					spot_slot += 1;
				}
			}
			sm.active_spot_counts[frame] = spot_slot;
		}

		let (grid_addr, pt_index_addr, spot_index_addr) = if let Some(cm) = &self.cluster_manager {
			(
				cm.grid_address(frame),
				cm.point_index_list_address(frame),
				cm.spot_index_list_address(frame),
			)
		} else {
			(0, 0, 0)
		};

		self.frame_index += 1;
		let jitter = if self.aa_mode.needs_camera_jitter() {
			crate::aa::get_subpixel_jitter(self.aa_mode, self.frame_index)
		} else {
			(0.0, 0.0)
		};

		let mip_bias = if self.aa_mode.is_fsr() && render_w < width {
			// AMD FSR recommendation: log2(render_width / display_width)
			(render_w as f32 / width as f32).log2()
		} else {
			0.0
		};

		// Update frame scene buffer (Camera + Dynamic Lights + Shadows + MipBias)
		let (curr_vp, curr_jitter) = self.frame_buffers[frame].update(
			alloc,
			uploader,
			scene,
			&cam_transform,
			&camera,
			aspect,
			time,
			delta_time,
			grid_addr,
			pt_index_addr,
			spot_index_addr,
			target_w,
			target_h,
			cascade_view_proj,
			cascade_split_depths,
			cascade_shadow_ids,
			spot_shadow_view_proj,
			spot_shadow_ids,
			jitter,
			mip_bias,
			self.prev_view_proj,
			self.prev_jitter,
		);
		self.prev_view_proj = Some(curr_vp);
		self.prev_jitter = curr_jitter;

		// Update GPU buffers for active skeletons
		for (_entity, skeleton) in scene.world().query::<&mut SkeletonComponent>().iter() {
			skeleton.update_gpu(alloc, uploader);
		}

		let camera_frustum = crate::queue::Frustum::from_view_proj(&curr_vp);

		// Extract packets for ShadowCaster pass (uncullable by camera frustum so off-screen casters still cast shadows)
		self
			.shadow_queue
			.extract_from_scene(scene, PassKind::ShadowCaster, cam_transform.translation, None, &mut self.material_storage);

		// Extract packets and sort for ForwardLit pass (with camera frustum culling)
		self.render_queue.extract_from_scene(
			scene,
			PassKind::ForwardLit,
			cam_transform.translation,
			Some(&camera_frustum),
			&mut self.material_storage,
		);

		// Update material storage GPU buffer
		self.material_storage.update_gpu(alloc, uploader);

		if is_post_process && let Some(target) = display.render_target(0) {
			let msaa_samples = self.aa_mode.required_msaa();
			self.ensure_offscreen_target(
				device,
				alloc,
				target_w,
				target_h,
				target.color_formats().first().copied().unwrap_or(Format::Undefined),
				target.depth_format().unwrap_or(Format::Undefined),
				msaa_samples,
				frame,
			);
		}

		let scene_addr = self.frame_buffers[frame].address();
		let material_addr = self.material_storage.buffer_address();

		if let Some(dr) = &mut self.debug_renderer {
			dr.upload(alloc, uploader, frame, &self.debug_draw);
		}

		let cmd = &mut self.cmd_buffers[frame];
		cmd.begin();

		// Cascaded Shadow Map render passes for all active shadow-casting directional lights
		if let Some(sm) = &self.shadow_manager {
			for light_idx in 0..MAX_DIRECTIONAL_LIGHTS {
				if let Some(set) = &sm.cascade_sets[frame][light_idx] {
					for cascade in set.cascades.iter().take(CASCADE_COUNT) {
						let cascade_target = RenderTargetBuilder::new(SHADOW_MAP_SIZE, SHADOW_MAP_SIZE)
							.depth(
								DepthAttachmentBuilder::new(cascade.image.as_ref(), cascade.view.as_ref(), Format::Depth32f)
									.load_op(LoadOp::Clear)
									.store_op(StoreOp::Store)
									.build(),
							)
							.build(device);

						cmd.record_graphics(cascade_target.as_ref(), |pass| {
							pass.set_viewport_and_scissor(SHADOW_MAP_SIZE, SHADOW_MAP_SIZE);
							pass.bind_pipeline(sm.pipeline.as_ref());

							let view_proj = mochi_math::Mat4x4::from_array(cascade.view_proj);

							for packet in &self.shadow_queue.packets {
								let model = mochi_math::Mat4x4::from_array(packet.model_matrix);
								let mvp = (view_proj * model).to_array();

								let pc = ShadowPushConstants {
									mvp,
									vertex_addr: packet.vertex_buffer_addr,
									joint_addr: packet.joint_buffer_addr,
								};

								pass.push_constant(rhi::ShaderStage::Vertex, 0, &pc);

								if packet.is_indexed && packet.index_count > 0 {
									if let Some(index_buf) = packet.mesh.index_buffer() {
										pass.bind_index_buffer(index_buf, 0, rhi::IndexType::Uint32);
										pass.draw_indexed(packet.index_count, 1, 0, 0, 0);
									} else {
										pass.draw(packet.vertex_count, 1, 0, 0);
									}
								} else {
									pass.draw(packet.vertex_count, 1, 0, 0);
								}
							}
						});
					}
				}
			}

			// Spot Light Shadow Map render passes for all active shadow-casting spot lights
			for slot in 0..sm.active_spot_counts[frame] {
				if let Some(spot) = &sm.spot_shadow_sets[frame][slot] {
					let spot_target = RenderTargetBuilder::new(SPOT_SHADOW_MAP_SIZE, SPOT_SHADOW_MAP_SIZE)
						.depth(
							DepthAttachmentBuilder::new(spot.image.as_ref(), spot.view.as_ref(), Format::Depth32f)
								.load_op(LoadOp::Clear)
								.store_op(StoreOp::Store)
								.build(),
						)
						.build(device);

					cmd.record_graphics(spot_target.as_ref(), |pass| {
						pass.set_viewport_and_scissor(SPOT_SHADOW_MAP_SIZE, SPOT_SHADOW_MAP_SIZE);
						pass.bind_pipeline(sm.pipeline.as_ref());

						let view_proj = mochi_math::Mat4x4::from_array(spot.view_proj);

						for packet in &self.shadow_queue.packets {
							let model = mochi_math::Mat4x4::from_array(packet.model_matrix);
							let mvp = (view_proj * model).to_array();

							let pc = ShadowPushConstants {
								mvp,
								vertex_addr: packet.vertex_buffer_addr,
								joint_addr: packet.joint_buffer_addr,
							};

							pass.push_constant(rhi::ShaderStage::Vertex, 0, &pc);

							if packet.is_indexed && packet.index_count > 0 {
								if let Some(index_buf) = packet.mesh.index_buffer() {
									pass.bind_index_buffer(index_buf, 0, rhi::IndexType::Uint32);
									pass.draw_indexed(packet.index_count, 1, 0, 0, 0);
								} else {
									pass.draw(packet.vertex_count, 1, 0, 0);
								}
							} else {
								pass.draw(packet.vertex_count, 1, 0, 0);
							}
						}
					});
				}
			}
		}

		// Clustered Forward compute dispatch (Camera AABBs + Light Culling)
		if let Some(cm) = &mut self.cluster_manager {
			let proj = camera.projection_matrix(aspect);
			let inv_proj = proj.inverse();
			cm.update_camera(cmd.as_mut(), inv_proj.to_array(), camera.near, camera.far);
			cm.cull_lights(cmd.as_mut(), scene_addr, frame);
		}

		if is_post_process {
			if let Some(offscreen) = &self.offscreen_targets[frame] {
				let target_builder = if let Some(msaa) = &offscreen.msaa_attachments {
					RenderTargetBuilder::new(target_w, target_h)
						.samples(offscreen.msaa_samples)
						.colors(&[
							ColorAttachmentBuilder::new(msaa.color_image.as_ref(), msaa.color_view.as_ref(), offscreen.color_format)
								.resolve(offscreen.color_image.as_ref(), offscreen.color_view.as_ref())
								.load_op(LoadOp::Clear)
								.store_op(StoreOp::DontCare)
								.clear_color([clear_color.x, clear_color.y, clear_color.z, clear_color.w])
								.build(),
						])
						.depth(
							DepthAttachmentBuilder::new(msaa.depth_image.as_ref(), msaa.depth_view.as_ref(), offscreen.depth_format)
								.resolve(offscreen.depth_image.as_ref(), offscreen.depth_view.as_ref())
								.load_op(LoadOp::Clear)
								.store_op(StoreOp::DontCare)
								.build(),
						)
				} else {
					RenderTargetBuilder::new(target_w, target_h)
						.colors(&[ColorAttachmentBuilder::new(
							offscreen.color_image.as_ref(),
							offscreen.color_view.as_ref(),
							offscreen.color_format,
						)
						.load_op(LoadOp::Clear)
						.store_op(StoreOp::Store)
						.clear_color([clear_color.x, clear_color.y, clear_color.z, clear_color.w])
						.build()])
						.depth(
							DepthAttachmentBuilder::new(
								offscreen.depth_image.as_ref(),
								offscreen.depth_view.as_ref(),
								offscreen.depth_format,
							)
							.load_op(LoadOp::Clear)
							.store_op(StoreOp::Store)
							.build(),
						)
				};

				let scene_target = target_builder.build(device);

				cmd.record_graphics(scene_target.as_ref(), |pass| {
					Self::record_scene_packets(pass, target_w, target_h, &self.render_queue, scene_addr, material_addr);
					if let Some(dr) = &self.debug_renderer {
						dr.record(pass, target_w, target_h, scene_addr, frame, self.debug_draw.draw_grid);
					}
				});

				// On-demand Velocity Buffer generation (only if active mode or Frame Gen requires it)
				if self.aa_mode.needs_velocity() || self.frame_gen_enabled {
					if let Some(vm) = &mut self.velocity_manager {
						vm.ensure_target(device, alloc, target_w, target_h, frame);
						if let Some(vt) = vm.target(frame) {
							let velocity_rt = RenderTargetBuilder::new(target_w, target_h)
								.colors(
									&[ColorAttachmentBuilder::new(vt.image.as_ref(), vt.view.as_ref(), Format::V2Float16)
										.load_op(LoadOp::Clear)
										.store_op(StoreOp::Store)
										.build()],
								)
								.build(device);
							cmd.record_graphics(velocity_rt.as_ref(), |pass| {
								pass.set_viewport_and_scissor(target_w, target_h);
								pass.bind_pipeline(vm.pipeline.as_ref());

								let pc = VelocityPushConstants {
									scene_addr,
									depth_tex_id: offscreen.depth_descriptor_id,
									_pad: 0,
								};
								pass.push_constant(rhi::ShaderStage::Pixel, 0, &pc);
								pass.draw(3, 1, 0, 0);
							});
						}
					}
				} else if let Some(vm) = &mut self.velocity_manager {
					vm.free_target();
				}

				if self.frame_gen_enabled
					&& let Some(fg) = &mut self.frame_gen_manager
				{
					if let Some(swapchain_target) = display.render_target(img_idx) {
						let swapchain_format = swapchain_target.color_formats().first().copied().unwrap_or(Format::Undefined);
						fg.update_swapchain_format(pipemng, swapchain_format);
					}
					fg.ensure_targets(device, alloc, width, height);
				}

				let owned_fg_target = if self.frame_gen_enabled
					&& let Some(fg) = &self.frame_gen_manager
					&& let Some(fg_targets) = &fg.targets
				{
					Some(
						RenderTargetBuilder::new(width, height)
							.colors(&[ColorAttachmentBuilder::new(
								fg_targets.color_images[fg_curr_idx].as_ref(),
								fg_targets.color_views[fg_curr_idx].as_ref(),
								fg.swapchain_color_format,
							)
							.load_op(LoadOp::Clear)
							.store_op(StoreOp::Store)
							.build()])
							.build(device),
					)
				} else {
					None
				};
				let final_output_target = owned_fg_target.as_deref().or_else(|| display.render_target(img_idx));

				if self.aa_mode.is_fxaa() {
					if let (Some(target), Some(fxaa_pipeline)) = (final_output_target, &self.fxaa_pipeline) {
						let target_no_depth = target
							.without_depth()
							.clear_color([clear_color.x, clear_color.y, clear_color.z, clear_color.w]);
						cmd.record_graphics(target_no_depth.as_ref(), |pass| {
							pass.set_viewport_and_scissor(width, height);
							pass.bind_pipeline(fxaa_pipeline.as_ref());

							let pc = FxaaPushConstants {
								texture_id: offscreen.descriptor_id,
								texel_w: 1.0 / width as f32,
								texel_h: 1.0 / height as f32,
								_pad: 0.0,
							};

							pass.push_constant(rhi::ShaderStage::Pixel, 0, &pc);

							pass.draw(3, 1, 0, 0);
						});
					}
				} else if self.aa_mode.is_smaa()
					&& let Some(smaa) = &mut self.smaa_manager
				{
					let needs_history = self.aa_mode.needs_history();
					smaa.ensure_targets(device, alloc, width, height, needs_history);
					if let Some(targets) = &smaa.targets {
						let rt_metrics = [1.0 / width as f32, 1.0 / height as f32, width as f32, height as f32];

						// 1. Pass 1: SMAA Edge Detection (Color)
						let edges_rt = RenderTargetBuilder::new(width, height)
							.colors(&[
								ColorAttachmentBuilder::new(targets.edges_image.as_ref(), targets.edges_view.as_ref(), Format::V2Norm8U)
									.load_op(LoadOp::Clear)
									.store_op(StoreOp::Store)
									.build(),
							])
							.build(device);
						cmd.record_graphics(edges_rt.as_ref(), |pass| {
							pass.set_viewport_and_scissor(width, height);
							pass.bind_pipeline(smaa.edge_pipeline.as_ref());

							let pc = SmaaEdgePushConstants {
								rt_metrics,
								color_tex_id: offscreen.descriptor_id,
								_pad0: 0,
								_pad1: 0,
								_pad2: 0,
							};
							pass.push_constant(rhi::ShaderStage::Vertex | rhi::ShaderStage::Pixel, 0, &pc);
							pass.draw(3, 1, 0, 0);
						});

						// 2. Pass 2: SMAA Blending Weight Calculation
						let blend_rt = RenderTargetBuilder::new(width, height)
							.colors(&[
								ColorAttachmentBuilder::new(targets.blend_image.as_ref(), targets.blend_view.as_ref(), Format::V4Norm8U)
									.load_op(LoadOp::Clear)
									.store_op(StoreOp::Store)
									.build(),
							])
							.build(device);
						cmd.record_graphics(blend_rt.as_ref(), |pass| {
							pass.set_viewport_and_scissor(width, height);
							pass.bind_pipeline(smaa.blend_pipeline.as_ref());

							let subsample_indices = match self.aa_mode {
								AntiAliasingMode::SmaaT2x | AntiAliasingMode::Smaa4x => {
									if (self.frame_index % 2) == 0 {
										[1.0, 1.0, 1.0, 0.0]
									} else {
										[2.0, 2.0, 2.0, 0.0]
									}
								}
								_ => [0.0, 0.0, 0.0, 0.0],
							};

							let pc = SmaaBlendPushConstants {
								rt_metrics,
								subsample_indices,
								edges_tex_id: targets.edges_descriptor_id,
								area_tex_id: smaa.area_descriptor_id,
								search_tex_id: smaa.search_descriptor_id,
								_pad: 0,
							};
							pass.push_constant(rhi::ShaderStage::Vertex | rhi::ShaderStage::Pixel, 0, &pc);
							pass.draw(3, 1, 0, 0);
						});

						let velocity_tex_id = self
							.velocity_manager
							.as_ref()
							.and_then(|v| v.target(frame))
							.map(|vt| vt.descriptor_id)
							.unwrap_or(0);

						if needs_history {
							if let (Some(history_images), Some(history_views), Some(history_descs)) =
								(&targets.history_images, &targets.history_views, &targets.history_descriptor_ids)
							{
								let curr_idx = (self.frame_index % 2) as usize;
								let prev_idx = 1 - curr_idx;

								// 3. Pass 3: SMAA Neighborhood Blending (Reprojected with Velocity in Alpha)
								let history_rt = RenderTargetBuilder::new(width, height)
									.colors(&[ColorAttachmentBuilder::new(
										history_images[curr_idx].as_ref(),
										history_views[curr_idx].as_ref(),
										smaa.swapchain_color_format,
									)
									.load_op(LoadOp::Clear)
									.store_op(StoreOp::Store)
									.build()])
									.build(device);
								cmd.record_graphics(history_rt.as_ref(), |pass| {
									pass.set_viewport_and_scissor(width, height);
									pass.bind_pipeline(smaa.neighbor_reproject_pipeline.as_ref());

									let pc = SmaaNeighborPushConstants {
										rt_metrics,
										color_tex_id: offscreen.descriptor_id,
										blend_tex_id: targets.blend_descriptor_id,
										velocity_tex_id,
										_pad: 0,
									};
									pass.push_constant(rhi::ShaderStage::Vertex | rhi::ShaderStage::Pixel, 0, &pc);
									pass.draw(3, 1, 0, 0);
								});

								// 4. Pass 4: SMAA Temporal Resolve
								if let Some(target) = final_output_target {
									let target_no_depth = target
										.without_depth()
										.clear_color([clear_color.x, clear_color.y, clear_color.z, clear_color.w]);
									cmd.record_graphics(target_no_depth.as_ref(), |pass| {
										pass.set_viewport_and_scissor(width, height);
										pass.bind_pipeline(smaa.resolve_pipeline.as_ref());

										let pc = SmaaResolvePushConstants {
											rt_metrics,
											current_color_tex_id: history_descs[curr_idx],
											previous_color_tex_id: history_descs[prev_idx],
											velocity_tex_id,
											has_history: if smaa.has_history { 1 } else { 0 },
										};
										pass.push_constant(rhi::ShaderStage::Pixel, 0, &pc);
										pass.draw(3, 1, 0, 0);
									});
								}
								smaa.has_history = true;
							}
						} else {
							// 3. Pass 3: SMAA Neighborhood Blending
							if let Some(target) = final_output_target {
								let target_no_depth = target
									.without_depth()
									.clear_color([clear_color.x, clear_color.y, clear_color.z, clear_color.w]);
								cmd.record_graphics(target_no_depth.as_ref(), |pass| {
									pass.set_viewport_and_scissor(width, height);
									pass.bind_pipeline(smaa.neighbor_pipeline.as_ref());

									let pc = SmaaNeighborPushConstants {
										rt_metrics,
										color_tex_id: offscreen.descriptor_id,
										blend_tex_id: targets.blend_descriptor_id,
										velocity_tex_id: 0,
										_pad: 0,
									};
									pass.push_constant(rhi::ShaderStage::Vertex | rhi::ShaderStage::Pixel, 0, &pc);
									pass.draw(3, 1, 0, 0);
								});
							}
						}
					}
				} else if self.aa_mode.is_taa()
					&& let Some(taa) = &mut self.taa_manager
				{
					taa.ensure_targets(device, alloc, width, height);
					if let Some(targets) = &taa.targets {
						let rt_metrics = [1.0 / width as f32, 1.0 / height as f32, width as f32, height as f32];

						let curr_idx = (self.frame_index % 2) as usize;
						let prev_idx = 1 - curr_idx;

						let velocity_tex_id = self
							.velocity_manager
							.as_ref()
							.and_then(|v| v.target(frame))
							.map(|vt| vt.descriptor_id)
							.unwrap_or(0);

						// 1. Pass 1: TAA Resolve (Scene Color + Previous History + Velocity + Depth -> Current History)
						let resolve_rt = RenderTargetBuilder::new(width, height)
							.colors(&[ColorAttachmentBuilder::new(
								targets.history_images[curr_idx].as_ref(),
								targets.history_views[curr_idx].as_ref(),
								taa.swapchain_color_format,
							)
							.load_op(LoadOp::Clear)
							.store_op(StoreOp::Store)
							.build()])
							.build(device);
						cmd.record_graphics(resolve_rt.as_ref(), |pass| {
							pass.set_viewport_and_scissor(width, height);
							pass.bind_pipeline(taa.resolve_pipeline.as_ref());

							let pc = TaaPushConstants {
								rt_metrics,
								color_tex_id: offscreen.descriptor_id,
								history_tex_id: targets.history_descriptor_ids[prev_idx],
								velocity_tex_id,
								depth_tex_id: offscreen.depth_descriptor_id,
								has_history: if taa.has_history { 1 } else { 0 },
								blend_factor: taa.blend_factor,
								_pad: 0.0,
							};
							pass.push_constant(rhi::ShaderStage::Pixel, 0, &pc);
							pass.draw(3, 1, 0, 0);
						});

						// 2. Pass 2: TAA Sharpen / Present
						if let Some(target) = final_output_target {
							let target_no_depth = target
								.without_depth()
								.clear_color([clear_color.x, clear_color.y, clear_color.z, clear_color.w]);
							cmd.record_graphics(target_no_depth.as_ref(), |pass| {
								pass.set_viewport_and_scissor(width, height);
								pass.bind_pipeline(taa.sharpen_pipeline.as_ref());

								let pc = TaaSharpenPushConstants {
									rt_metrics,
									texture_id: targets.history_descriptor_ids[curr_idx],
									sharpness: taa.sharpness,
									_pad0: 0.0,
									_pad1: 0.0,
								};
								pass.push_constant(rhi::ShaderStage::Pixel, 0, &pc);
								pass.draw(3, 1, 0, 0);
							});
						}

						taa.has_history = true;
					}
				} else if self.aa_mode.is_fsr()
					&& let Some(fsr) = &mut self.fsr_manager
				{
					if let Some(swapchain_target) = display.render_target(img_idx) {
						let swapchain_format = swapchain_target.color_formats().first().copied().unwrap_or(Format::Undefined);
						fsr.update_swapchain_format(pipemng, swapchain_format);
					}

					// AMD FidelityFX FSR Temporal Super Resolution
					fsr.ensure_targets(device, alloc, width, height);
					if let Some(targets) = &fsr.targets {
						let curr_idx = (self.frame_index % 2) as usize;
						let prev_idx = 1 - curr_idx;

						let velocity_tex_id = self
							.velocity_manager
							.as_ref()
							.and_then(|v| v.target(frame))
							.map(|vt| vt.descriptor_id)
							.unwrap_or(0);

						let render_metrics = [1.0 / render_w as f32, 1.0 / render_h as f32, render_w as f32, render_h as f32];
						let display_metrics = [1.0 / width as f32, 1.0 / height as f32, width as f32, height as f32];
						let jitter_ndc_x = if jitter.0 != 0.0 { 2.0 * jitter.0 / render_w as f32 } else { 0.0 };
						let jitter_ndc_y = if jitter.1 != 0.0 { 2.0 * jitter.1 / render_h as f32 } else { 0.0 };
						let jitter_params = [jitter_ndc_x, jitter_ndc_y, jitter.0, jitter.1];

						// Pass 1: FSR Temporal Super Resolution Reconstruction
						let resolve_rt = RenderTargetBuilder::new(width, height)
							.colors(&[ColorAttachmentBuilder::new(
								targets.history_images[curr_idx].as_ref(),
								targets.history_views[curr_idx].as_ref(),
								fsr.swapchain_color_format,
							)
							.load_op(LoadOp::Clear)
							.store_op(StoreOp::Store)
							.build()])
							.build(device);
						cmd.record_graphics(resolve_rt.as_ref(), |pass| {
							pass.set_viewport_and_scissor(width, height);
							pass.bind_pipeline(fsr.upscale_pipeline.as_ref());

							let pc = Fsr3UpscalePushConstants {
								render_metrics,
								display_metrics,
								jitter: jitter_params,
								color_tex_id: offscreen.descriptor_id,
								velocity_tex_id,
								depth_tex_id: offscreen.depth_descriptor_id,
								history_tex_id: targets.history_descriptor_ids[prev_idx],
								has_history: if fsr.has_history { 1 } else { 0 },
								blend_factor: fsr.blend_factor,
								_pad0: 0.0,
								_pad1: 0.0,
							};
							pass.push_constant(rhi::ShaderStage::Pixel, 0, &pc);
							pass.draw(3, 1, 0, 0);
						});

						fsr.has_history = true;

						// Pass 2: AMD RCAS (Robust Contrast Adaptive Sharpening)
						if let Some(target) = final_output_target {
							let target_no_depth = target
								.without_depth()
								.clear_color([clear_color.x, clear_color.y, clear_color.z, clear_color.w]);
							cmd.record_graphics(target_no_depth.as_ref(), |pass| {
								pass.set_viewport_and_scissor(width, height);
								pass.bind_pipeline(fsr.rcas_pipeline.as_ref());

								let sharpness = match self.aa_mode {
									AntiAliasingMode::FsrNativeAa => 0.25,
									AntiAliasingMode::FsrQuality => 0.35,
									AntiAliasingMode::FsrBalanced => 0.40,
									AntiAliasingMode::FsrPerformance => 0.45,
									AntiAliasingMode::FsrUltraPerformance => 0.55,
									_ => fsr.sharpness,
								};
								let pc = FsrRcasPushConstants {
									rt_metrics: display_metrics,
									texture_id: targets.history_descriptor_ids[curr_idx],
									sharpness,
									_pad0: 0.0,
									_pad1: 0.0,
								};
								pass.push_constant(rhi::ShaderStage::Pixel, 0, &pc);
								pass.draw(3, 1, 0, 0);
							});
						}
					}
				} else if self.frame_gen_enabled
					&& let Some(target) = final_output_target
					&& let (Some(fg), Some(offscreen)) = (&self.frame_gen_manager, &self.offscreen_targets[frame])
				{
					let target_no_depth = target
						.without_depth()
						.clear_color([clear_color.x, clear_color.y, clear_color.z, clear_color.w]);
					cmd.record_graphics(target_no_depth.as_ref(), |pass| {
						pass.set_viewport_and_scissor(width, height);
						pass.bind_pipeline(fg.blit_pipeline.as_ref());

						let pc = FullscreenBlitPushConstants {
							texture_id: offscreen.descriptor_id,
							_pad0: 0,
							_pad1: 0,
							_pad2: 0,
						};
						pass.push_constant(rhi::ShaderStage::Pixel, 0, &pc);
						pass.draw(3, 1, 0, 0);
					});
				}
			}
		} else if let Some(target) = display.render_target(img_idx) {
			let target_clear = target.clear_color([clear_color.x, clear_color.y, clear_color.z, clear_color.w]);
			cmd.record_graphics(target_clear.as_ref(), |pass| {
				Self::record_scene_packets(pass, width, height, &self.render_queue, scene_addr, material_addr);
				if let Some(dr) = &self.debug_renderer {
					dr.record(pass, width, height, scene_addr, frame, self.debug_draw.draw_grid);
				}
			});
		}

		let offscreen_depth_id = self.offscreen_targets[frame].as_ref().map(|o| o.depth_descriptor_id).unwrap_or(0);
		let velocity_tex_id = self
			.velocity_manager
			.as_ref()
			.and_then(|v| v.target(frame))
			.map(|vt| vt.descriptor_id)
			.unwrap_or(0);
		let display_metrics = [1.0 / width as f32, 1.0 / height as f32, width as f32, height as f32];

		if self.frame_gen_enabled
			&& let Some(fg) = &mut self.frame_gen_manager
			&& let Some(fg_targets) = &fg.targets
		{
			if fg.has_history {
				// Pass 1: Render Generated Frame into img_idx
				if let Some(swapchain_target) = display.render_target(img_idx) {
					let target_no_depth = swapchain_target
						.without_depth()
						.clear_color([clear_color.x, clear_color.y, clear_color.z, clear_color.w]);
					cmd.record_graphics(target_no_depth.as_ref(), |pass| {
						pass.set_viewport_and_scissor(width, height);
						pass.bind_pipeline(fg.frame_gen_pipeline.as_ref());

						let pc = Fsr3FrameGenPushConstants {
							display_metrics,
							prev_color_tex_id: fg_targets.color_descriptor_ids[fg_prev_idx],
							curr_color_tex_id: fg_targets.color_descriptor_ids[fg_curr_idx],
							velocity_tex_id,
							depth_tex_id: offscreen_depth_id,
							interpolation_factor: fg.interpolation_factor,
							disocclusion_threshold: fg.disocclusion_threshold,
							has_history: 1,
							_pad0: 0.0,
						};
						pass.push_constant(rhi::ShaderStage::Pixel, 0, &pc);
						pass.draw(3, 1, 0, 0);
					});
				}

				cmd.end();
				cmdmng.submit_sync(cmd.as_ref());
				display.present(cmd.as_ref(), img_idx);

				self.last_phase_a_time = Some(std::time::Instant::now());
				self.phase_a_duration = phase_a_start.elapsed();
				self.frame_gen_phase = FrameGenPhase::PresentReal;
			} else {
				// First frame after initialization/reset: blit curr_idx directly to img_idx
				if let Some(swapchain_target) = display.render_target(img_idx) {
					let target_no_depth = swapchain_target
						.without_depth()
						.clear_color([clear_color.x, clear_color.y, clear_color.z, clear_color.w]);
					cmd.record_graphics(target_no_depth.as_ref(), |pass| {
						pass.set_viewport_and_scissor(width, height);
						pass.bind_pipeline(fg.blit_pipeline.as_ref());

						let pc = FullscreenBlitPushConstants {
							texture_id: fg_targets.color_descriptor_ids[fg_curr_idx],
							_pad0: 0,
							_pad1: 0,
							_pad2: 0,
						};
						pass.push_constant(rhi::ShaderStage::Pixel, 0, &pc);
						pass.draw(3, 1, 0, 0);
					});
				}

				cmd.end();
				cmdmng.submit_sync(cmd.as_ref());
				display.present(cmd.as_ref(), img_idx);

				fg.has_history = true;
				self.fg_prev_idx = self.fg_curr_idx;
				self.fg_curr_idx = 1 - self.fg_curr_idx;
			}
		} else {
			cmd.end();
			cmdmng.submit_sync(cmd.as_ref());
			display.present(cmd.as_ref(), img_idx);
		}
		self.debug_draw.clear();
	}

	#[allow(clippy::too_many_arguments)]
	pub fn render_to_target(
		&mut self,
		cmdmng: &dyn rhi::CommandManager,
		device: &dyn rhi::Device,
		alloc: &dyn rhi::Allocator,
		uploader: &dyn rhi::Uploader,
		target: &dyn rhi::RenderTarget,
		width: u32,
		height: u32,
		scene: &Scene,
		cam_transform: &TransformComponent,
		camera: &CameraComponent,
		time: f32,
		delta_time: f32,
	) {
		let frame = 0usize;
		let aspect = if height > 0 { width as f32 / height as f32 } else { 1.0 };
		let clear_color = camera.clear_color;

		let mut cascade_view_proj = [[[mochi_math::Mat4x4::IDENTITY.to_array(); 4]; MAX_DIRECTIONAL_LIGHTS]; 1][0];
		let mut cascade_shadow_ids = [[0u32; 4]; MAX_DIRECTIONAL_LIGHTS];
		let cascade_split_depths = [2.5, 8.0, 24.0, 80.0];
		let mut spot_shadow_view_proj = [[mochi_math::Mat4x4::IDENTITY.to_array(); MAX_SHADOW_CASTING_SPOT_LIGHTS]; 1][0];
		let mut spot_shadow_ids = [0u32; MAX_SHADOW_CASTING_SPOT_LIGHTS];

		if let Some(sm) = &mut self.shadow_manager {
			for (light_idx, (_e, (t, light))) in scene
				.world()
				.query::<(&TransformComponent, &DirectionalLightComponent)>()
				.iter()
				.take(MAX_DIRECTIONAL_LIGHTS)
				.enumerate()
			{
				if light.cast_shadows {
					let dir = t.rotation * light.direction;
					sm.ensure_cascade_set(device, alloc, frame, light_idx).ok();
					sm.update_cascades(frame, light_idx, camera, cam_transform, aspect, dir);
					cascade_view_proj[light_idx] = sm.cascade_view_proj(frame, light_idx);
					cascade_shadow_ids[light_idx] = sm.cascade_shadow_ids(frame, light_idx);
				}
			}

			let mut spot_slot = 0;
			for (_e, (t, light)) in scene.world().query::<(&TransformComponent, &SpotLightComponent)>().iter() {
				if light.cast_shadows && spot_slot < MAX_SHADOW_CASTING_SPOT_LIGHTS {
					let pos = t.translation;
					let dir = t.rotation * mochi_math::Vec3::new(0.0, 0.0, -1.0);
					sm.ensure_spot_shadow_set(device, alloc, frame, spot_slot).ok();
					sm.update_spot_shadow(frame, spot_slot, pos, dir, light.outer_cone_angle_deg, light.radius);
					spot_shadow_view_proj[spot_slot] = sm.spot_shadow_view_proj(frame, spot_slot);
					spot_shadow_ids[spot_slot] = sm.spot_shadow_id(frame, spot_slot);
					spot_slot += 1;
				}
			}
			sm.active_spot_counts[frame] = spot_slot;
		}

		let (grid_addr, pt_index_addr, spot_index_addr) = if let Some(cm) = &self.cluster_manager {
			(
				cm.grid_address(frame),
				cm.point_index_list_address(frame),
				cm.spot_index_list_address(frame),
			)
		} else {
			(0, 0, 0)
		};

		self.frame_index += 1;
		let (curr_vp, curr_jitter) = self.frame_buffers[frame].update(
			alloc,
			uploader,
			scene,
			cam_transform,
			camera,
			aspect,
			time,
			delta_time,
			grid_addr,
			pt_index_addr,
			spot_index_addr,
			width,
			height,
			cascade_view_proj,
			cascade_split_depths,
			cascade_shadow_ids,
			spot_shadow_view_proj,
			spot_shadow_ids,
			(0.0, 0.0),
			0.0,
			self.prev_view_proj,
			self.prev_jitter,
		);
		self.prev_view_proj = Some(curr_vp);
		self.prev_jitter = curr_jitter;

		for (_entity, skeleton) in scene.world().query::<&mut SkeletonComponent>().iter() {
			skeleton.update_gpu(alloc, uploader);
		}

		let camera_frustum = crate::queue::Frustum::from_view_proj(&curr_vp);

		self
			.shadow_queue
			.extract_from_scene(scene, PassKind::ShadowCaster, cam_transform.translation, None, &mut self.material_storage);
		self.render_queue.extract_from_scene(
			scene,
			PassKind::ForwardLit,
			cam_transform.translation,
			Some(&camera_frustum),
			&mut self.material_storage,
		);
		self.material_storage.update_gpu(alloc, uploader);

		let scene_addr = self.frame_buffers[frame].address();
		let material_addr = self.material_storage.buffer_address();

		if let Some(dr) = &mut self.debug_renderer {
			dr.upload(alloc, uploader, frame, &self.debug_draw);
		}

		let cmd = &mut self.cmd_buffers[frame];
		cmd.begin();

		// Cascaded Shadow Maps
		if let Some(sm) = &self.shadow_manager {
			for light_idx in 0..MAX_DIRECTIONAL_LIGHTS {
				if let Some(set) = &sm.cascade_sets[frame][light_idx] {
					for cascade in set.cascades.iter().take(CASCADE_COUNT) {
						let cascade_target = RenderTargetBuilder::new(SHADOW_MAP_SIZE, SHADOW_MAP_SIZE)
							.depth(
								DepthAttachmentBuilder::new(cascade.image.as_ref(), cascade.view.as_ref(), Format::Depth32f)
									.load_op(LoadOp::Clear)
									.store_op(StoreOp::Store)
									.build(),
							)
							.build(device);

						cmd.record_graphics(cascade_target.as_ref(), |pass| {
							pass.set_viewport_and_scissor(SHADOW_MAP_SIZE, SHADOW_MAP_SIZE);
							pass.bind_pipeline(sm.pipeline.as_ref());

							let view_proj = mochi_math::Mat4x4::from_array(cascade.view_proj);
							for packet in &self.shadow_queue.packets {
								let model = mochi_math::Mat4x4::from_array(packet.model_matrix);
								let mvp = (view_proj * model).to_array();
								let pc = ShadowPushConstants {
									mvp,
									vertex_addr: packet.vertex_buffer_addr,
									joint_addr: packet.joint_buffer_addr,
								};
								pass.push_constant(rhi::ShaderStage::Vertex, 0, &pc);

								if packet.is_indexed && packet.index_count > 0 {
									if let Some(idx_buf) = packet.mesh.index_buffer() {
										pass.bind_index_buffer(idx_buf, 0, rhi::IndexType::Uint32);
										pass.draw_indexed(packet.index_count, 1, 0, 0, 0);
									} else {
										pass.draw(packet.vertex_count, 1, 0, 0);
									}
								} else {
									pass.draw(packet.vertex_count, 1, 0, 0);
								}
							}
						});
					}
				}
			}

			// Spot Light Shadow Map render passes for all active shadow-casting spot lights
			for slot in 0..sm.active_spot_counts[frame] {
				if let Some(spot) = &sm.spot_shadow_sets[frame][slot] {
					let spot_target = RenderTargetBuilder::new(SPOT_SHADOW_MAP_SIZE, SPOT_SHADOW_MAP_SIZE)
						.depth(
							DepthAttachmentBuilder::new(spot.image.as_ref(), spot.view.as_ref(), Format::Depth32f)
								.load_op(LoadOp::Clear)
								.store_op(StoreOp::Store)
								.build(),
						)
						.build(device);

					cmd.record_graphics(spot_target.as_ref(), |pass| {
						pass.set_viewport_and_scissor(SPOT_SHADOW_MAP_SIZE, SPOT_SHADOW_MAP_SIZE);
						pass.bind_pipeline(sm.pipeline.as_ref());

						let view_proj = mochi_math::Mat4x4::from_array(spot.view_proj);

						for packet in &self.shadow_queue.packets {
							let model = mochi_math::Mat4x4::from_array(packet.model_matrix);
							let mvp = (view_proj * model).to_array();

							let pc = ShadowPushConstants {
								mvp,
								vertex_addr: packet.vertex_buffer_addr,
								joint_addr: packet.joint_buffer_addr,
							};

							pass.push_constant(rhi::ShaderStage::Vertex, 0, &pc);

							if packet.is_indexed && packet.index_count > 0 {
								if let Some(index_buf) = packet.mesh.index_buffer() {
									pass.bind_index_buffer(index_buf, 0, rhi::IndexType::Uint32);
									pass.draw_indexed(packet.index_count, 1, 0, 0, 0);
								} else {
									pass.draw(packet.vertex_count, 1, 0, 0);
								}
							} else {
								pass.draw(packet.vertex_count, 1, 0, 0);
							}
						}
					});
				}
			}
		}

		// Clustered Forward light culling
		if let Some(cm) = &mut self.cluster_manager {
			let proj = camera.projection_matrix(aspect);
			let inv_proj = proj.inverse();
			cm.update_camera(cmd.as_mut(), inv_proj.to_array(), camera.near, camera.far);
			cm.cull_lights(cmd.as_mut(), scene_addr, frame);
		}

		// Main ForwardLit render pass into the offscreen target
		let target_clear = target.clear_color([clear_color.x, clear_color.y, clear_color.z, clear_color.w]);
		cmd.record_graphics(target_clear.as_ref(), |pass| {
			Self::record_scene_packets(pass, width, height, &self.render_queue, scene_addr, material_addr);
			if let Some(dr) = &self.debug_renderer {
				dr.record(pass, width, height, scene_addr, frame, self.debug_draw.draw_grid);
			}
		});

		cmd.end();
		cmdmng.submit_sync(cmd.as_ref());
		self.debug_draw.clear();
	}

	fn record_scene_packets(
		pass: &mut dyn rhi::RecordGraphics,
		width: u32,
		height: u32,
		render_queue: &RenderQueue,
		scene_addr: u64,
		material_addr: u64,
	) {
		pass.set_viewport_and_scissor(width, height);

		let mut currently_bound_pipeline_id: Option<u16> = None;

		for packet in &render_queue.packets {
			let template = packet.material.template();
			let template_id = template.id();

			if currently_bound_pipeline_id != Some(template_id)
				&& let Some(pipeline) = template.pipeline(PassKind::ForwardLit)
			{
				pass.bind_pipeline(pipeline.as_ref());
				currently_bound_pipeline_id = Some(template_id);
			}

			let pc = ObjectPushConstants {
				model: packet.model_matrix,
				scene_addr,
				vertex_addr: packet.vertex_buffer_addr,
				material_addr,
				joint_addr: packet.joint_buffer_addr,
				material_id: packet.material_id,
				flags: 0,
				_pad: [0, 0],
			};

			pass.push_constant(rhi::ShaderStage::Vertex | rhi::ShaderStage::Pixel, 0, &pc);

			if packet.is_indexed && packet.index_count > 0 {
				if let Some(index_buf) = packet.mesh.index_buffer() {
					pass.bind_index_buffer(index_buf, 0, rhi::IndexType::Uint32);
					pass.draw_indexed(packet.index_count, 1, 0, 0, 0);
				} else {
					pass.draw(packet.vertex_count, 1, 0, 0);
				}
			} else {
				pass.draw(packet.vertex_count, 1, 0, 0);
			}
		}
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn test_object_push_constants_layout() {
		assert_eq!(
			std::mem::size_of::<ObjectPushConstants>(),
			112,
			"ObjectPushConstants must be 112 bytes to match pbr.vert and pbr.frag layout"
		);

		let dummy = ObjectPushConstants {
			model: [0.0; 16],
			scene_addr: 0,
			vertex_addr: 0,
			material_addr: 0,
			joint_addr: 0,
			material_id: 0,
			flags: 0,
			_pad: [0; 2],
		};

		let base = &dummy as *const _ as usize;
		let scene_addr_offset = &dummy.scene_addr as *const _ as usize - base;
		let vertex_addr_offset = &dummy.vertex_addr as *const _ as usize - base;
		let material_addr_offset = &dummy.material_addr as *const _ as usize - base;
		let joint_addr_offset = &dummy.joint_addr as *const _ as usize - base;
		let material_id_offset = &dummy.material_id as *const _ as usize - base;

		assert_eq!(scene_addr_offset, 64);
		assert_eq!(vertex_addr_offset, 72);
		assert_eq!(material_addr_offset, 80);
		assert_eq!(joint_addr_offset, 88);
		assert_eq!(material_id_offset, 96);
	}
}
