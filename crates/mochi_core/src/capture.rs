// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın



use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, Command as Process, Stdio};
use std::sync::Arc;

use mochi_display::Display;
use mochi_rhi::{
	self as rhi, AllocationCreate, AllocationLocation, BufferBuilder, BufferUsage, ColorAttachmentBuilder, Command, DepthAttachmentBuilder,
	Format, Image2, Image2Builder, ImageUsage, LoadOp, MsaaSamples, RenderSurface, RenderTarget, RenderTargetBuilder, StoreOp, View2,
	View2Builder,
};

use crate::Engine;


/// What [`Engine::record`] writes.
#[derive(Clone, Debug)]
pub struct RecordOptions {
	/// A video (`film.mp4`, written by `ffmpeg`), or a folder that gets a PNG for each frame.
	pub output: PathBuf,
	/// Seconds of the game to skip.
	pub from: f32,
	pub seconds: f32,
	pub fps: u32,
}

/// Steps the game with the time of one video frame and writes each frame, however long it takes to draw.
pub(crate) struct Recorder {
	options: RecordOptions,
	surface: Option<CaptureSurface>,
	video: Option<Child>,
	frame: u64,
}

impl Recorder {
	pub(crate) fn new(options: RecordOptions) -> Self {
		Self { options, surface: None, video: None, frame: 0 }
	}

	pub(crate) fn dt(&self) -> f32 {
		1.0 / self.options.fps.max(1) as f32
	}

	/// Draws the frame that was stepped to and writes it. False after the last one.
	pub(crate) fn frame(&mut self, engine: &mut Engine, display: &Display) -> Result<bool, String> {
		let first = (self.options.from * self.options.fps as f32).round() as u64;
		let count = ((self.options.seconds * self.options.fps as f32).round() as u64).max(1);
		if self.surface.is_none() {
			self.surface = Some(CaptureSurface::for_display(engine, display)?);
		}
		let dt = self.dt();
		let surface = self.surface.as_mut().ok_or("record: no image to draw into")?;
		let pixels = engine.draw_into(surface, self.frame as f32 * dt, dt)?;
		if self.frame >= first {
			let (width, height) = (surface.width, surface.height);
			self.write(self.frame - first, &pixels, width, height)?;
		}
		self.frame += 1;
		Ok(self.frame < first + count)
	}

	fn write(&mut self, index: u64, pixels: &[u8], width: u32, height: u32) -> Result<(), String> {
		let output = &self.options.output;
		if output.extension().is_none() {
			std::fs::create_dir_all(output).map_err(|e| format!("record: could not create '{}': {e}", output.display()))?;
			return save_png(&output.join(format!("frame_{:05}.png", index + 1)), pixels, width, height);
		}
		if self.video.is_none() {
			let child = Process::new("ffmpeg")
				.args(["-y", "-loglevel", "error", "-f", "rawvideo", "-pix_fmt", "rgba", "-s", &format!("{width}x{height}")])
				.args(["-r", &self.options.fps.to_string(), "-i", "-", "-pix_fmt", "yuv420p"])
				.arg(output)
				.stdin(Stdio::piped())
				.spawn()
				.map_err(|e| format!("record: could not start ffmpeg, which writes videos: {e}"))?;
			self.video = Some(child);
		}
		let stdin = self.video.as_mut().and_then(|v| v.stdin.as_mut()).ok_or("record: ffmpeg takes no input")?;
		stdin.write_all(pixels).map_err(|e| format!("record: ffmpeg stopped: {e}"))
	}

	/// Ends the video file.
	pub(crate) fn finish(&mut self) -> Result<(), String> {
		let Some(mut child) = self.video.take() else { return Ok(()) };
		drop(child.stdin.take());
		match child.wait() {
			Ok(status) if status.success() => Ok(()),
			Ok(status) => Err(format!("record: ffmpeg failed ({status})")),
			Err(e) => Err(format!("record: {e}")),
		}
	}
}

fn save_png(path: &Path, pixels: &[u8], width: u32, height: u32) -> Result<(), String> {
	image::save_buffer(path, pixels, width, height, image::ExtendedColorType::Rgba8)
		.map_err(|e| format!("could not write '{}': {e}", path.display()))
}


/// What [`Engine::render_image`] draws into. Drop it before the engine.
pub struct ImageTarget(CaptureSurface);

/// A stand-in for the window's swapchain: one ordinary color + depth target with the swapchain's formats, read back
/// after the frame. The frame is recorded exactly as for the window; only presentation differs.
struct CaptureSurface {
	width: u32,
	height: u32,
	format: Format,
	color: Box<dyn Image2>,
	_color_view: Box<dyn View2>,
	_depth: Box<dyn Image2>,
	_depth_view: Box<dyn View2>,
	target: Box<dyn RenderTarget>,
	pixels: Option<Result<Vec<u8>, String>>,
	/// The last field, for the images are dropped before the device.
	gpu: Arc<rhi::GpuContext>,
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

	fn for_display(engine: &Engine, display: &Display) -> Result<Self, String> {
		let swapchain = display.render_target(0).ok_or("capture: the display has no swapchain image")?;
		let format = swapchain.color_formats().first().copied().unwrap_or(Format::BGRA8Unorm);
		let depth_format = swapchain.depth_format().unwrap_or(Format::Depth32f);
		Ok(Self::new(Arc::clone(engine.rendering.gpu()), display.width(), display.height(), format, depth_format))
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
		let mut surface = CaptureSurface::for_display(self, display)?;
		let pixels = self.draw_into(&mut surface, time, dt)?;
		save_png(path, &pixels, surface.width, surface.height)
	}

	/// An image of `width` x `height` pixels for [`render_image`](Self::render_image).
	pub fn image_target(&self, width: u32, height: u32) -> ImageTarget {
		let gpu = Arc::clone(self.rendering.gpu());
		ImageTarget(CaptureSurface::new(gpu, width.max(1), height.max(1), Format::V4Norm8U, Format::Depth32f))
	}

	/// Draws the scene as its camera sees it and returns the RGBA8 pixels, row by row. It waits for the GPU.
	pub fn render_image(&mut self, target: &mut ImageTarget, time: f32, dt: f32) -> Result<Vec<u8>, String> {
		self.draw_into(&mut target.0, time, dt)
	}

	fn draw_into(&mut self, surface: &mut CaptureSurface, time: f32, dt: f32) -> Result<Vec<u8>, String> {
		// A swapchain waits for the frame whose command buffer comes next; this surface has nothing to wait on.
		self.device.wait_idle();
		self.prepare_render();
		self.rendering.render(surface, &self.scene, time, dt);
		self.device.wait_idle();
		self.count_frame();
		surface.pixels.take().ok_or("capture: the frame was not presented")?
	}

	/// Runs the game without showing it and writes its frames, each one `1 / fps` seconds after the last.
	pub fn record(self, options: RecordOptions) -> Result<(), Box<dyn std::error::Error>> {
		crate::runner::record(self, options)
	}
}
