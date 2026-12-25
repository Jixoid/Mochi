// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::time::Instant;

use mochi_display::Display;
use mochi_except::*;
use winit::application::ApplicationHandler;
use winit::event::{DeviceEvent, DeviceId, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::WindowId;

use crate::engine::{Engine, FrameBudget, StepOptions};


struct WindowedRunner {
	engine: Engine,
	display: Option<Display>,
	title: String,
	width: u32,
	height: u32,
	last_frame_time: Option<Instant>,
	fps_timer: Instant,
	real_fps_counter: u32,
	display_fps_counter: u32,
	last_real_fps: u32,
	last_display_fps: u32,
	test: TestHooks,
	/// Why the window could not open.
	start_error: Option<String>,
	#[cfg(feature = "dev_hooks")]
	recorder: Option<crate::capture::Recorder>,
	#[cfg(feature = "dev_hooks")]
	record_error: Option<String>,
	#[cfg(not(target_os = "android"))]
	gamepads: mochi_input::Gamepads,
}

/// Environment switches for automated runs, read only with the `dev_hooks` feature: `MOCHI_TEST_EXIT_FRAMES=<n>` exits after n frames;
/// `MOCHI_TEST_CAPTURE=<file.png>` steps the game with a fixed 1/60 s and saves frame n (default 60) instead of
/// presenting it; `MOCHI_TEST_AA=<mode>` forces that anti-aliasing mode (the `AntiAliasingMode` number) and ignores
/// the scripts' AA requests, so captures of one mode compare across runs; `MOCHI_TEST_FRAME_GEN=1` turns frame
/// generation on.
#[derive(Default)]
struct TestHooks {
	exit_frames: Option<u64>,
	capture: Option<std::path::PathBuf>,
	aa_mode: Option<mochi_rendering::AntiAliasingMode>,
	frame_gen: bool,
}

impl TestHooks {
	const FIXED_DT: f32 = 1.0 / 60.0;

	#[cfg(not(feature = "dev_hooks"))]
	fn from_env() -> Self {
		Self::default()
	}

	#[cfg(feature = "dev_hooks")]
	fn from_env() -> Self {
		let number = |key: &str| std::env::var(key).ok().and_then(|v| v.trim().parse::<i64>().ok());
		let capture = std::env::var_os("MOCHI_TEST_CAPTURE").map(std::path::PathBuf::from);
		let exit_frames = number("MOCHI_TEST_EXIT_FRAMES").map(|n| n.max(1) as u64).or(capture.as_ref().map(|_| 60));
		let aa_mode = number("MOCHI_TEST_AA").map(|n| mochi_rendering::AntiAliasingMode::from_i32(n as i32));
		let frame_gen = number("MOCHI_TEST_FRAME_GEN").is_some_and(|n| n != 0);
		Self { exit_frames, capture, aa_mode, frame_gen }
	}
}

impl WindowedRunner {
	fn new(engine: Engine) -> Self {
		let title = engine.config.window.title.clone();
		let width = engine.config.window.width;
		let height = engine.config.window.height;
		Self {
			engine,
			display: None,
			title,
			width,
			height,
			last_frame_time: None,
			fps_timer: Instant::now(),
			real_fps_counter: 0,
			display_fps_counter: 0,
			last_real_fps: 0,
			last_display_fps: 0,
			test: TestHooks::from_env(),
			start_error: None,
			#[cfg(feature = "dev_hooks")]
			recorder: None,
			#[cfg(feature = "dev_hooks")]
			record_error: None,
			#[cfg(not(target_os = "android"))]
			gamepads: mochi_input::Gamepads::new(),
		}
	}

	fn format_title(&self) -> String {
		if self.engine.packed {
			return self.title.clone();
		}
		if self.engine.rendering.frame_gen_enabled() {
			format!(
				"{} - [{}/{} FPS] Frame: {} (FG: ON) | AA: {}",
				self.title,
				self.last_real_fps,
				self.last_display_fps,
				self.engine.frame_count(),
				self.engine.rendering.aa_mode().name()
			)
		} else {
			format!(
				"{} - [{} FPS] Frame: {} | AA: {}",
				self.title,
				self.last_real_fps,
				self.engine.frame_count(),
				self.engine.rendering.aa_mode().name()
			)
		}
	}
}

impl ApplicationHandler for WindowedRunner {
	fn resumed(&mut self, event_loop: &ActiveEventLoop) {
		if self.display.is_none() {
			match Display::new(
				event_loop,
				self.engine.device.as_ref(),
				&self.title,
				self.width,
				self.height,
				self.engine.config.window.vsync,
			) {
				Ok(display) => {
					if let Some(target) = display.render_target(0) {
						self.engine.init_pipeline(
							target.color_formats().first().copied().unwrap_or(mochi_rhi::Format::Undefined),
							target.depth_format().unwrap_or(mochi_rhi::Format::Undefined),
							display.msaa_samples(),
						);
						self.engine.load_start_scene();
					}
					display.request_redraw();
					let win_size = display.window().inner_size();
					self.engine.input.set_viewport_size(win_size.width as f32, win_size.height as f32);
					self.engine.input.set_cursor_captured(false);
					self.engine.script.link_mut().status.cursor_captured = false;
					let mut display = display;
					let mode = self.test.aa_mode.unwrap_or(self.engine.config.rendering.anti_aliasing);
					if mode != mochi_rendering::AntiAliasingMode::Off {
						self.engine.rendering.set_aa_mode(&mut display, mode);
						let status = &mut self.engine.script.link_mut().status;
						(status.aa_mode, status.msaa) = (mode, mode.msaa_samples());
					}
					if self.test.frame_gen {
						self.engine.rendering.set_frame_generation(&mut display, true);
						self.engine.script.link_mut().status.frame_generation = true;
					}
					self.display = Some(display);
					mochi_log!("Display and Swapchain attached successfully");
				}
				Err(err) => {
					self.start_error = Some(format!("Failed to initialize display: {err}"));
					event_loop.exit();
				}
			}
		}
	}

	fn device_event(&mut self, _event_loop: &ActiveEventLoop, _device_id: DeviceId, event: DeviceEvent) {
		self.engine.input.handle_device_event(&event);
	}

	fn window_event(&mut self, event_loop: &ActiveEventLoop, _window_id: WindowId, event: WindowEvent) {
		self.engine.input.handle_window_event(&event);

		match event {
			WindowEvent::Focused(focused) => {
				if !focused && let Some(display) = &self.display {
					display.set_cursor_captured(false);
					self.engine.input.set_cursor_captured(false);
					self.engine.script.link_mut().status.cursor_captured = false;
				}
			}
			WindowEvent::CloseRequested => {
				mochi_log!("Window close requested, shutting down");
				event_loop.exit();
			}
			WindowEvent::Resized(physical_size) => {
				if let Some(display) = &mut self.display {
					display.resize(physical_size.width, physical_size.height);
					display.request_redraw();
				}
			}
			WindowEvent::RedrawRequested => {
				let frame_start = Instant::now();
				let now = frame_start;
				let mut dt = self.last_frame_time.map_or(0.016, |t| (now - t).as_secs_f32());
				self.last_frame_time = Some(now);
				#[cfg(feature = "dev_hooks")]
				let fixed_dt = self.recorder.as_ref().map(|r| r.dt()).or(self.test.capture.is_some().then_some(TestHooks::FIXED_DT));
				#[cfg(not(feature = "dev_hooks"))]
				let fixed_dt: Option<f32> = None;
				if let Some(fixed_dt) = fixed_dt {
					dt = fixed_dt;
					self.engine.set_clock(self.engine.frame_count() as f32 * dt);
				}
				let time = self.engine.elapsed_time();

				let is_fg_present = self.engine.rendering.is_frame_gen_present_phase();
				let mut title_dirty = false;

				if !is_fg_present {
					#[cfg(not(target_os = "android"))]
					self.gamepads.poll(&mut self.engine.input);

					if let Some(display) = &self.display {
						let sz = display.window().inner_size();
						self.engine.script.link_mut().status.screen_size = ((sz.width as f32).max(1.0), (sz.height as f32).max(1.0));
					}

					let outcome = self.engine.step_simulation(dt, StepOptions::all());

					if let Some(req_captured) = outcome.cursor_captured
						&& let Some(display) = &self.display
					{
						display.set_cursor_captured(req_captured);
						self.engine.input.set_cursor_captured(req_captured);
						self.engine.script.link_mut().status.cursor_captured = req_captured;
					}

					if outcome.exit_requested {
						event_loop.exit();
						return;
					}

					let (req_aa_mode, req_msaa) = if self.test.aa_mode.is_some() { (None, None) } else { (outcome.aa_mode, outcome.msaa) };
					if let Some(req_aa) = req_aa_mode {
						if let Some(display) = &mut self.display {
							self.engine.rendering.set_aa_mode(display, req_aa);
							let status = &mut self.engine.script.link_mut().status;
							(status.aa_mode, status.msaa) = (req_aa, req_aa.msaa_samples());
							title_dirty = true;
						}
					} else if let Some(req_msaa) = req_msaa
						&& let Some(display) = &mut self.display
					{
						self.engine.rendering.set_msaa(display, req_msaa);
						self.engine.script.link_mut().status.msaa = req_msaa;
						title_dirty = true;
					}

					if let Some(req_fg) = outcome.frame_gen
						&& let Some(display) = &mut self.display
					{
						self.engine.rendering.set_frame_generation(display, req_fg);
						self.engine.script.link_mut().status.frame_generation = req_fg;
						title_dirty = true;
					}
				}

				if !is_fg_present {
					self.real_fps_counter += 1;
				}
				self.display_fps_counter += 1;

				if title_dirty && let Some(display) = &self.display {
					display.window().set_title(&self.format_title());
				}

				#[cfg(feature = "dev_hooks")]
				if let (Some(recorder), Some(display)) = (&mut self.recorder, &self.display) {
					match recorder.frame(&mut self.engine, display) {
						Ok(true) => display.request_redraw(),
						Ok(false) => event_loop.exit(),
						Err(e) => {
							self.record_error = Some(e);
							event_loop.exit();
						}
					}
					self.engine.input.reset_frame();
					return;
				}

				if let Some(display) = &mut self.display {
					#[cfg(feature = "dev_hooks")]
					if let (Some(path), Some(limit)) = (&self.test.capture, self.test.exit_frames)
						&& self.engine.frame_count() + 1 >= limit
						&& !is_fg_present
					{
						match self.engine.capture_frame(display, path, time, dt) {
							Ok(()) => mochi_log!("Captured frame {limit} to '{}'", path.display()),
							Err(e) => mochi_error!("{e}"),
						}
						event_loop.exit();
						return;
					}

					self.engine.render_to_display(display, time, dt, is_fg_present);

					if let Some(limit) = self.test.exit_frames
						&& self.engine.frame_count() >= limit
					{
						mochi_log!("Reached test frame limit ({limit}), exiting");
						event_loop.exit();
						return;
					}

					display.request_redraw();
				}

				self.engine.budget.total_ns += frame_start.elapsed().as_nanos() as u64;
				self.engine.budget.samples += 1;

				if self.fps_timer.elapsed().as_secs() >= 1 {
					self.last_real_fps = self.real_fps_counter;
					self.last_display_fps = self.display_fps_counter;
					self.real_fps_counter = 0;
					self.display_fps_counter = 0;
					self.fps_timer = Instant::now();
					if self.engine.profile_enabled {
						self.engine.budget.vram = self.engine.alloca.get_statistics();
						self.engine.budget.flush_and_log(self.last_real_fps);
					} else {
						self.engine.budget = FrameBudget::default();
					}
					if let Some(display) = &self.display {
						display.window().set_title(&self.format_title());
					}
				}

				if !is_fg_present {
					self.engine.input.reset_frame();
				}
			}
			_ => {}
		}
	}

	fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
		self.engine.shutdown();
	}
}

pub(crate) fn run_windowed(engine: Engine) -> Result<(), Box<dyn std::error::Error>> {
	let event_loop = EventLoop::new()?;
	event_loop.set_control_flow(ControlFlow::Poll);
	let mut runner = WindowedRunner::new(engine);
	event_loop.run_app(&mut runner)?;
	runner.start_error.map_or(Ok(()), |e| Err(e.into()))
}

#[cfg(feature = "dev_hooks")]
pub(crate) fn record(engine: Engine, options: crate::RecordOptions) -> Result<(), Box<dyn std::error::Error>> {
	let event_loop = EventLoop::new()?;
	event_loop.set_control_flow(ControlFlow::Poll);
	let mut runner = WindowedRunner::new(engine);
	runner.recorder = Some(crate::capture::Recorder::new(options));
	event_loop.run_app(&mut runner)?;
	if let Some(e) = runner.start_error {
		return Err(e.into());
	}
	if let Some(recorder) = &mut runner.recorder {
		recorder.finish()?;
	}
	runner.record_error.map_or(Ok(()), |e| Err(e.into()))
}

#[cfg(target_os = "android")]
pub(crate) fn run_android(
	engine: Engine,
	android_app: winit::platform::android::activity::AndroidApp,
) -> Result<(), Box<dyn std::error::Error>> {
	use winit::platform::android::EventLoopBuilderExtAndroid;
	let event_loop = EventLoop::builder().with_android_app(android_app).build()?;
	event_loop.set_control_flow(ControlFlow::Poll);
	let mut runner = WindowedRunner::new(engine);
	event_loop.run_app(&mut runner)?;
	runner.start_error.map_or(Ok(()), |e| Err(e.into()))
}
