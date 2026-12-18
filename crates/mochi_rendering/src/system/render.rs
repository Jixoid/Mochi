// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use super::frame_graph::{FrameTargets, FrameView};
use super::*;


impl RenderingSystem {
	pub fn render(&mut self, display: &mut dyn rhi::RenderSurface, scene: &Scene, time: f32, delta_time: f32) {
		if self.frame_gen_enabled && self.frame_gen_phase == FrameGenPhase::PresentReal {
			self.present_real_frame(display);
			return;
		}

		let gpu = Arc::clone(&self.gpu);
		let phase_a_start = std::time::Instant::now();
		let acquire_start = std::time::Instant::now();
		let img_idx = display.acquire_next_image();
		self.cpu_wait.acquire_ns = acquire_start.elapsed().as_nanos() as u64;

		let (width, height) = (display.width(), display.height());
		let (cam_transform, camera) = crate::active_camera(scene.world()).map(|(_e, t, c)| (t, c)).unwrap_or_else(|| {
			(LocalTransform(mochi_math::Transform::from_translation(mochi_math::Vec3::new(0.0, 1.0, 3.0))), Camera::default())
		});
		let swapchain_format = display.render_target(img_idx).and_then(|t| t.color_formats().first().copied()).unwrap_or(Format::Undefined);
		let depth_format = display.render_target(0).and_then(|t| t.depth_format()).unwrap_or(Format::Depth32f);

		// Frame generation renders the real frame into its own image and presents a generated one first.
		let fg_target = if self.frame_gen_enabled
			&& let Some(fg) = &mut self.renderers.frame_gen_manager
		{
			fg.update_swapchain_format(gpu.pipeline_manager.as_ref(), swapchain_format);
			fg.ensure_targets(gpu.device.as_ref(), gpu.allocator.as_ref(), width, height);
			fg.targets.as_ref().map(|t| {
				RenderTargetBuilder::new(width, height)
					.colors(&[ColorAttachmentBuilder::new(
						t.color_images[self.fg_curr_idx].as_ref(),
						t.color_views[self.fg_curr_idx].as_ref(),
						fg.swapchain_color_format,
					)
					.load_op(LoadOp::Clear)
					.store_op(StoreOp::Store)
					.build()])
					.build(gpu.device.as_ref())
			})
		} else {
			None
		};

		let frame = match display.render_target(img_idx) {
			Some(swapchain) => {
				let targets = FrameTargets {
					color: fg_target.as_deref().unwrap_or(swapchain),
					present: fg_target.is_some().then_some(swapchain),
					width,
					height,
					depth_format,
				};
				self.record_frame(scene, &FrameView { transform: &cam_transform, camera: &camera }, &targets, time, delta_time)
			}
			None => {
				let frame = (self.frame_index % Self::MAX_FRAMES_IN_FLIGHT as u64) as usize;
				self.cmd_buffers[frame].begin();
				frame
			}
		};

		let cmd = &mut self.cmd_buffers[frame];
		cmd.end();
		let present_start = std::time::Instant::now();
		display.present(cmd.as_ref(), img_idx);
		self.cpu_wait.present_ns = present_start.elapsed().as_nanos() as u64;

		if fg_target.is_some()
			&& let Some(fg) = &mut self.renderers.frame_gen_manager
		{
			if fg.has_history {
				self.last_phase_a_time = Some(std::time::Instant::now());
				self.phase_a_duration = phase_a_start.elapsed();
				self.frame_gen_phase = FrameGenPhase::PresentReal;
			} else {
				fg.has_history = true;
				self.fg_prev_idx = self.fg_curr_idx;
				self.fg_curr_idx = 1 - self.fg_curr_idx;
			}
		}
	}

	/// Frame generation's second present: the real frame rendered last time.
	fn present_real_frame(&mut self, display: &mut dyn rhi::RenderSurface) {
		// Optional pacing when VSync is disabled: wait until half of the generating frame's duration has elapsed.
		if !display.vsync()
			&& let Some(last_time) = self.last_phase_a_time
		{
			let target_half = self.phase_a_duration / 2;
			let elapsed = last_time.elapsed();
			if elapsed < target_half {
				let wait_time = target_half - elapsed;
				if wait_time.as_micros() > 500 {
					std::thread::sleep(wait_time - std::time::Duration::from_micros(200));
				}
				while last_time.elapsed() < target_half {
					std::hint::spin_loop();
				}
			}
		}

		let frame = (self.frame_index as usize) % (Self::MAX_FRAMES_IN_FLIGHT as usize);
		let img_idx = display.acquire_next_image();
		let (width, height) = (display.width(), display.height());

		let cmd = &mut self.cmd_buffers[frame];
		cmd.begin();
		if let (Some(fg), Some(swapchain_target)) = (&self.renderers.frame_gen_manager, display.render_target(img_idx))
			&& let Some(fg_targets) = &fg.targets
		{
			let target_no_depth = swapchain_target.without_depth().clear_color([0.0, 0.0, 0.0, 1.0]);
			cmd.record_graphics(target_no_depth.as_ref(), |pass| {
				pass.set_viewport_and_scissor(width, height);
				pass.bind_pipeline(fg.blit_pipeline.as_ref());
				let pc = FullscreenBlitPushConstants { texture_id: fg_targets.color_descriptor_ids[self.fg_curr_idx], _pad0: 0, _pad1: 0, _pad2: 0 };
				pass.push_constant(rhi::ShaderStage::Pixel, 0, &pc);
				pass.draw(3, 1, 0, 0);
			});
		}
		cmd.end();
		display.present(cmd.as_ref(), img_idx);

		self.frame_gen_phase = FrameGenPhase::Generate;
		self.fg_prev_idx = self.fg_curr_idx;
		self.fg_curr_idx = 1 - self.fg_curr_idx;
	}

	/// Renders `scene` from the given camera into `target` (the Studio viewport) and waits for the GPU.
	#[allow(clippy::too_many_arguments)]
	pub fn render_to_target(
		&mut self,
		target: &dyn rhi::RenderTarget,
		width: u32,
		height: u32,
		scene: &Scene,
		cam_transform: &LocalTransform,
		camera: &Camera,
		time: f32,
		delta_time: f32,
	) {
		let targets = FrameTargets { color: target, present: None, width, height, depth_format: target.depth_format().unwrap_or(Format::Depth32f) };
		let frame = self.record_frame(scene, &FrameView { transform: cam_transform, camera }, &targets, time, delta_time);
		let cmd = &mut self.cmd_buffers[frame];
		cmd.end();
		self.gpu.command_manager.submit_sync(cmd.as_ref());
		self.gpu_profiler.collect(frame);
	}
}
