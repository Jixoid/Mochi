/*
	This file is part of QAOS

	This file is licensed under the GNU General Public License version 3 (GPL3).

	You should have received a copy of the GNU General Public License
	along with QAOS. If not, see <https://www.gnu.org/licenses/>.

	Copyright (c) 2025-2026 by Kadir Aydın.
*/


use std::sync::Arc;
use mochi_rhi::{
	self as rhi, BlendState, Format, Image2Builder, PipelineGraphics, PipelineGraphicsBuilder, PipelineLayout, PipelineLayoutBuilder,
	PushConstantSlot, Sampler2Builder, ShaderBuilder, ShaderStage, VT, View2Builder,
};
use mochi_except::*;


static FULLSCREEN_VERT_SPV: &[u8] = include_bytes!("../../../res/shaders/fullscreen.vert.spv");
static FSR3_FRAME_GEN_FRAG_SPV: &[u8] = include_bytes!("../../../res/shaders/fsr3_frame_gen.frag.spv");
static FULLSCREEN_BLIT_FRAG_SPV: &[u8] = include_bytes!("../../../res/shaders/fullscreen_blit.frag.spv");

pub const DEFAULT_INTERPOLATION_FACTOR: f32 = 0.5;
pub const DEFAULT_DISOCCLUSION_THRESHOLD: f32 = 0.08;

#[repr(C)]
#[derive(Copy, Clone, Debug)]
pub struct Fsr3FrameGenPushConstants {
	pub display_metrics: [f32; 4],
	pub prev_color_tex_id: u32,
	pub curr_color_tex_id: u32,
	pub velocity_tex_id: u32,
	pub depth_tex_id: u32,
	pub interpolation_factor: f32,
	pub disocclusion_threshold: f32,
	pub has_history: u32,
	pub _pad0: f32,
}

#[repr(C)]
#[derive(Copy, Clone, Debug)]
pub struct FullscreenBlitPushConstants {
	pub texture_id: u32,
	pub _pad0: u32,
	pub _pad1: u32,
	pub _pad2: u32,
}

unsafe impl rhi::NoUninit for Fsr3FrameGenPushConstants {}
unsafe impl rhi::NoUninit for FullscreenBlitPushConstants {}

pub struct FsrFrameGenTargets {
	pub width: u32,
	pub height: u32,
	pub color_images: [Box<dyn rhi::Image2>; 2],
	pub color_views: [Box<dyn rhi::View2>; 2],
	pub color_descriptor_ids: [u32; 2],
}

pub struct FsrFrameGenManager {
	pub linear_sampler: Box<dyn rhi::Sampler2>,

	// Pipeline: AMD FSR 3.1 Optical Flow Frame Generation
	pub frame_gen_pipeline: Arc<dyn PipelineGraphics>,
	pub frame_gen_layout: Arc<dyn PipelineLayout>,

	// Pipeline: Real Frame direct blit to swapchain
	pub blit_pipeline: Arc<dyn PipelineGraphics>,
	pub blit_layout: Arc<dyn PipelineLayout>,

	pub swapchain_color_format: Format,
	pub has_history: bool,
	pub interpolation_factor: f32,
	pub disocclusion_threshold: f32,

	pub targets: Option<FsrFrameGenTargets>,
}

impl FsrFrameGenManager {
	pub fn new(pipemng: &dyn rhi::PipelineManager, alloc: &dyn rhi::Allocator, swapchain_color_format: Format) -> Self {
		mochi_verb!("Initializing FidelityFX FSR 3.1 (Frame Generation) subsystem");

		let linear_sampler = Sampler2Builder::new(
			[rhi::SamplerAddressMode::ClampToEdge; 3],
			rhi::SamplerFilter::Linear,
			rhi::SamplerFilter::Linear,
		)
		.build(alloc);

		// 1. Frame Generation Pipeline
		let fg_vert = ShaderBuilder::new(ShaderStage::Vertex, FULLSCREEN_VERT_SPV, "main")
			.build(pipemng)
			.expect("Failed to create frame_gen vertex shader");
		let fg_frag = ShaderBuilder::new(ShaderStage::Pixel, FSR3_FRAME_GEN_FRAG_SPV, "main")
			.build(pipemng)
			.expect("Failed to create frame_gen fragment shader");
		let frame_gen_layout = PipelineLayoutBuilder::new(vec![PushConstantSlot {
			stage: ShaderStage::Pixel,
			types: vec![VT::new(
				std::mem::size_of::<Fsr3FrameGenPushConstants>() as u64,
				4,
				Format::Undefined,
				1,
			)],
		}])
		.build(pipemng)
		.expect("Failed to create frame_gen pipeline layout");
		let frame_gen_pipeline = PipelineGraphicsBuilder::new(frame_gen_layout.as_ref(), vec![fg_vert.as_ref(), fg_frag.as_ref()])
			.color_targets(&[rhi::ColorTargetState::new(swapchain_color_format, BlendState::DISABLED)])
			.build(pipemng)
			.expect("Failed to create frame_gen pipeline");

		// 2. Real Frame Blit Pipeline
		let blit_vert = ShaderBuilder::new(ShaderStage::Vertex, FULLSCREEN_VERT_SPV, "main")
			.build(pipemng)
			.expect("Failed to create blit vertex shader");
		let blit_frag = ShaderBuilder::new(ShaderStage::Pixel, FULLSCREEN_BLIT_FRAG_SPV, "main")
			.build(pipemng)
			.expect("Failed to create blit fragment shader");
		let blit_layout = PipelineLayoutBuilder::new(vec![PushConstantSlot {
			stage: ShaderStage::Pixel,
			types: vec![VT::new(
				std::mem::size_of::<FullscreenBlitPushConstants>() as u64,
				4,
				Format::Undefined,
				1,
			)],
		}])
		.build(pipemng)
		.expect("Failed to create blit pipeline layout");
		let blit_pipeline = PipelineGraphicsBuilder::new(blit_layout.as_ref(), vec![blit_vert.as_ref(), blit_frag.as_ref()])
			.color_targets(&[rhi::ColorTargetState::new(swapchain_color_format, BlendState::DISABLED)])
			.build(pipemng)
			.expect("Failed to create blit pipeline");

		Self {
			linear_sampler,
			frame_gen_pipeline,
			frame_gen_layout,
			blit_pipeline,
			blit_layout,
			swapchain_color_format,
			has_history: false,
			interpolation_factor: DEFAULT_INTERPOLATION_FACTOR,
			disocclusion_threshold: DEFAULT_DISOCCLUSION_THRESHOLD,
			targets: None,
		}
	}

	pub fn ensure_targets(&mut self, device: &dyn rhi::Device, alloc: &dyn rhi::Allocator, width: u32, height: u32) {
		if let Some(targets) = &self.targets
			&& targets.width == width
			&& targets.height == height
		{
			return;
		}

		let (color_images, color_views, color_descriptor_ids) = Self::create_history_targets(
			device,
			alloc,
			width,
			height,
			self.swapchain_color_format,
			self.linear_sampler.as_ref(),
		);

		self.has_history = false;
		self.targets = Some(FsrFrameGenTargets {
			width,
			height,
			color_images,
			color_views,
			color_descriptor_ids,
		});
	}

	pub fn free_targets(&mut self) {
		self.targets = None;
		self.has_history = false;
	}

	fn create_history_targets(
		device: &dyn rhi::Device,
		alloc: &dyn rhi::Allocator,
		width: u32,
		height: u32,
		format: Format,
		sampler: &dyn rhi::Sampler2,
	) -> ([Box<dyn rhi::Image2>; 2], [Box<dyn rhi::View2>; 2], [u32; 2]) {
		let img0 = Image2Builder::new(width, height, format)
			.usage(rhi::ImageUsage::ColorAttachment | rhi::ImageUsage::Sampled)
			.build(alloc);
		let view0 = View2Builder::new(img0.as_ref(), format).build(alloc);
		let desc0 = device.write_texture_descriptor(view0.as_ref(), sampler);

		let img1 = Image2Builder::new(width, height, format)
			.usage(rhi::ImageUsage::ColorAttachment | rhi::ImageUsage::Sampled)
			.build(alloc);
		let view1 = View2Builder::new(img1.as_ref(), format).build(alloc);
		let desc1 = device.write_texture_descriptor(view1.as_ref(), sampler);

		([img0, img1], [view0, view1], [desc0, desc1])
	}

	pub fn update_swapchain_format(&mut self, pipemng: &dyn rhi::PipelineManager, swapchain_color_format: Format) {
		if self.swapchain_color_format == swapchain_color_format {
			return;
		}

		self.swapchain_color_format = swapchain_color_format;
		self.targets = None;
		self.has_history = false;

		let fg_vert = ShaderBuilder::new(ShaderStage::Vertex, FULLSCREEN_VERT_SPV, "main")
			.build(pipemng)
			.expect("Failed to create frame_gen vertex shader");
		let fg_frag = ShaderBuilder::new(ShaderStage::Pixel, FSR3_FRAME_GEN_FRAG_SPV, "main")
			.build(pipemng)
			.expect("Failed to create frame_gen fragment shader");
		self.frame_gen_pipeline = PipelineGraphicsBuilder::new(self.frame_gen_layout.as_ref(), vec![fg_vert.as_ref(), fg_frag.as_ref()])
			.color_targets(&[rhi::ColorTargetState::new(swapchain_color_format, BlendState::DISABLED)])
			.build(pipemng)
			.expect("Failed to recreate frame_gen pipeline");

		let blit_vert = ShaderBuilder::new(ShaderStage::Vertex, FULLSCREEN_VERT_SPV, "main")
			.build(pipemng)
			.expect("Failed to create blit vertex shader");
		let blit_frag = ShaderBuilder::new(ShaderStage::Pixel, FULLSCREEN_BLIT_FRAG_SPV, "main")
			.build(pipemng)
			.expect("Failed to create blit fragment shader");
		self.blit_pipeline = PipelineGraphicsBuilder::new(self.blit_layout.as_ref(), vec![blit_vert.as_ref(), blit_frag.as_ref()])
			.color_targets(&[rhi::ColorTargetState::new(swapchain_color_format, BlendState::DISABLED)])
			.build(pipemng)
			.expect("Failed to recreate blit pipeline");
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn test_frame_gen_constants_layout() {
		assert_eq!(std::mem::size_of::<Fsr3FrameGenPushConstants>(), 48);
		assert_eq!(std::mem::size_of::<FullscreenBlitPushConstants>(), 16);
	}
}
