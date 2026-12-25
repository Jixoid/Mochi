// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::sync::Arc;
use winit::raw_window_handle::{HasDisplayHandle, HasWindowHandle};
use winit::dpi::PhysicalSize;
use winit::event_loop::ActiveEventLoop;
use winit::window::{CursorGrabMode, Window, WindowAttributes};

use mochi_rhi::{self as rhi, Command, Device, RenderTarget, RhiResult, Surface, Swapchain};
use mochi_except::*;


/// Shows an error in a message box of the system and waits until it is closed. Android has none, there it is only logged.
pub fn show_error(title: &str, text: &str) {
	mochi_error!("{title}: {text}");
	#[cfg(not(target_os = "android"))]
	rfd::MessageDialog::new()
		.set_level(rfd::MessageLevel::Error)
		.set_title(title)
		.set_description(text)
		.show();
}


pub struct Display {
	swapchain: Box<dyn Swapchain>,
	surface: Box<dyn Surface>,
	window: Arc<Window>,
	width: u32,
	height: u32,
	cursor_captured: std::sync::atomic::AtomicBool,
}

impl Display {
	pub fn new(event_loop: &ActiveEventLoop, device: &dyn Device, title: &str, width: u32, height: u32, vsync: bool) -> Result<Self, String> {
		let attributes = WindowAttributes::default()
			.with_title(title)
			.with_inner_size(PhysicalSize::new(width, height));

		let window = Arc::new(
			event_loop
				.create_window(attributes)
				.map_err(|e| format!("Failed to create window: {e}"))?,
		);

		let actual_size = window.inner_size();
		let width = if actual_size.width > 0 { actual_size.width } else { width };
		let height = if actual_size.height > 0 { actual_size.height } else { height };

		let win_handle = window.window_handle().map_err(|e| format!("Failed to get window handle: {e}"))?;
		let disp_handle = window.display_handle().map_err(|e| format!("Failed to get display handle: {e}"))?;

		let surface = device
			.create_surface(win_handle, disp_handle)
			.map_err(|e| format!("Failed to create surface: {e}"))?;
		let swapchain = device
			.create_swapchain(surface.as_ref(), width, height, vsync)
			.map_err(|e| format!("Failed to create swapchain: {e}"))?;

		mochi_log!(
			"Native window created ({}x{}) with swapchain ({} images)",
			width,
			height,
			swapchain.image_count()
		);

		let display = Self {
			swapchain,
			surface,
			window,
			width,
			height,
			cursor_captured: std::sync::atomic::AtomicBool::new(false),
		};

		Ok(display)
	}

	pub fn is_cursor_captured(&self) -> bool {
		self.cursor_captured.load(std::sync::atomic::Ordering::Relaxed)
	}

	pub fn set_cursor_captured(&self, captured: bool) {
		if captured {
			let res = self
				.window
				.set_cursor_grab(CursorGrabMode::Locked)
				.or_else(|_| self.window.set_cursor_grab(CursorGrabMode::Confined));
			if let Err(e) = res {
				mochi_warn!("Could not grab cursor: {e}");
			}
			self.window.set_cursor_visible(false);
		} else {
			let _ = self.window.set_cursor_grab(CursorGrabMode::None);
			self.window.set_cursor_visible(true);
		}
		self.cursor_captured.store(captured, std::sync::atomic::Ordering::Relaxed);
	}


	pub fn resize(&mut self, width: u32, height: u32) {
		if width == 0 || height == 0 {
			return;
		}

		self.width = width;
		self.height = height;
		self.swapchain.resize(width, height);
	}

	pub fn acquire_next_image(&mut self) -> u32 {
		self.swapchain.acquire_next_image()
	}

	pub fn try_acquire_next_image(&mut self) -> RhiResult<u32> {
		self.swapchain.try_acquire_next_image()
	}

	pub fn present(&mut self, cmd: &dyn Command, image_index: u32) {
		self.swapchain.present(cmd, image_index);
	}

	pub fn try_present(&mut self, cmd: &dyn Command, image_index: u32) -> RhiResult<()> {
		self.swapchain.try_present(cmd, image_index)
	}

	pub fn render_target(&self, index: u32) -> Option<&dyn RenderTarget> {
		self.swapchain.render_target(index)
	}

	pub fn set_msaa(&mut self, samples: rhi::MsaaSamples) {
		self.swapchain.set_msaa(samples);
	}

	pub fn msaa_samples(&self) -> rhi::MsaaSamples {
		self.swapchain.msaa_samples()
	}

	pub fn vsync(&self) -> bool {
		self.swapchain.vsync()
	}

	pub fn request_redraw(&self) {
		self.window.request_redraw();
	}

	pub fn window(&self) -> &Window {
		&self.window
	}


	pub fn width(&self) -> u32 {
		self.width
	}

	pub fn height(&self) -> u32 {
		self.height
	}

	pub fn swapchain(&self) -> &dyn Swapchain {
		self.swapchain.as_ref()
	}

	pub fn surface(&self) -> &dyn Surface {
		self.surface.as_ref()
	}
}

impl rhi::RenderSurface for Display {
	fn width(&self) -> u32 {
		Display::width(self)
	}

	fn height(&self) -> u32 {
		Display::height(self)
	}

	fn vsync(&self) -> bool {
		Display::vsync(self)
	}

	fn msaa_samples(&self) -> rhi::MsaaSamples {
		Display::msaa_samples(self)
	}

	fn set_msaa(&mut self, samples: rhi::MsaaSamples) {
		Display::set_msaa(self, samples);
	}

	fn render_target(&self, index: u32) -> Option<&dyn RenderTarget> {
		Display::render_target(self, index)
	}

	fn acquire_next_image(&mut self) -> u32 {
		Display::acquire_next_image(self)
	}

	fn present(&mut self, cmd: &dyn Command, image_index: u32) {
		Display::present(self, cmd, image_index);
	}
}
