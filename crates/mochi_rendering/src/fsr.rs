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
static FSR3_UPSCALE_FRAG_SPV: &[u8] = include_bytes!("../../../res/shaders/fsr3_upscale.frag.spv");
static FSR3_RCAS_FRAG_SPV: &[u8] = include_bytes!("../../../res/shaders/taa_sharpen.frag.spv");

pub const DEFAULT_FSR_BLEND_FACTOR: f32 = 0.08;
pub const DEFAULT_FSR_SHARPNESS: f32 = 0.25;

#[repr(C)]
#[derive(Copy, Clone, Debug)]
pub struct Fsr3UpscalePushConstants {
	pub render_metrics: [f32; 4],
	pub display_metrics: [f32; 4],
	pub jitter: [f32; 4],
	pub color_tex_id: u32,
	pub velocity_tex_id: u32,
	pub depth_tex_id: u32,
	pub history_tex_id: u32,
	pub has_history: u32,
	pub blend_factor: f32,
	pub _pad0: f32,
	pub _pad1: f32,
}

#[repr(C)]
#[derive(Copy, Clone, Debug)]
pub struct FsrRcasPushConstants {
	pub rt_metrics: [f32; 4],
	pub texture_id: u32,
	pub sharpness: f32,
	pub _pad0: f32,
	pub _pad1: f32,
}

unsafe impl rhi::NoUninit for Fsr3UpscalePushConstants {}
unsafe impl rhi::NoUninit for FsrRcasPushConstants {}

pub struct FsrTargets {
	pub width: u32,
	pub height: u32,
	pub history_images: [Box<dyn rhi::Image2>; 2],
	pub history_views: [Box<dyn rhi::View2>; 2],
	pub history_descriptor_ids: [u32; 2],
}

pub struct FsrManager {
	pub linear_sampler: Box<dyn rhi::Sampler2>,

	// Pass 1: AMD FSR 3.1 Temporal Super Resolution Upscale pipeline
	pub upscale_pipeline: Arc<dyn PipelineGraphics>,
	pub upscale_layout: Arc<dyn PipelineLayout>,

	// Pass 2: AMD RCAS (Robust Contrast Adaptive Sharpening) pipeline
	pub rcas_pipeline: Arc<dyn PipelineGraphics>,
	pub rcas_layout: Arc<dyn PipelineLayout>,

	pub swapchain_color_format: Format,
	pub has_history: bool,
	pub blend_factor: f32,
	pub sharpness: f32,

	pub targets: Option<FsrTargets>,
}

impl FsrManager {
	pub fn new(pipemng: &dyn rhi::PipelineManager, alloc: &dyn rhi::Allocator, swapchain_color_format: Format) -> Self {
		mochi_verb!("Initializing FidelityFX FSR 3.1 (Temporal Super Resolution) subsystem");

		let linear_sampler = Sampler2Builder::new(
			[rhi::SamplerAddressMode::ClampToEdge; 3],
			rhi::SamplerFilter::Linear,
			rhi::SamplerFilter::Linear,
		)
		.build(alloc);

		// 1. Pass 1 Pipeline: FSR 3.1 Upscale
		let upscale_vert = ShaderBuilder::new(ShaderStage::Vertex, FULLSCREEN_VERT_SPV, "main")
			.build(pipemng)
			.expect("Failed to create FSR upscale vert shader");
		let upscale_frag = ShaderBuilder::new(ShaderStage::Pixel, FSR3_UPSCALE_FRAG_SPV, "main")
			.build(pipemng)
			.expect("Failed to create FSR upscale frag shader");
		let upscale_layout = PipelineLayoutBuilder::new(vec![PushConstantSlot {
			stage: ShaderStage::Pixel,
			types: vec![VT::new(
				std::mem::size_of::<Fsr3UpscalePushConstants>() as u64,
				4,
				Format::Undefined,
				1,
			)],
		}])
		.build(pipemng)
		.expect("Failed to create FSR upscale layout");
		let upscale_pipeline = PipelineGraphicsBuilder::new(upscale_layout.as_ref(), vec![upscale_vert.as_ref(), upscale_frag.as_ref()])
			.color_targets(&[rhi::ColorTargetState::new(swapchain_color_format, BlendState::DISABLED)])
			.build(pipemng)
			.expect("Failed to create FSR upscale pipeline");

		// 2. Pass 2 Pipeline: RCAS
		let rcas_vert = ShaderBuilder::new(ShaderStage::Vertex, FULLSCREEN_VERT_SPV, "main")
			.build(pipemng)
			.expect("Failed to create FSR RCAS vert shader");
		let rcas_frag = ShaderBuilder::new(ShaderStage::Pixel, FSR3_RCAS_FRAG_SPV, "main")
			.build(pipemng)
			.expect("Failed to create FSR RCAS frag shader");
		let rcas_layout = PipelineLayoutBuilder::new(vec![PushConstantSlot {
			stage: ShaderStage::Pixel,
			types: vec![VT::new(std::mem::size_of::<FsrRcasPushConstants>() as u64, 4, Format::Undefined, 1)],
		}])
		.build(pipemng)
		.expect("Failed to create FSR RCAS layout");
		let rcas_pipeline = PipelineGraphicsBuilder::new(rcas_layout.as_ref(), vec![rcas_vert.as_ref(), rcas_frag.as_ref()])
			.color_targets(&[rhi::ColorTargetState::new(swapchain_color_format, BlendState::DISABLED)])
			.build(pipemng)
			.expect("Failed to create FSR RCAS pipeline");

		Self {
			linear_sampler,
			upscale_pipeline,
			upscale_layout,
			rcas_pipeline,
			rcas_layout,
			swapchain_color_format,
			has_history: false,
			blend_factor: DEFAULT_FSR_BLEND_FACTOR,
			sharpness: DEFAULT_FSR_SHARPNESS,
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

		let (history_images, history_views, history_descriptor_ids) = Self::create_history_targets(
			device,
			alloc,
			width,
			height,
			self.swapchain_color_format,
			self.linear_sampler.as_ref(),
		);

		self.has_history = false;
		self.targets = Some(FsrTargets {
			width,
			height,
			history_images,
			history_views,
			history_descriptor_ids,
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

		let upscale_vert = ShaderBuilder::new(ShaderStage::Vertex, FULLSCREEN_VERT_SPV, "main")
			.build(pipemng)
			.expect("Failed to create FSR upscale vert shader");
		let upscale_frag = ShaderBuilder::new(ShaderStage::Pixel, FSR3_UPSCALE_FRAG_SPV, "main")
			.build(pipemng)
			.expect("Failed to create FSR upscale frag shader");
		self.upscale_pipeline = PipelineGraphicsBuilder::new(self.upscale_layout.as_ref(), vec![upscale_vert.as_ref(), upscale_frag.as_ref()])
			.color_targets(&[rhi::ColorTargetState::new(swapchain_color_format, BlendState::DISABLED)])
			.build(pipemng)
			.expect("Failed to recreate FSR upscale pipeline");

		let rcas_vert = ShaderBuilder::new(ShaderStage::Vertex, FULLSCREEN_VERT_SPV, "main")
			.build(pipemng)
			.expect("Failed to create FSR RCAS vert shader");
		let rcas_frag = ShaderBuilder::new(ShaderStage::Pixel, FSR3_RCAS_FRAG_SPV, "main")
			.build(pipemng)
			.expect("Failed to create FSR RCAS frag shader");
		self.rcas_pipeline = PipelineGraphicsBuilder::new(self.rcas_layout.as_ref(), vec![rcas_vert.as_ref(), rcas_frag.as_ref()])
			.color_targets(&[rhi::ColorTargetState::new(swapchain_color_format, BlendState::DISABLED)])
			.build(pipemng)
			.expect("Failed to recreate FSR RCAS pipeline");
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn test_fsr_constants_layout() {
		assert_eq!(std::mem::size_of::<Fsr3UpscalePushConstants>(), 80);
		assert_eq!(std::mem::size_of::<FsrRcasPushConstants>(), 32);
	}
}
