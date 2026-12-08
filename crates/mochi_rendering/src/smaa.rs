// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use std::sync::Arc;
use mochi_rhi::{
	self as rhi, BlendState, Format, Image2Builder, PipelineGraphics, PipelineGraphicsBuilder, PipelineLayout, PipelineLayoutBuilder,
	PushConstantSlot, Sampler2Builder, ShaderBuilder, ShaderStage, TransferTime, UploadImage2Builder, VT, View2Builder,
};
use mochi_except::*;


static SMAA_AREA_BYTES: &[u8] = include_bytes!("../../../res/textures/smaa_area.bin");
static SMAA_SEARCH_BYTES: &[u8] = include_bytes!("../../../res/textures/smaa_search.bin");

static SMAA_EDGE_VERT_SPV: &[u8] = include_bytes!("../../../res/shaders/smaa_edge.vert.spv");
static SMAA_EDGE_FRAG_SPV: &[u8] = include_bytes!("../../../res/shaders/smaa_edge.frag.spv");
static SMAA_BLEND_VERT_SPV: &[u8] = include_bytes!("../../../res/shaders/smaa_blend.vert.spv");
static SMAA_BLEND_FRAG_SPV: &[u8] = include_bytes!("../../../res/shaders/smaa_blend.frag.spv");
static SMAA_NEIGHBOR_VERT_SPV: &[u8] = include_bytes!("../../../res/shaders/smaa_neighbor.vert.spv");
static SMAA_NEIGHBOR_FRAG_SPV: &[u8] = include_bytes!("../../../res/shaders/smaa_neighbor.frag.spv");
static SMAA_NEIGHBOR_REPROJECT_FRAG_SPV: &[u8] = include_bytes!("../../../res/shaders/smaa_neighbor_reproject.frag.spv");
static SMAA_RESOLVE_VERT_SPV: &[u8] = include_bytes!("../../../res/shaders/smaa_resolve.vert.spv");
static SMAA_RESOLVE_FRAG_SPV: &[u8] = include_bytes!("../../../res/shaders/smaa_resolve.frag.spv");

pub const AREATEX_WIDTH: u32 = 160;
pub const AREATEX_HEIGHT: u32 = 560;

pub const SEARCHTEX_WIDTH: u32 = 64;
pub const SEARCHTEX_HEIGHT: u32 = 16;


#[repr(C)]
#[derive(Copy, Clone, Debug)]
pub struct SmaaEdgePushConstants {
	pub rt_metrics: [f32; 4],
	pub color_tex_id: u32,
	pub _pad0: u32,
	pub _pad1: u32,
	pub _pad2: u32,
}

#[repr(C)]
#[derive(Copy, Clone, Debug)]
pub struct SmaaBlendPushConstants {
	pub rt_metrics: [f32; 4],
	pub subsample_indices: [f32; 4],
	pub edges_tex_id: u32,
	pub area_tex_id: u32,
	pub search_tex_id: u32,
	pub _pad: u32,
}

#[repr(C)]
#[derive(Copy, Clone, Debug)]
pub struct SmaaNeighborPushConstants {
	pub rt_metrics: [f32; 4],
	pub color_tex_id: u32,
	pub blend_tex_id: u32,
	pub velocity_tex_id: u32,
	pub _pad: u32,
}

#[repr(C)]
#[derive(Copy, Clone, Debug)]
pub struct SmaaResolvePushConstants {
	pub rt_metrics: [f32; 4],
	pub current_color_tex_id: u32,
	pub previous_color_tex_id: u32,
	pub velocity_tex_id: u32,
	pub has_history: u32,
}

unsafe impl rhi::NoUninit for SmaaEdgePushConstants {}
unsafe impl rhi::NoUninit for SmaaBlendPushConstants {}
unsafe impl rhi::NoUninit for SmaaNeighborPushConstants {}
unsafe impl rhi::NoUninit for SmaaResolvePushConstants {}

pub struct SmaaTargets {
	pub width: u32,
	pub height: u32,

	// Edges target (R8G8_UNORM)
	pub edges_image: Box<dyn rhi::Image2>,
	pub edges_view: Box<dyn rhi::View2>,
	pub edges_descriptor_id: u32,

	// Blending weights target (RGBA8_UNORM)
	pub blend_image: Box<dyn rhi::Image2>,
	pub blend_view: Box<dyn rhi::View2>,
	pub blend_descriptor_id: u32,

	// History targets (ping-pong)
	pub history_images: Option<[Box<dyn rhi::Image2>; 2]>,
	pub history_views: Option<[Box<dyn rhi::View2>; 2]>,
	pub history_descriptor_ids: Option<[u32; 2]>,
}

pub struct SmaaManager {
	// Precomputed lookup textures
	pub area_image: Box<dyn rhi::Image2>,
	pub area_view: Box<dyn rhi::View2>,
	pub area_descriptor_id: u32,

	pub search_image: Box<dyn rhi::Image2>,
	pub search_view: Box<dyn rhi::View2>,
	pub search_descriptor_id: u32,

	pub linear_sampler: Box<dyn rhi::Sampler2>,
	pub point_sampler: Box<dyn rhi::Sampler2>,

	// Edge detection pipeline
	pub edge_pipeline: Arc<dyn PipelineGraphics>,
	pub edge_layout: Arc<dyn PipelineLayout>,

	// Blending weights calculation pipeline
	pub blend_pipeline: Arc<dyn PipelineGraphics>,
	pub blend_layout: Arc<dyn PipelineLayout>,

	// Neighborhood blending pipeline (non-reprojected)
	pub neighbor_pipeline: Arc<dyn PipelineGraphics>,
	pub neighbor_layout: Arc<dyn PipelineLayout>,

	// Neighborhood blending pipeline (reprojected with velocity in alpha)
	pub neighbor_reproject_pipeline: Arc<dyn PipelineGraphics>,
	pub neighbor_reproject_layout: Arc<dyn PipelineLayout>,

	// Temporal resolve pipeline
	pub resolve_pipeline: Arc<dyn PipelineGraphics>,
	pub resolve_layout: Arc<dyn PipelineLayout>,

	pub swapchain_color_format: Format,
	pub has_history: bool,

	// Dynamic targets
	pub targets: Option<SmaaTargets>,
}

impl SmaaManager {
	pub fn new(
		device: &dyn rhi::Device,
		alloc: &dyn rhi::Allocator,
		pipemng: &dyn rhi::PipelineManager,
		uploader: &dyn rhi::Uploader,
		swapchain_color_format: Format,
	) -> Self {
		let linear_sampler = Sampler2Builder::new(
			[rhi::SamplerAddressMode::ClampToEdge; 3],
			rhi::SamplerFilter::Linear,
			rhi::SamplerFilter::Linear,
		)
		.build(alloc);

		let point_sampler = Sampler2Builder::new(
			[rhi::SamplerAddressMode::ClampToEdge; 3],
			rhi::SamplerFilter::Nearest,
			rhi::SamplerFilter::Nearest,
		)
		.build(alloc);

		// Upload precomputed AreaTex (160x560 R8G8_UNORM)
		let mut area_image = Image2Builder::new(AREATEX_WIDTH, AREATEX_HEIGHT, Format::V2Norm8U)
			.usage(rhi::ImageUsage::Sampled | rhi::ImageUsage::TransferDst)
			.build(alloc);
		UploadImage2Builder::new(area_image.as_mut(), SMAA_AREA_BYTES)
			.time(TransferTime::Now)
			.upload(uploader);
		let area_view = View2Builder::new(area_image.as_ref(), Format::V2Norm8U).build(alloc);
		let area_descriptor_id = device.write_texture_descriptor(area_view.as_ref(), linear_sampler.as_ref());

		// Upload precomputed SearchTex (64x16 R8_UNORM)
		let mut search_image = Image2Builder::new(SEARCHTEX_WIDTH, SEARCHTEX_HEIGHT, Format::Norm8U)
			.usage(rhi::ImageUsage::Sampled | rhi::ImageUsage::TransferDst)
			.build(alloc);
		UploadImage2Builder::new(search_image.as_mut(), SMAA_SEARCH_BYTES)
			.time(TransferTime::Now)
			.upload(uploader);
		let search_view = View2Builder::new(search_image.as_ref(), Format::Norm8U).build(alloc);
		let search_descriptor_id = device.write_texture_descriptor(search_view.as_ref(), point_sampler.as_ref());

		// Create Pass 1 Pipeline (Edge Detection)
		let edge_vert = ShaderBuilder::new(ShaderStage::Vertex, SMAA_EDGE_VERT_SPV, "main")
			.build(pipemng)
			.expect("Failed to create SMAA edge vert shader");
		let edge_frag = ShaderBuilder::new(ShaderStage::Pixel, SMAA_EDGE_FRAG_SPV, "main")
			.build(pipemng)
			.expect("Failed to create SMAA edge frag shader");
		let edge_layout = PipelineLayoutBuilder::new(vec![PushConstantSlot {
			stage: ShaderStage::Vertex | ShaderStage::Pixel,
			types: vec![VT::new(
				std::mem::size_of::<SmaaEdgePushConstants>() as u64,
				4,
				Format::Undefined,
				1,
			)],
		}])
		.build(pipemng)
		.expect("Failed to create SMAA edge layout");
		let edge_pipeline = PipelineGraphicsBuilder::new(edge_layout.as_ref(), vec![edge_vert.as_ref(), edge_frag.as_ref()])
			.polygon_mode(rhi::PolygonMode::Fill)
			.topology(rhi::PrimitiveTopology::TriangleList)
			.color_targets(&[rhi::ColorTargetState::new(Format::V2Norm8U, BlendState::DISABLED)])
			.samples(rhi::MsaaSamples::Off)
			.build(pipemng)
			.expect("Failed to create SMAA edge pipeline");

		// Create Pass 2 Pipeline (Blending Weights)
		let blend_vert = ShaderBuilder::new(ShaderStage::Vertex, SMAA_BLEND_VERT_SPV, "main")
			.build(pipemng)
			.expect("Failed to create SMAA blend vert shader");
		let blend_frag = ShaderBuilder::new(ShaderStage::Pixel, SMAA_BLEND_FRAG_SPV, "main")
			.build(pipemng)
			.expect("Failed to create SMAA blend frag shader");
		let blend_layout = PipelineLayoutBuilder::new(vec![PushConstantSlot {
			stage: ShaderStage::Vertex | ShaderStage::Pixel,
			types: vec![VT::new(
				std::mem::size_of::<SmaaBlendPushConstants>() as u64,
				4,
				Format::Undefined,
				1,
			)],
		}])
		.build(pipemng)
		.expect("Failed to create SMAA blend layout");
		let blend_pipeline = PipelineGraphicsBuilder::new(blend_layout.as_ref(), vec![blend_vert.as_ref(), blend_frag.as_ref()])
			.polygon_mode(rhi::PolygonMode::Fill)
			.topology(rhi::PrimitiveTopology::TriangleList)
			.color_targets(&[rhi::ColorTargetState::new(Format::V4Norm8U, BlendState::DISABLED)])
			.samples(rhi::MsaaSamples::Off)
			.build(pipemng)
			.expect("Failed to create SMAA blend pipeline");

		// Create Pass 3 Pipeline (Neighborhood Blending - Non-reprojected)
		let neighbor_vert = ShaderBuilder::new(ShaderStage::Vertex, SMAA_NEIGHBOR_VERT_SPV, "main")
			.build(pipemng)
			.expect("Failed to create SMAA neighbor vert shader");
		let neighbor_frag = ShaderBuilder::new(ShaderStage::Pixel, SMAA_NEIGHBOR_FRAG_SPV, "main")
			.build(pipemng)
			.expect("Failed to create SMAA neighbor frag shader");
		let neighbor_layout = PipelineLayoutBuilder::new(vec![PushConstantSlot {
			stage: ShaderStage::Vertex | ShaderStage::Pixel,
			types: vec![VT::new(
				std::mem::size_of::<SmaaNeighborPushConstants>() as u64,
				4,
				Format::Undefined,
				1,
			)],
		}])
		.build(pipemng)
		.expect("Failed to create SMAA neighbor layout");
		let neighbor_pipeline = PipelineGraphicsBuilder::new(neighbor_layout.as_ref(), vec![neighbor_vert.as_ref(), neighbor_frag.as_ref()])
			.polygon_mode(rhi::PolygonMode::Fill)
			.topology(rhi::PrimitiveTopology::TriangleList)
			.color_targets(&[rhi::ColorTargetState::new(swapchain_color_format, BlendState::DISABLED)])
			.samples(rhi::MsaaSamples::Off)
			.build(pipemng)
			.expect("Failed to create SMAA neighbor pipeline");

		// Create Pass 3 Pipeline (Neighborhood Blending - Reprojected with Velocity)
		let neighbor_reproject_frag = ShaderBuilder::new(ShaderStage::Pixel, SMAA_NEIGHBOR_REPROJECT_FRAG_SPV, "main")
			.build(pipemng)
			.expect("Failed to create SMAA neighbor reproject frag shader");
		let neighbor_reproject_layout = PipelineLayoutBuilder::new(vec![PushConstantSlot {
			stage: ShaderStage::Vertex | ShaderStage::Pixel,
			types: vec![VT::new(
				std::mem::size_of::<SmaaNeighborPushConstants>() as u64,
				4,
				Format::Undefined,
				1,
			)],
		}])
		.build(pipemng)
		.expect("Failed to create SMAA neighbor reproject layout");
		let neighbor_reproject_pipeline = PipelineGraphicsBuilder::new(
			neighbor_reproject_layout.as_ref(),
			vec![neighbor_vert.as_ref(), neighbor_reproject_frag.as_ref()],
		)
		.polygon_mode(rhi::PolygonMode::Fill)
		.topology(rhi::PrimitiveTopology::TriangleList)
		.color_targets(&[rhi::ColorTargetState::new(swapchain_color_format, BlendState::DISABLED)])
		.samples(rhi::MsaaSamples::Off)
		.build(pipemng)
		.expect("Failed to create SMAA neighbor reproject pipeline");

		// Create Pass 4 Pipeline (Temporal Resolve)
		let resolve_vert = ShaderBuilder::new(ShaderStage::Vertex, SMAA_RESOLVE_VERT_SPV, "main")
			.build(pipemng)
			.expect("Failed to create SMAA resolve vert shader");
		let resolve_frag = ShaderBuilder::new(ShaderStage::Pixel, SMAA_RESOLVE_FRAG_SPV, "main")
			.build(pipemng)
			.expect("Failed to create SMAA resolve frag shader");
		let resolve_layout = PipelineLayoutBuilder::new(vec![PushConstantSlot {
			stage: ShaderStage::Pixel,
			types: vec![VT::new(
				std::mem::size_of::<SmaaResolvePushConstants>() as u64,
				4,
				Format::Undefined,
				1,
			)],
		}])
		.build(pipemng)
		.expect("Failed to create SMAA resolve layout");
		let resolve_pipeline = PipelineGraphicsBuilder::new(resolve_layout.as_ref(), vec![resolve_vert.as_ref(), resolve_frag.as_ref()])
			.polygon_mode(rhi::PolygonMode::Fill)
			.topology(rhi::PrimitiveTopology::TriangleList)
			.color_targets(&[rhi::ColorTargetState::new(swapchain_color_format, BlendState::DISABLED)])
			.samples(rhi::MsaaSamples::Off)
			.build(pipemng)
			.expect("Failed to create SMAA resolve pipeline");

		mochi_verb!("SMAA subsystems and pipelines initialized successfully");

		Self {
			area_image,
			area_view,
			area_descriptor_id,
			search_image,
			search_view,
			search_descriptor_id,
			linear_sampler,
			point_sampler,
			edge_pipeline,
			edge_layout,
			blend_pipeline,
			blend_layout,
			neighbor_pipeline,
			neighbor_layout,
			neighbor_reproject_pipeline,
			neighbor_reproject_layout,
			resolve_pipeline,
			resolve_layout,
			swapchain_color_format,
			has_history: false,
			targets: None,
		}
	}

	pub fn ensure_targets(&mut self, device: &dyn rhi::Device, alloc: &dyn rhi::Allocator, width: u32, height: u32, needs_history: bool) {
		if let Some(targets) = &mut self.targets
			&& targets.width == width
			&& targets.height == height
		{
			if needs_history && targets.history_images.is_none() {
				let (imgs, views, descs) = Self::create_history_targets(
					device,
					alloc,
					width,
					height,
					self.swapchain_color_format,
					self.linear_sampler.as_ref(),
				);
				targets.history_images = Some(imgs);
				targets.history_views = Some(views);
				targets.history_descriptor_ids = Some(descs);
				self.has_history = false;
			} else if !needs_history && targets.history_images.is_some() {
				targets.history_images = None;
				targets.history_views = None;
				targets.history_descriptor_ids = None;
				self.has_history = false;
			}
			return;
		}

		// Edges (R8G8_UNORM)
		let edges_image = Image2Builder::new(width, height, Format::V2Norm8U)
			.usage(rhi::ImageUsage::ColorAttachment | rhi::ImageUsage::Sampled)
			.build(alloc);

		let edges_view = View2Builder::new(edges_image.as_ref(), Format::V2Norm8U).build(alloc);
		let edges_descriptor_id = device.write_texture_descriptor(edges_view.as_ref(), self.linear_sampler.as_ref());

		// Blending Weights (RGBA8_UNORM)
		let blend_image = Image2Builder::new(width, height, Format::V4Norm8U)
			.usage(rhi::ImageUsage::ColorAttachment | rhi::ImageUsage::Sampled)
			.build(alloc);

		let blend_view = View2Builder::new(blend_image.as_ref(), Format::V4Norm8U).build(alloc);
		let blend_descriptor_id = device.write_texture_descriptor(blend_view.as_ref(), self.linear_sampler.as_ref());

		let (history_images, history_views, history_descriptor_ids) = if needs_history {
			let (imgs, views, descs) = Self::create_history_targets(
				device,
				alloc,
				width,
				height,
				self.swapchain_color_format,
				self.linear_sampler.as_ref(),
			);
			(Some(imgs), Some(views), Some(descs))
		} else {
			(None, None, None)
		};

		self.has_history = false;
		self.targets = Some(SmaaTargets {
			width,
			height,
			edges_image,
			edges_view,
			edges_descriptor_id,
			blend_image,
			blend_view,
			blend_descriptor_id,
			history_images,
			history_views,
			history_descriptor_ids,
		});
	}

	fn create_history_targets(
		device: &dyn rhi::Device,
		alloc: &dyn rhi::Allocator,
		width: u32,
		height: u32,
		format: Format,
		sampler: &dyn rhi::Sampler2,
	) -> crate::HistoryTargetPair {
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
		if swapchain_color_format == Format::Undefined || self.swapchain_color_format == swapchain_color_format {
			return;
		}

		self.swapchain_color_format = swapchain_color_format;
		self.targets = None;
		self.has_history = false;

		let neighbor_vert = ShaderBuilder::new(ShaderStage::Vertex, SMAA_NEIGHBOR_VERT_SPV, "main")
			.build(pipemng)
			.expect("Failed to create SMAA neighbor vert shader");
		let neighbor_frag = ShaderBuilder::new(ShaderStage::Pixel, SMAA_NEIGHBOR_FRAG_SPV, "main")
			.build(pipemng)
			.expect("Failed to create SMAA neighbor frag shader");
		self.neighbor_pipeline =
			PipelineGraphicsBuilder::new(self.neighbor_layout.as_ref(), vec![neighbor_vert.as_ref(), neighbor_frag.as_ref()])
				.polygon_mode(rhi::PolygonMode::Fill)
				.topology(rhi::PrimitiveTopology::TriangleList)
				.color_targets(&[rhi::ColorTargetState::new(swapchain_color_format, BlendState::DISABLED)])
				.samples(rhi::MsaaSamples::Off)
				.build(pipemng)
				.expect("Failed to recreate SMAA neighbor pipeline");

		let neighbor_reproject_frag = ShaderBuilder::new(ShaderStage::Pixel, SMAA_NEIGHBOR_REPROJECT_FRAG_SPV, "main")
			.build(pipemng)
			.expect("Failed to create SMAA neighbor reproject frag shader");
		self.neighbor_reproject_pipeline = PipelineGraphicsBuilder::new(
			self.neighbor_reproject_layout.as_ref(),
			vec![neighbor_vert.as_ref(), neighbor_reproject_frag.as_ref()],
		)
		.polygon_mode(rhi::PolygonMode::Fill)
		.topology(rhi::PrimitiveTopology::TriangleList)
		.color_targets(&[rhi::ColorTargetState::new(swapchain_color_format, BlendState::DISABLED)])
		.samples(rhi::MsaaSamples::Off)
		.build(pipemng)
		.expect("Failed to recreate SMAA neighbor reproject pipeline");

		let resolve_vert = ShaderBuilder::new(ShaderStage::Vertex, SMAA_RESOLVE_VERT_SPV, "main")
			.build(pipemng)
			.expect("Failed to create SMAA resolve vert shader");
		let resolve_frag = ShaderBuilder::new(ShaderStage::Pixel, SMAA_RESOLVE_FRAG_SPV, "main")
			.build(pipemng)
			.expect("Failed to create SMAA resolve frag shader");
		self.resolve_pipeline = PipelineGraphicsBuilder::new(self.resolve_layout.as_ref(), vec![resolve_vert.as_ref(), resolve_frag.as_ref()])
			.polygon_mode(rhi::PolygonMode::Fill)
			.topology(rhi::PrimitiveTopology::TriangleList)
			.color_targets(&[rhi::ColorTargetState::new(swapchain_color_format, BlendState::DISABLED)])
			.samples(rhi::MsaaSamples::Off)
			.build(pipemng)
			.expect("Failed to recreate SMAA resolve pipeline");
	}
}
