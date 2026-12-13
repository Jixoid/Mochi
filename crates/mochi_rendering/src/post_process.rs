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
use mochi_rhi::{
	self as rhi, BlendFactor, BlendOp, BlendState, ColorAttachmentBuilder, ColorWriteMask, Format, Image2Builder, LoadOp, PipelineGraphics,
	PipelineGraphicsBuilder, PipelineLayout, PipelineLayoutBuilder, PushConstantSlot, RenderTargetBuilder, Sampler2Builder, ShaderBuilder,
	ShaderStage, StoreOp, VT, View2Builder,
};
use mochi_except::mochi_warn;
use mochi_scene::{PostProcessInjection, PostProcessSettings};
use crate::auto_exposure::AutoExposure;


static FULLSCREEN_VERT_SPV: &[u8] = include_bytes!("../../../res/shaders/fullscreen.vert.spv");
static FULLSCREEN_BLIT_FRAG_SPV: &[u8] = include_bytes!("../../../res/shaders/fullscreen_blit.frag.spv");
static MOTION_BLUR_FRAG_SPV: &[u8] = include_bytes!("../../../res/shaders/motion_blur.frag.spv");
static DOF_FRAG_SPV: &[u8] = include_bytes!("../../../res/shaders/dof.frag.spv");
static BLOOM_DOWNSAMPLE_FRAG_SPV: &[u8] = include_bytes!("../../../res/shaders/bloom_downsample.frag.spv");
static BLOOM_UPSAMPLE_FRAG_SPV: &[u8] = include_bytes!("../../../res/shaders/bloom_upsample.frag.spv");
static TONEMAP_FRAG_SPV: &[u8] = include_bytes!("../../../res/shaders/tonemap.frag.spv");

/// Floating-point linear HDR format used for all scene and HDR post-processing targets.
pub const HDR_COLOR_FORMAT: Format = Format::V4Float16;

const MAX_BLOOM_MIPS: usize = 6;


#[repr(C)]
#[derive(Copy, Clone, Debug)]
pub struct BloomDownsamplePushConstants {
	pub src_texel_size: [f32; 2],
	pub threshold: f32,
	pub soft_knee: f32,
	pub src_tex_id: u32,
	pub mip_level: u32,
	pub _pad0: u32,
	pub _pad1: u32,
}

#[repr(C)]
#[derive(Copy, Clone, Debug)]
pub struct BloomUpsamplePushConstants {
	pub src_texel_size: [f32; 2],
	pub filter_radius: f32,
	pub src_tex_id: u32,
}

#[repr(C)]
#[derive(Copy, Clone, Debug)]
pub struct TonemapPushConstants {
	pub hdr_tex_id: u32,
	pub bloom_tex_id: u32,
	pub tonemapper: u32,
	pub bloom_enabled: u32,
	pub exposure: f32,
	pub bloom_intensity: f32,
	pub contrast: f32,
	pub saturation: f32,
	pub temperature: f32,
	pub tint: f32,
	pub vignette_intensity: f32,
	pub vignette_smoothness: f32,
	/// Device address of the auto-exposure state (0 = manual exposure only).
	pub exposure_state_address: u64,
	pub auto_exposure: u32,
	pub _pad0: u32,
}

#[repr(C)]
#[derive(Copy, Clone, Debug)]
pub struct MotionBlurPushConstants {
	pub color_tex_id: u32,
	pub velocity_tex_id: u32,
	pub depth_tex_id: u32,
	pub sample_count: u32,
	pub intensity: f32,
	pub max_radius: f32,
	pub _pad0: u32,
	pub _pad1: u32,
}

#[repr(C)]
#[derive(Copy, Clone, Debug)]
pub struct DofPushConstants {
	pub scene_address: u64,
	pub color_tex_id: u32,
	pub depth_tex_id: u32,
	pub texel_size: [f32; 2],
	pub focus_distance: f32,
	pub aperture: f32,
	pub max_blur: f32,
	pub _pad0: u32,
}

#[repr(C)]
#[derive(Copy, Clone, Debug)]
pub struct CustomPostProcessPushConstants {
	pub scene_addr: u64,
	pub color_tex_id: u32,
	pub depth_tex_id: u32,
	pub velocity_tex_id: u32,
	pub width: u32,
	pub height: u32,
	pub time: f32,
	pub params: [f32; 8],
}

unsafe impl rhi::NoUninit for CustomPostProcessPushConstants {}
unsafe impl rhi::NoUninit for MotionBlurPushConstants {}
unsafe impl rhi::NoUninit for DofPushConstants {}
unsafe impl rhi::NoUninit for BloomDownsamplePushConstants {}
unsafe impl rhi::NoUninit for BloomUpsamplePushConstants {}
unsafe impl rhi::NoUninit for TonemapPushConstants {}


pub struct BloomMip {
	pub width: u32,
	pub height: u32,
	pub image: Box<dyn rhi::Image2>,
	pub view: Box<dyn rhi::View2>,
	pub descriptor_id: u32,
}

pub struct HdrIntermediateTarget {
	pub width: u32,
	pub height: u32,
	pub image: Box<dyn rhi::Image2>,
	pub view: Box<dyn rhi::View2>,
	pub descriptor_id: u32,
}

pub struct LdrIntermediateTarget {
	pub width: u32,
	pub height: u32,
	pub format: Format,
	pub image: Box<dyn rhi::Image2>,
	pub view: Box<dyn rhi::View2>,
	pub descriptor_id: u32,
}

pub struct PostProcessManager {
	pub linear_sampler: Box<dyn rhi::Sampler2>,
	
	pub motion_blur_layout: Arc<dyn PipelineLayout>,
	pub motion_blur_pipeline: Arc<dyn PipelineGraphics>,

	pub dof_layout: Arc<dyn PipelineLayout>,
	pub dof_pipeline: Arc<dyn PipelineGraphics>,

	pub bloom_downsample_layout: Arc<dyn PipelineLayout>,
	pub bloom_downsample_pipeline: Arc<dyn PipelineGraphics>,

	pub bloom_upsample_layout: Arc<dyn PipelineLayout>,
	pub bloom_upsample_pipeline: Arc<dyn PipelineGraphics>,

	pub tonemap_layout: Arc<dyn PipelineLayout>,
	pub tonemap_pipeline: Arc<dyn PipelineGraphics>,

	pub blit_layout: Arc<dyn PipelineLayout>,
	pub blit_pipeline: Arc<dyn PipelineGraphics>,

	pub output_color_format: Format,
	pub bloom_base_extent: (u32, u32),
	pub bloom_mips: Vec<BloomMip>,
	pub motion_blur_targets: [Option<HdrIntermediateTarget>; 2],
	pub dof_targets: [Option<HdrIntermediateTarget>; 2],
	pub ldr_target: Option<LdrIntermediateTarget>,

	pub custom_layout: Arc<dyn PipelineLayout>,
	pub custom_pipelines: HashMap<(u64, Format), Arc<dyn PipelineGraphics>>,
	pub hdr_ping_pong: [[Option<HdrIntermediateTarget>; 2]; 2],
	pub ldr_ping_pong: [Option<LdrIntermediateTarget>; 2],

	pub auto_exposure: Option<AutoExposure>,
	exposure_state_address: Option<u64>,
}

/// Converts an sRGB color (e.g. camera clear color) into linear HDR space.
pub fn srgb_to_linear_channel(c: f32) -> f32 {
	let c = c.clamp(0.0, 1.0);
	if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

pub fn srgb_to_linear_rgba(rgba: [f32; 4]) -> [f32; 4] {
	[
		srgb_to_linear_channel(rgba[0]),
		srgb_to_linear_channel(rgba[1]),
		srgb_to_linear_channel(rgba[2]),
		rgba[3],
	]
}

impl PostProcessManager {
	pub fn new(pipemng: &dyn rhi::PipelineManager, alloc: &dyn rhi::Allocator, output_color_format: Format) -> Self {
		let linear_sampler = Sampler2Builder::new(
			[rhi::SamplerAddressMode::ClampToEdge; 3],
			rhi::SamplerFilter::Linear,
			rhi::SamplerFilter::Linear,
		)
		.build(alloc);

		let fs_vert = ShaderBuilder::new(ShaderStage::Vertex, FULLSCREEN_VERT_SPV, "main")
			.build(pipemng)
			.expect("Failed to create post-process fullscreen vert shader");

		// Bloom Downsample pipeline (HDR_COLOR_FORMAT, Blend Disabled)
		let bloom_down_frag = ShaderBuilder::new(ShaderStage::Pixel, BLOOM_DOWNSAMPLE_FRAG_SPV, "main")
			.build(pipemng)
			.expect("Failed to create bloom downsample frag shader");
		let bloom_downsample_layout = PipelineLayoutBuilder::new(vec![PushConstantSlot {
			stage: ShaderStage::Pixel,
			types: vec![VT::new(
				std::mem::size_of::<BloomDownsamplePushConstants>() as u64,
				4,
				Format::Undefined,
				1,
			)],
		}])
		.build(pipemng)
		.expect("Failed to create bloom downsample layout");
		let bloom_downsample_pipeline =
			PipelineGraphicsBuilder::new(bloom_downsample_layout.as_ref(), vec![fs_vert.as_ref(), bloom_down_frag.as_ref()])
				.color_targets(&[rhi::ColorTargetState::new(HDR_COLOR_FORMAT, BlendState::DISABLED)])
				.build(pipemng)
				.expect("Failed to create bloom downsample pipeline");

		// Bloom Upsample pipeline (HDR_COLOR_FORMAT, Additive Blend)
		let bloom_up_frag = ShaderBuilder::new(ShaderStage::Pixel, BLOOM_UPSAMPLE_FRAG_SPV, "main")
			.build(pipemng)
			.expect("Failed to create bloom upsample frag shader");
		let bloom_upsample_layout = PipelineLayoutBuilder::new(vec![PushConstantSlot {
			stage: ShaderStage::Pixel,
			types: vec![VT::new(
				std::mem::size_of::<BloomUpsamplePushConstants>() as u64,
				4,
				Format::Undefined,
				1,
			)],
		}])
		.build(pipemng)
		.expect("Failed to create bloom upsample layout");
		let additive_blend = BlendState {
			enable: true,
			src_color: BlendFactor::One,
			dst_color: BlendFactor::One,
			color_op: BlendOp::Add,
			src_alpha: BlendFactor::One,
			dst_alpha: BlendFactor::Zero,
			alpha_op: BlendOp::Add,
			write_mask: ColorWriteMask::all(),
		};
		let bloom_upsample_pipeline =
			PipelineGraphicsBuilder::new(bloom_upsample_layout.as_ref(), vec![fs_vert.as_ref(), bloom_up_frag.as_ref()])
				.color_targets(&[rhi::ColorTargetState::new(HDR_COLOR_FORMAT, additive_blend)])
				.build(pipemng)
				.expect("Failed to create bloom upsample pipeline");

		// Tonemap + Color Grading pipeline (output_color_format, Blend Disabled)
		let tonemap_layout = PipelineLayoutBuilder::new(vec![PushConstantSlot {
			stage: ShaderStage::Pixel,
			types: vec![VT::new(std::mem::size_of::<TonemapPushConstants>() as u64, 4, Format::Undefined, 1)],
		}])
		.build(pipemng)
		.expect("Failed to create tonemap layout");
		let tonemap_pipeline = Self::build_tonemap_pipeline(pipemng, tonemap_layout.as_ref(), output_color_format);

		let blit_layout = PipelineLayoutBuilder::new(vec![PushConstantSlot {
			stage: ShaderStage::Pixel,
			types: vec![VT::new(
				std::mem::size_of::<crate::FullscreenBlitPushConstants>() as u64,
				4,
				Format::Undefined,
				1,
			)],
		}])
		.build(pipemng)
		.expect("Failed to create post-process blit layout");
		let blit_pipeline = Self::build_blit_pipeline(pipemng, blit_layout.as_ref(), output_color_format);

		let motion_blur_layout = PipelineLayoutBuilder::new(vec![PushConstantSlot {
			stage: ShaderStage::Pixel,
			types: vec![VT::new(std::mem::size_of::<MotionBlurPushConstants>() as u64, 4, Format::Undefined, 1)],
		}])
		.build(pipemng)
		.expect("Failed to create post-process motion blur layout");
		let motion_blur_pipeline = Self::build_motion_blur_pipeline(pipemng, motion_blur_layout.as_ref());

		let dof_layout = PipelineLayoutBuilder::new(vec![PushConstantSlot {
			stage: ShaderStage::Pixel,
			types: vec![VT::new(std::mem::size_of::<DofPushConstants>() as u64, 4, Format::Undefined, 1)],
		}])
		.build(pipemng)
		.expect("Failed to create post-process dof layout");
		let dof_pipeline = Self::build_dof_pipeline(pipemng, dof_layout.as_ref());

		let custom_layout = PipelineLayoutBuilder::new(vec![PushConstantSlot {
			stage: ShaderStage::Pixel,
			types: vec![VT::new(std::mem::size_of::<CustomPostProcessPushConstants>() as u64, 4, Format::Undefined, 1)],
		}])
		.build(pipemng)
		.expect("Failed to create custom post-process layout");

		let auto_exposure = match AutoExposure::new(pipemng, alloc) {
			Ok(ae) => Some(ae),
			Err(err) => {
				mochi_warn!("Auto-exposure unavailable: {err}");
				None
			}
		};

		Self {
			linear_sampler,
			motion_blur_layout,
			motion_blur_pipeline,
			dof_layout,
			dof_pipeline,
			bloom_downsample_layout,
			bloom_downsample_pipeline,
			bloom_upsample_layout,
			bloom_upsample_pipeline,
			tonemap_layout,
			tonemap_pipeline,
			blit_layout,
			blit_pipeline,
			output_color_format,
			bloom_base_extent: (0, 0),
			bloom_mips: Vec::new(),
			motion_blur_targets: [None, None],
			dof_targets: [None, None],
			ldr_target: None,
			custom_layout,
			custom_pipelines: HashMap::new(),
			hdr_ping_pong: [[None, None], [None, None]],
			ldr_ping_pong: [None, None],
			auto_exposure,
			exposure_state_address: None,
		}
	}


	fn build_blit_pipeline(
		pipemng: &dyn rhi::PipelineManager,
		layout: &dyn PipelineLayout,
		output_color_format: Format,
	) -> Arc<dyn PipelineGraphics> {
		let vert = ShaderBuilder::new(ShaderStage::Vertex, FULLSCREEN_VERT_SPV, "main")
			.build(pipemng)
			.expect("Failed to create post-process blit vert shader");
		let frag = ShaderBuilder::new(ShaderStage::Pixel, FULLSCREEN_BLIT_FRAG_SPV, "main")
			.build(pipemng)
			.expect("Failed to create post-process blit frag shader");
		PipelineGraphicsBuilder::new(layout, vec![vert.as_ref(), frag.as_ref()])
			.color_targets(&[rhi::ColorTargetState::new(output_color_format, BlendState::DISABLED)])
			.build(pipemng)
			.expect("Failed to create post-process blit pipeline")
	}

	fn build_motion_blur_pipeline(pipemng: &dyn rhi::PipelineManager, layout: &dyn PipelineLayout) -> Arc<dyn PipelineGraphics> {
		let vert = ShaderBuilder::new(ShaderStage::Vertex, FULLSCREEN_VERT_SPV, "main")
			.build(pipemng)
			.expect("Failed to create motion blur vert shader");
		let frag = ShaderBuilder::new(ShaderStage::Pixel, MOTION_BLUR_FRAG_SPV, "main")
			.build(pipemng)
			.expect("Failed to create motion blur frag shader");

		PipelineGraphicsBuilder::new(layout, vec![vert.as_ref(), frag.as_ref()])
			.color_targets(&[rhi::ColorTargetState::new(HDR_COLOR_FORMAT, BlendState::DISABLED)])
			.build(pipemng)
			.expect("Failed to create post-process motion blur pipeline")
	}

	fn build_dof_pipeline(pipemng: &dyn rhi::PipelineManager, layout: &dyn PipelineLayout) -> Arc<dyn PipelineGraphics> {
		let vert = ShaderBuilder::new(ShaderStage::Vertex, FULLSCREEN_VERT_SPV, "main")
			.build(pipemng)
			.expect("Failed to create dof vert shader");
		let frag = ShaderBuilder::new(ShaderStage::Pixel, DOF_FRAG_SPV, "main")
			.build(pipemng)
			.expect("Failed to create dof frag shader");

		PipelineGraphicsBuilder::new(layout, vec![vert.as_ref(), frag.as_ref()])
			.color_targets(&[rhi::ColorTargetState::new(HDR_COLOR_FORMAT, BlendState::DISABLED)])
			.build(pipemng)
			.expect("Failed to create post-process dof pipeline")
	}

	fn build_tonemap_pipeline(
		pipemng: &dyn rhi::PipelineManager,
		layout: &dyn PipelineLayout,
		output_color_format: Format,
	) -> Arc<dyn PipelineGraphics> {
		let vert = ShaderBuilder::new(ShaderStage::Vertex, FULLSCREEN_VERT_SPV, "main")
			.build(pipemng)
			.expect("Failed to create tonemap vert shader");
		let frag = ShaderBuilder::new(ShaderStage::Pixel, TONEMAP_FRAG_SPV, "main")
			.build(pipemng)
			.expect("Failed to create tonemap frag shader");
		PipelineGraphicsBuilder::new(layout, vec![vert.as_ref(), frag.as_ref()])
			.color_targets(&[rhi::ColorTargetState::new(output_color_format, BlendState::DISABLED)])
			.build(pipemng)
			.expect("Failed to create tonemap pipeline")
	}


	pub fn update_output_format(&mut self, pipemng: &dyn rhi::PipelineManager, output_color_format: Format) {
		if output_color_format == Format::Undefined || self.output_color_format == output_color_format {
			return;
		}
		self.output_color_format = output_color_format;
		self.tonemap_pipeline = Self::build_tonemap_pipeline(pipemng, self.tonemap_layout.as_ref(), output_color_format);
		self.blit_pipeline = Self::build_blit_pipeline(pipemng, self.blit_layout.as_ref(), output_color_format);
		self.ldr_target = None;
	}

	pub fn record_blit(&self, cmd: &mut dyn rhi::Command, target: &dyn rhi::RenderTarget, width: u32, height: u32, tex_id: u32) {
		let target_no_depth = target.without_depth().clear_color([0.0, 0.0, 0.0, 1.0]);
		cmd.record_graphics(target_no_depth.as_ref(), |pass| {
			pass.set_viewport_and_scissor(width, height);
			pass.bind_pipeline(self.blit_pipeline.as_ref());

			let pc = crate::FullscreenBlitPushConstants {
				texture_id: tex_id,
				_pad0: 0,
				_pad1: 0,
				_pad2: 0,
			};
			pass.push_constant(ShaderStage::Pixel, 0, &pc);
			pass.draw(3, 1, 0, 0);
		});
	}

	pub fn ensure_bloom_mips(&mut self, device: &dyn rhi::Device, alloc: &dyn rhi::Allocator, width: u32, height: u32) {
		if self.bloom_base_extent == (width, height) && !self.bloom_mips.is_empty() {
			return;
		}

		self.bloom_mips.clear();
		self.bloom_base_extent = (width, height);

		let mut mip_w = (width / 2).max(1);
		let mut mip_h = (height / 2).max(1);

		for _ in 0..MAX_BLOOM_MIPS {
			let image = Image2Builder::new(mip_w, mip_h, HDR_COLOR_FORMAT)
				.usage(rhi::ImageUsage::ColorAttachment | rhi::ImageUsage::Sampled)
				.build(alloc);
			let view = View2Builder::new(image.as_ref(), HDR_COLOR_FORMAT).build(alloc);
			let descriptor_id = device.write_texture_descriptor(view.as_ref(), self.linear_sampler.as_ref());

			self.bloom_mips.push(BloomMip {
				width: mip_w,
				height: mip_h,
				image,
				view,
				descriptor_id,
			});

			if mip_w <= 2 && mip_h <= 2 {
				break;
			}
			mip_w = (mip_w / 2).max(1);
			mip_h = (mip_h / 2).max(1);
		}
	}

	pub fn ensure_ldr_target(&mut self, device: &dyn rhi::Device, alloc: &dyn rhi::Allocator, width: u32, height: u32) {
		if let Some(t) = &self.ldr_target
			&& t.width == width
			&& t.height == height
			&& t.format == self.output_color_format
		{
			return;
		}

		let image = Image2Builder::new(width, height, self.output_color_format)
			.usage(rhi::ImageUsage::ColorAttachment | rhi::ImageUsage::Sampled)
			.build(alloc);
		let view = View2Builder::new(image.as_ref(), self.output_color_format).build(alloc);
		let descriptor_id = device.write_texture_descriptor(view.as_ref(), self.linear_sampler.as_ref());

		self.ldr_target = Some(LdrIntermediateTarget {
			width,
			height,
			format: self.output_color_format,
			image,
			view,
			descriptor_id,
		});
	}

	pub fn ensure_motion_blur_target(
		&mut self,
		device: &dyn rhi::Device,
		alloc: &dyn rhi::Allocator,
		width: u32,
		height: u32,
		frame_idx: usize,
	) {
		let slot = frame_idx % self.motion_blur_targets.len();
		if let Some(t) = &self.motion_blur_targets[slot]
			&& t.width == width
			&& t.height == height
		{
			return;
		}

		let image = Image2Builder::new(width, height, HDR_COLOR_FORMAT)
			.usage(rhi::ImageUsage::ColorAttachment | rhi::ImageUsage::Sampled)
			.build(alloc);
		let view = View2Builder::new(image.as_ref(), HDR_COLOR_FORMAT).build(alloc);
		let descriptor_id = device.write_texture_descriptor(view.as_ref(), self.linear_sampler.as_ref());

		self.motion_blur_targets[slot] = Some(HdrIntermediateTarget {
			width,
			height,
			image,
			view,
			descriptor_id,
		});
	}

	/// Applies velocity-based HDR motion blur and returns the resulting HDR texture descriptor ID.
	#[allow(clippy::too_many_arguments)]
	pub fn record_motion_blur(
		&mut self,
		cmd: &mut dyn rhi::Command,
		device: &dyn rhi::Device,
		alloc: &dyn rhi::Allocator,
		frame_idx: usize,
		hdr_tex_id: u32,
		velocity_tex_id: u32,
		depth_tex_id: u32,
		width: u32,
		height: u32,
		settings: &PostProcessSettings,
	) -> u32 {
		if !settings.motion_blur_enabled || settings.motion_blur_intensity <= 0.0 || velocity_tex_id == 0 || width == 0 || height == 0 {
			return hdr_tex_id;
		}

		let slot = frame_idx % self.motion_blur_targets.len();
		self.ensure_motion_blur_target(device, alloc, width, height, slot);
		let Some(target) = &self.motion_blur_targets[slot] else {
			return hdr_tex_id;
		};

		let rt = RenderTargetBuilder::new(width, height)
			.colors(&[ColorAttachmentBuilder::new(target.image.as_ref(), target.view.as_ref(), HDR_COLOR_FORMAT)
				.load_op(LoadOp::Clear)
				.store_op(StoreOp::Store)
				.build()])
			.build(device);

		cmd.record_graphics(rt.as_ref(), |pass| {
			pass.set_viewport_and_scissor(width, height);
			pass.bind_pipeline(self.motion_blur_pipeline.as_ref());

			let pc = MotionBlurPushConstants {
				color_tex_id: hdr_tex_id,
				velocity_tex_id,
				depth_tex_id,
				sample_count: 8,
				intensity: settings.motion_blur_intensity,
				max_radius: 0.03,
				_pad0: 0,
				_pad1: 0,
			};
			pass.push_constant(ShaderStage::Pixel, 0, &pc);
			pass.draw(3, 1, 0, 0);
		});

		target.descriptor_id
	}

	pub fn ensure_dof_target(
		&mut self,
		device: &dyn rhi::Device,
		alloc: &dyn rhi::Allocator,
		width: u32,
		height: u32,
		frame_idx: usize,
	) {
		let slot = frame_idx % self.dof_targets.len();
		if let Some(t) = &self.dof_targets[slot]
			&& t.width == width
			&& t.height == height
		{
			return;
		}

		let image = Image2Builder::new(width, height, HDR_COLOR_FORMAT)
			.usage(rhi::ImageUsage::ColorAttachment | rhi::ImageUsage::Sampled)
			.build(alloc);
		let view = View2Builder::new(image.as_ref(), HDR_COLOR_FORMAT).build(alloc);
		let descriptor_id = device.write_texture_descriptor(view.as_ref(), self.linear_sampler.as_ref());

		self.dof_targets[slot] = Some(HdrIntermediateTarget {
			width,
			height,
			image,
			view,
			descriptor_id,
		});
	}

	/// Applies depth-based HDR Depth of Field (CoC + bokeh disc blur) and returns the resulting HDR texture descriptor ID.
	#[allow(clippy::too_many_arguments)]
	pub fn record_dof(
		&mut self,
		cmd: &mut dyn rhi::Command,
		device: &dyn rhi::Device,
		alloc: &dyn rhi::Allocator,
		frame_idx: usize,
		hdr_tex_id: u32,
		depth_tex_id: u32,
		width: u32,
		height: u32,
		scene_address: u64,
		settings: &PostProcessSettings,
	) -> u32 {
		if !settings.dof_enabled || settings.dof_max_blur <= 0.01 || settings.dof_aperture <= 0.0001 || depth_tex_id == 0 || width == 0 || height == 0 {
			return hdr_tex_id;
		}

		let slot = frame_idx % self.dof_targets.len();
		self.ensure_dof_target(device, alloc, width, height, slot);
		let Some(target) = &self.dof_targets[slot] else {
			return hdr_tex_id;
		};

		let rt = RenderTargetBuilder::new(width, height)
			.colors(&[ColorAttachmentBuilder::new(target.image.as_ref(), target.view.as_ref(), HDR_COLOR_FORMAT)
				.load_op(LoadOp::Clear)
				.store_op(StoreOp::Store)
				.build()])
			.build(device);

		cmd.record_graphics(rt.as_ref(), |pass| {
			pass.set_viewport_and_scissor(width, height);
			pass.bind_pipeline(self.dof_pipeline.as_ref());

			let pc = DofPushConstants {
				scene_address,
				color_tex_id: hdr_tex_id,
				depth_tex_id,
				texel_size: [1.0 / width as f32, 1.0 / height as f32],
				focus_distance: settings.dof_focus_distance,
				aperture: settings.dof_aperture,
				max_blur: settings.dof_max_blur,
				_pad0: 0,
			};
			pass.push_constant(ShaderStage::Pixel, 0, &pc);
			pass.draw(3, 1, 0, 0);
		});

		target.descriptor_id
	}

	fn get_or_build_custom_pipeline(
		&mut self,
		pipemng: &dyn rhi::PipelineManager,
		spirv: &[u8],
		format: Format,
	) -> Option<Arc<dyn PipelineGraphics>> {
		let mut h = std::hash::DefaultHasher::new();
		spirv.hash(&mut h);
		let key = (h.finish(), format);
		if let Some(p) = self.custom_pipelines.get(&key) {
			return Some(Arc::clone(p));
		}

		let vert = match ShaderBuilder::new(ShaderStage::Vertex, FULLSCREEN_VERT_SPV, "main").build(pipemng) {
			Ok(v) => v,
			Err(e) => {
				mochi_warn!("Custom post-process vertex shader build failed: {e}");
				return None;
			}
		};
		let frag = match ShaderBuilder::new(ShaderStage::Pixel, spirv, "main").build(pipemng) {
			Ok(f) => f,
			Err(e) => {
				mochi_warn!("Custom post-process fragment shader build failed: {e}");
				return None;
			}
		};
		let pipeline = match PipelineGraphicsBuilder::new(self.custom_layout.as_ref(), vec![vert.as_ref(), frag.as_ref()])
			.color_targets(&[rhi::ColorTargetState::new(format, BlendState::DISABLED)])
			.build(pipemng)
		{
			Ok(p) => p,
			Err(e) => {
				mochi_warn!("Custom post-process pipeline build failed: {e}");
				return None;
			}
		};

		self.custom_pipelines.insert(key, Arc::clone(&pipeline));
		Some(pipeline)
	}

	fn ensure_hdr_ping_pong(
		&mut self,
		device: &dyn rhi::Device,
		alloc: &dyn rhi::Allocator,
		width: u32,
		height: u32,
		frame_slot: usize,
		ping_idx: usize,
	) {
		if let Some(t) = &self.hdr_ping_pong[frame_slot][ping_idx]
			&& t.width == width
			&& t.height == height
		{
			return;
		}
		let image = Image2Builder::new(width, height, HDR_COLOR_FORMAT)
			.usage(rhi::ImageUsage::ColorAttachment | rhi::ImageUsage::Sampled)
			.build(alloc);
		let view = View2Builder::new(image.as_ref(), HDR_COLOR_FORMAT).build(alloc);
		let descriptor_id = device.write_texture_descriptor(view.as_ref(), self.linear_sampler.as_ref());
		self.hdr_ping_pong[frame_slot][ping_idx] = Some(HdrIntermediateTarget {
			width,
			height,
			image,
			view,
			descriptor_id,
		});
	}

	fn ensure_ldr_ping_pong(&mut self, device: &dyn rhi::Device, alloc: &dyn rhi::Allocator, width: u32, height: u32, ping_idx: usize) {
		if let Some(t) = &self.ldr_ping_pong[ping_idx]
			&& t.width == width
			&& t.height == height
			&& t.format == self.output_color_format
		{
			return;
		}
		let image = Image2Builder::new(width, height, self.output_color_format)
			.usage(rhi::ImageUsage::ColorAttachment | rhi::ImageUsage::Sampled)
			.build(alloc);
		let view = View2Builder::new(image.as_ref(), self.output_color_format).build(alloc);
		let descriptor_id = device.write_texture_descriptor(view.as_ref(), self.linear_sampler.as_ref());
		self.ldr_ping_pong[ping_idx] = Some(LdrIntermediateTarget {
			width,
			height,
			format: self.output_color_format,
			image,
			view,
			descriptor_id,
		});
	}

	#[allow(clippy::too_many_arguments)]
	pub fn record_custom_stages_hdr(
		&mut self,
		pipemng: &dyn rhi::PipelineManager,
		cmd: &mut dyn rhi::Command,
		device: &dyn rhi::Device,
		alloc: &dyn rhi::Allocator,
		frame_idx: usize,
		mut current_tex_id: u32,
		depth_tex_id: u32,
		velocity_tex_id: u32,
		width: u32,
		height: u32,
		scene_addr: u64,
		time: f32,
		settings: &PostProcessSettings,
	) -> u32 {
		if width == 0 || height == 0 || !settings.has_active_custom_stages(PostProcessInjection::BeforeTonemap) {
			return current_tex_id;
		}

		let frame_slot = frame_idx % self.hdr_ping_pong.len();
		let mut ping = 0usize;

		for stage in &settings.custom_stages {
			if !stage.enabled || stage.injection != PostProcessInjection::BeforeTonemap {
				continue;
			}
			let Some(spirv) = stage.spirv.as_deref() else {
				continue;
			};
			if spirv.is_empty() {
				continue;
			}
			let Some(pipeline) = self.get_or_build_custom_pipeline(pipemng, spirv, HDR_COLOR_FORMAT) else {
				continue;
			};

			self.ensure_hdr_ping_pong(device, alloc, width, height, frame_slot, ping);
			let Some(target) = &self.hdr_ping_pong[frame_slot][ping] else {
				continue;
			};

			let rt = RenderTargetBuilder::new(width, height)
				.colors(&[ColorAttachmentBuilder::new(target.image.as_ref(), target.view.as_ref(), HDR_COLOR_FORMAT)
					.load_op(LoadOp::Clear)
					.store_op(StoreOp::Store)
					.build()])
				.build(device);

			cmd.record_graphics(rt.as_ref(), |pass| {
				pass.set_viewport_and_scissor(width, height);
				pass.bind_pipeline(pipeline.as_ref());

				let pc = CustomPostProcessPushConstants {
					scene_addr,
					color_tex_id: current_tex_id,
					depth_tex_id,
					velocity_tex_id,
					width,
					height,
					time,
					params: stage.params,
				};
				pass.push_constant(ShaderStage::Pixel, 0, &pc);
				pass.draw(3, 1, 0, 0);
			});

			current_tex_id = target.descriptor_id;
			ping = 1 - ping;
		}

		current_tex_id
	}

	#[allow(clippy::too_many_arguments)]
	pub fn record_custom_stages_ldr(
		&mut self,
		pipemng: &dyn rhi::PipelineManager,
		cmd: &mut dyn rhi::Command,
		device: &dyn rhi::Device,
		alloc: &dyn rhi::Allocator,
		mut current_tex_id: u32,
		depth_tex_id: u32,
		velocity_tex_id: u32,
		width: u32,
		height: u32,
		scene_addr: u64,
		time: f32,
		settings: &PostProcessSettings,
	) -> u32 {
		if width == 0 || height == 0 || !settings.has_active_custom_stages(PostProcessInjection::AfterTonemap) {
			return current_tex_id;
		}

		let mut ping = 0usize;
		let format = self.output_color_format;

		for stage in &settings.custom_stages {
			if !stage.enabled || stage.injection != PostProcessInjection::AfterTonemap {
				continue;
			}
			let Some(spirv) = stage.spirv.as_deref() else {
				continue;
			};
			if spirv.is_empty() {
				continue;
			}
			let Some(pipeline) = self.get_or_build_custom_pipeline(pipemng, spirv, format) else {
				continue;
			};

			self.ensure_ldr_ping_pong(device, alloc, width, height, ping);
			let Some(target) = &self.ldr_ping_pong[ping] else {
				continue;
			};

			let rt = RenderTargetBuilder::new(width, height)
				.colors(&[ColorAttachmentBuilder::new(target.image.as_ref(), target.view.as_ref(), target.format)
					.load_op(LoadOp::Clear)
					.store_op(StoreOp::Store)
					.build()])
				.build(device);

			cmd.record_graphics(rt.as_ref(), |pass| {
				pass.set_viewport_and_scissor(width, height);
				pass.bind_pipeline(pipeline.as_ref());

				let pc = CustomPostProcessPushConstants {
					scene_addr,
					color_tex_id: current_tex_id,
					depth_tex_id,
					velocity_tex_id,
					width,
					height,
					time,
					params: stage.params,
				};
				pass.push_constant(ShaderStage::Pixel, 0, &pc);
				pass.draw(3, 1, 0, 0);
			});

			current_tex_id = target.descriptor_id;
			ping = 1 - ping;
		}

		current_tex_id
	}

	
	/// Runs the Jimenez 13-tap downsample + 9-tap tent upsample bloom chain on `hdr_tex_id`.
	/// Returns the top bloom mip descriptor ID if bloom was executed.
	#[allow(clippy::too_many_arguments)]
	pub fn record_bloom(
		&mut self,
		cmd: &mut dyn rhi::Command,
		device: &dyn rhi::Device,
		alloc: &dyn rhi::Allocator,
		hdr_tex_id: u32,
		src_width: u32,
		src_height: u32,
		settings: &PostProcessSettings,
	) -> Option<u32> {
		if !settings.bloom_enabled || settings.bloom_intensity <= 0.0 || src_width < 4 || src_height < 4 {
			return None;
		}

		self.ensure_bloom_mips(device, alloc, src_width, src_height);
		if self.bloom_mips.is_empty() {
			return None;
		}

		// Downsample chain (src -> mip 0 -> mip 1 -> ... -> mip N-1)
		let mut cur_src_tex = hdr_tex_id;
		let mut cur_src_w = src_width;
		let mut cur_src_h = src_height;

		for (idx, mip) in self.bloom_mips.iter().enumerate() {
			let rt = RenderTargetBuilder::new(mip.width, mip.height)
				.colors(
					&[ColorAttachmentBuilder::new(mip.image.as_ref(), mip.view.as_ref(), HDR_COLOR_FORMAT)
						.load_op(LoadOp::Clear)
						.store_op(StoreOp::Store)
						.clear_color([0.0, 0.0, 0.0, 1.0])
						.build()],
				)
				.build(device);

			cmd.record_graphics(rt.as_ref(), |pass| {
				pass.set_viewport_and_scissor(mip.width, mip.height);
				pass.bind_pipeline(self.bloom_downsample_pipeline.as_ref());

				let pc = BloomDownsamplePushConstants {
					src_texel_size: [1.0 / cur_src_w as f32, 1.0 / cur_src_h as f32],
					threshold: settings.bloom_threshold.max(0.0),
					soft_knee: settings.bloom_soft_knee.clamp(0.0, 1.0),
					src_tex_id: cur_src_tex,
					mip_level: idx as u32,
					_pad0: 0,
					_pad1: 0,
				};
				pass.push_constant(ShaderStage::Pixel, 0, &pc);
				pass.draw(3, 1, 0, 0);
			});

			cur_src_tex = mip.descriptor_id;
			cur_src_w = mip.width;
			cur_src_h = mip.height;
		}

		// Upsample chain with additive blending (mip N-1 -> mip N-2 -> ... -> mip 0)
		for idx in (1..self.bloom_mips.len()).rev() {
			let src_mip = &self.bloom_mips[idx];
			let dst_mip = &self.bloom_mips[idx - 1];

			let rt = RenderTargetBuilder::new(dst_mip.width, dst_mip.height)
				.colors(&[
					ColorAttachmentBuilder::new(dst_mip.image.as_ref(), dst_mip.view.as_ref(), HDR_COLOR_FORMAT)
						.load_op(LoadOp::Load)
						.store_op(StoreOp::Store)
						.build(),
				])
				.build(device);

			cmd.record_graphics(rt.as_ref(), |pass| {
				pass.set_viewport_and_scissor(dst_mip.width, dst_mip.height);
				pass.bind_pipeline(self.bloom_upsample_pipeline.as_ref());

				let pc = BloomUpsamplePushConstants {
					src_texel_size: [1.0 / src_mip.width as f32, 1.0 / src_mip.height as f32],
					filter_radius: settings.bloom_radius.clamp(0.25, 4.0),
					src_tex_id: src_mip.descriptor_id,
				};
				pass.push_constant(ShaderStage::Pixel, 0, &pc);
				pass.draw(3, 1, 0, 0);
			});
		}

		Some(self.bloom_mips[0].descriptor_id)
	}

	/// Records the final Tonemapping, Color Grading, Vignette, and linear->sRGB composite pass.
	/// Runs the auto-exposure measurement/adaptation on the final HDR image (if enabled in `settings`).
	/// Record after TAA/upscaling and before `record_tonemap`, outside of any render pass.
	pub fn record_auto_exposure(
		&mut self,
		cmd: &mut dyn rhi::Command,
		hdr_tex_id: u32,
		width: u32,
		height: u32,
		delta_time: f32,
		settings: &PostProcessSettings,
	) {
		self.exposure_state_address = self
			.auto_exposure
			.as_mut()
			.and_then(|ae| ae.record(cmd, hdr_tex_id, width, height, delta_time, settings));
	}

	#[allow(clippy::too_many_arguments)]
	pub fn record_tonemap(
		&self,
		cmd: &mut dyn rhi::Command,
		target: &dyn rhi::RenderTarget,
		width: u32,
		height: u32,
		hdr_tex_id: u32,
		bloom_tex_id: Option<u32>,
		settings: &PostProcessSettings,
	) {
		let target_no_depth = target.without_depth().clear_color([0.0, 0.0, 0.0, 1.0]);
		cmd.record_graphics(target_no_depth.as_ref(), |pass| {
			pass.set_viewport_and_scissor(width, height);
			pass.bind_pipeline(self.tonemap_pipeline.as_ref());

			let pc = TonemapPushConstants {
				hdr_tex_id,
				bloom_tex_id: bloom_tex_id.unwrap_or(0),
				tonemapper: settings.tonemapper.to_u32(),
				bloom_enabled: u32::from(bloom_tex_id.is_some()),
				exposure: settings.exposure.max(0.0),
				bloom_intensity: settings.bloom_intensity.max(0.0),
				contrast: settings.contrast.max(0.0),
				saturation: settings.saturation.max(0.0),
				temperature: settings.temperature,
				tint: settings.tint,
				vignette_intensity: settings.vignette_intensity.clamp(0.0, 1.0),
				vignette_smoothness: settings.vignette_smoothness.clamp(0.01, 1.0),
				exposure_state_address: self.exposure_state_address.unwrap_or(0),
				auto_exposure: u32::from(self.exposure_state_address.is_some()),
				_pad0: 0,
			};
			pass.push_constant(ShaderStage::Pixel, 0, &pc);
			pass.draw(3, 1, 0, 0);
		});
	}
}
