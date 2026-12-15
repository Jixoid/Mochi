// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use mochi_rhi::{self as rhi, Image2Builder, ImageUsage, View2Builder};


// Fields ordered so child views drop before their backing images.
pub struct ExportableSurface {
	depth_view: Box<dyn rhi::View2>,
	depth_image: Box<dyn rhi::Image2>,
	export_image: Box<dyn rhi::ExportableTarget>,
	width: u32,
	height: u32,
	color_format: rhi::Format,
	depth_format: rhi::Format,
}

impl ExportableSurface {
	pub fn new(
		device: &dyn rhi::Device,
		alloc: &dyn rhi::Allocator,
		width: u32,
		height: u32,
		color_format: rhi::Format,
		depth_format: rhi::Format,
	) -> Result<(Self, rhi::ExternalMemoryHandle, u64), String> {
		let export_image = device
			.create_exportable_target(width, height, color_format)
			.map_err(|e| format!("{e}"))?;

		let depth_image = Image2Builder::new(width, height, depth_format)
			.usage(ImageUsage::DepthStencilAttachment | ImageUsage::Sampled)
			.build(alloc);
		let depth_view = View2Builder::new(depth_image.as_ref(), depth_format).build(alloc);

		let handle = export_image.export_handle().map_err(|e| format!("{e}"))?;
		let alloc_size = export_image.allocation_size();

		let surface = Self {
			depth_view,
			depth_image,
			export_image,
			width,
			height,
			color_format,
			depth_format,
		};

		Ok((surface, handle, alloc_size))
	}

	pub fn as_render_target(&self) -> Result<Box<dyn rhi::RenderTarget>, String> {
		self.export_image
			.as_render_target(self.depth_image.as_ref(), self.depth_view.as_ref(), self.depth_format)
			.map_err(|e| format!("{e}"))
	}

	pub fn width(&self) -> u32 {
		self.width
	}

	pub fn height(&self) -> u32 {
		self.height
	}

	pub fn color_format(&self) -> rhi::Format {
		self.color_format
	}

	pub fn depth_format(&self) -> rhi::Format {
		self.depth_format
	}
}
