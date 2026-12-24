// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın



use std::path::Path;
use std::sync::Arc;

use mochi_display::Display;
use mochi_rhi::{
	self as rhi, AllocationCreate, AllocationLocation, BufferBuilder, BufferUsage, ColorAttachmentBuilder, Command, DepthAttachmentBuilder,
	Format, Image2, Image2Builder, ImageUsage, LoadOp, MsaaSamples, RenderSurface, RenderTarget, RenderTargetBuilder, StoreOp, View2,
	View2Builder,
};

use crate::Engine;


/// A stand-in for the window's swapchain: one ordinary color + depth target with the swapchain's formats, read back
/// after the frame. The frame is recorded exactly as for the window; only presentation differs.
struct CaptureSurface {
	gpu: Arc<rhi::GpuContext>,
	width: u32,
	height: u32,
	format: Format,
	color: Box<dyn Image2>,
	_color_view: Box<dyn View2>,
	_depth: Box<dyn Image2>,
	_depth_view: Box<dyn View2>,
	target: Box<dyn RenderTarget>,
	pixels: Option<Result<Vec<u8>, String>>,
}

impl CaptureSurface {
	fn new(gpu: Arc<rhi::GpuContext>, width: u32, height: u32, format: Format, depth_format: Format) -> Self {
		let alloc = gpu.allocator.as_ref();
		let color = Image2Builder::new(width, height, format)
			.usage(ImageUsage::ColorAttachment | ImageUsage::Sampled | ImageUsage::TransferSrc)
			.build(alloc);
		let color_view = View2Builder::new(color.as_ref(), format).build(alloc);
		let depth = Image2Builder::new(width, height, depth_format).usage(ImageUsage::DepthStencilAttachment).build(alloc);
		let depth_view = View2Builder::new(depth.as_ref(), depth_format).build(alloc);
		let target = RenderTargetBuilder::new(width, height)
			.colors(&[ColorAttachmentBuilder::new(color.as_ref(), color_view.as_ref(), format)
				.load_op(LoadOp::Clear)
				.store_op(StoreOp::Store)
				.build()])
			.depth(
				DepthAttachmentBuilder::new(depth.as_ref(), depth_view.as_ref(), depth_format)
					.load_op(LoadOp::Clear)
					.store_op(StoreOp::DontCare)
					.build(),
			)
			.build(gpu.device.as_ref());
		Self {
			gpu,
			width,
			height,
			format,
			color,
			_color_view: color_view,
			_depth: depth,
			_depth_view: depth_view,
			target,
			pixels: None,
		}
	}

	/// Tightly packed RGBA8 rows of the presented frame.
	fn read_back(&self) -> Result<Vec<u8>, String> {
		let row_pitch = (self.width * 4).div_ceil(256) * 256;
		let size = u64::from(row_pitch) * u64::from(self.height);
		let mut buffer = BufferBuilder::new(size)
			.usage(BufferUsage::TransferDst)
			.create(AllocationCreate::Mapped | AllocationCreate::HostRandomAccess)
			.location(AllocationLocation::PreferHost)
			.build(self.gpu.allocator.as_ref());
		let mut cmd = self.gpu.command_manager.allocate_graphics_command().map_err(|e| format!("capture: {e}"))?;
		cmd.begin();
		cmd.copy_image_to_buffer(self.color.as_ref(), buffer.as_ref(), row_pitch);
		cmd.end();
		self.gpu.command_manager.submit_sync(cmd.as_ref());

		let mapped = buffer.mapped().map_err(|e| format!("capture: could not map the readback buffer: {e}"))?;
		let bgra = matches!(self.format, Format::BGRA8Unorm | Format::BGRA8Srgb);
		let mut pixels = Vec::with_capacity((self.width * self.height * 4) as usize);
		for row in mapped.chunks(row_pitch as usize).take(self.height as usize) {
			for px in row[..(self.width * 4) as usize].as_chunks::<4>().0 {
				if bgra {
					pixels.extend_from_slice(&[px[2], px[1], px[0], 255]);
				} else {
					pixels.extend_from_slice(&[px[0], px[1], px[2], 255]);
				}
			}
		}
		Ok(pixels)
	}
}

impl RenderSurface for CaptureSurface {
	fn width(&self) -> u32 {
		self.width
	}

	fn height(&self) -> u32 {
		self.height
	}

	fn vsync(&self) -> bool {
		true
	}

	fn msaa_samples(&self) -> MsaaSamples {
		MsaaSamples::Off
	}

	fn set_msaa(&mut self, _samples: MsaaSamples) {}

	fn render_target(&self, index: u32) -> Option<&dyn RenderTarget> {
		(index == 0).then_some(self.target.as_ref())
	}

	fn acquire_next_image(&mut self) -> u32 {
		0
	}

	fn present(&mut self, cmd: &dyn Command, _image_index: u32) {
		self.gpu.command_manager.submit_sync(cmd);
		self.pixels = Some(self.read_back());
	}
}

impl Engine {
	/// Renders the next frame as it would go to `display`, but into an image that is saved as a PNG at `path`.
	/// For golden-image tests (`MOCHI_TEST_CAPTURE`): the window is not presented to.
	pub fn capture_frame(&mut self, display: &Display, path: &Path, time: f32, dt: f32) -> Result<(), String> {
		let swapchain = display.render_target(0).ok_or("capture: the display has no swapchain image")?;
		let format = swapchain.color_formats().first().copied().unwrap_or(Format::BGRA8Unorm);
		let depth_format = swapchain.depth_format().unwrap_or(Format::Depth32f);
		let mut surface = CaptureSurface::new(Arc::clone(self.rendering.gpu()), display.width(), display.height(), format, depth_format);

		// A swapchain waits for the frame whose command buffer comes next; this surface has nothing to wait on.
		self.device.wait_idle();
		self.prepare_render();
		self.rendering.render(&mut surface, &self.scene, time, dt);
		self.device.wait_idle();

		let pixels = surface.pixels.take().ok_or("capture: the frame was not presented")??;
		image::save_buffer(path, &pixels, surface.width, surface.height, image::ExtendedColorType::Rgba8)
			.map_err(|e| format!("capture: could not write '{}': {e}", path.display()))
	}
}
