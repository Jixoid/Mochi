// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::sync::Arc;
use mochi_rhi::{
	self as rhi, BlendState, Format, Image2Builder, PipelineGraphics, PipelineGraphicsBuilder, PipelineLayout, PipelineLayoutBuilder,
	PushConstantSlot, ShaderBuilder, ShaderStage, TransferTime, UploadImage2Builder, VT, View2Builder,
};
use mochi_except::*;


static SMAA_AREA_BYTES: &[u8] = include_bytes!("../../../res/textures/smaa_area.bin");
static SMAA_SEARCH_BYTES: &[u8] = include_bytes!("../../../res/textures/smaa_search.bin");

use crate::shaders::{
	SMAA_BLEND_FRAG, SMAA_BLEND_VERT, SMAA_EDGE_FRAG, SMAA_EDGE_VERT, SMAA_NEIGHBOR_FRAG,
	SMAA_NEIGHBOR_REPROJECT_FRAG, SMAA_NEIGHBOR_VERT, SMAA_RESOLVE_FRAG, SMAA_RESOLVE_VERT,
};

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

pub struct SmaaManager {
	// Precomputed lookup textures
	pub area_image: Box<dyn rhi::Image2>,
	pub area_view: Box<dyn rhi::View2>,
	pub area_descriptor_id: u32,

	pub search_image: Box<dyn rhi::Image2>,
	pub search_view: Box<dyn rhi::View2>,
	pub search_descriptor_id: u32,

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
}

impl SmaaManager {
	pub fn new(
		device: &dyn rhi::Device,
		alloc: &dyn rhi::Allocator,
		pipemng: &dyn rhi::PipelineManager,
		uploader: &dyn rhi::Uploader,
		swapchain_color_format: Format,
	) -> Self {
		// Upload precomputed AreaTex (160x560 R8G8_UNORM)
		let mut area_image = Image2Builder::new(AREATEX_WIDTH, AREATEX_HEIGHT, Format::V2Norm8U)
			.usage(rhi::ImageUsage::Sampled | rhi::ImageUsage::TransferDst)
			.build(alloc);
		UploadImage2Builder::new(area_image.as_mut(), SMAA_AREA_BYTES)
			.time(TransferTime::Now)
			.upload(uploader);
		let area_view = View2Builder::new(area_image.as_ref(), Format::V2Norm8U).build(alloc);
		let area_descriptor_id = device.write_texture_descriptor(area_view.as_ref());

		// Upload precomputed SearchTex (64x16 R8_UNORM)
		let mut search_image = Image2Builder::new(SEARCHTEX_WIDTH, SEARCHTEX_HEIGHT, Format::Norm8U)
			.usage(rhi::ImageUsage::Sampled | rhi::ImageUsage::TransferDst)
			.build(alloc);
		UploadImage2Builder::new(search_image.as_mut(), SMAA_SEARCH_BYTES)
			.time(TransferTime::Now)
			.upload(uploader);
		let search_view = View2Builder::new(search_image.as_ref(), Format::Norm8U).build(alloc);
		let search_descriptor_id = device.write_texture_descriptor(search_view.as_ref());

		// Create Pass 1 Pipeline (Edge Detection)
		let edge_vert = ShaderBuilder::new(ShaderStage::Vertex, SMAA_EDGE_VERT.for_format(pipemng.shader_format()), "main")
			.build(pipemng)
			.expect("Failed to create SMAA edge vert shader");
		let edge_frag = ShaderBuilder::new(ShaderStage::Pixel, SMAA_EDGE_FRAG.for_format(pipemng.shader_format()), "main")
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
		let blend_vert = ShaderBuilder::new(ShaderStage::Vertex, SMAA_BLEND_VERT.for_format(pipemng.shader_format()), "main")
			.build(pipemng)
			.expect("Failed to create SMAA blend vert shader");
		let blend_frag = ShaderBuilder::new(ShaderStage::Pixel, SMAA_BLEND_FRAG.for_format(pipemng.shader_format()), "main")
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
		let neighbor_vert = ShaderBuilder::new(ShaderStage::Vertex, SMAA_NEIGHBOR_VERT.for_format(pipemng.shader_format()), "main")
			.build(pipemng)
			.expect("Failed to create SMAA neighbor vert shader");
		let neighbor_frag = ShaderBuilder::new(ShaderStage::Pixel, SMAA_NEIGHBOR_FRAG.for_format(pipemng.shader_format()), "main")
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
		let neighbor_reproject_frag = ShaderBuilder::new(ShaderStage::Pixel, SMAA_NEIGHBOR_REPROJECT_FRAG.for_format(pipemng.shader_format()), "main")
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
		let resolve_vert = ShaderBuilder::new(ShaderStage::Vertex, SMAA_RESOLVE_VERT.for_format(pipemng.shader_format()), "main")
			.build(pipemng)
			.expect("Failed to create SMAA resolve vert shader");
		let resolve_frag = ShaderBuilder::new(ShaderStage::Pixel, SMAA_RESOLVE_FRAG.for_format(pipemng.shader_format()), "main")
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
		}
	}

	pub fn update_swapchain_format(&mut self, pipemng: &dyn rhi::PipelineManager, swapchain_color_format: Format) {
		if swapchain_color_format == Format::Undefined || self.swapchain_color_format == swapchain_color_format {
			return;
		}

		self.swapchain_color_format = swapchain_color_format;

		let neighbor_vert = ShaderBuilder::new(ShaderStage::Vertex, SMAA_NEIGHBOR_VERT.for_format(pipemng.shader_format()), "main")
			.build(pipemng)
			.expect("Failed to create SMAA neighbor vert shader");
		let neighbor_frag = ShaderBuilder::new(ShaderStage::Pixel, SMAA_NEIGHBOR_FRAG.for_format(pipemng.shader_format()), "main")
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

		let neighbor_reproject_frag = ShaderBuilder::new(ShaderStage::Pixel, SMAA_NEIGHBOR_REPROJECT_FRAG.for_format(pipemng.shader_format()), "main")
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

		let resolve_vert = ShaderBuilder::new(ShaderStage::Vertex, SMAA_RESOLVE_VERT.for_format(pipemng.shader_format()), "main")
			.build(pipemng)
			.expect("Failed to create SMAA resolve vert shader");
		let resolve_frag = ShaderBuilder::new(ShaderStage::Pixel, SMAA_RESOLVE_FRAG.for_format(pipemng.shader_format()), "main")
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
