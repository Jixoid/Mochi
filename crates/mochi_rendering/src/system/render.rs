// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use super::*;


impl RenderingSystem {
	pub fn render(&mut self, display: &mut dyn rhi::RenderSurface, scene: &Scene, time: f32, delta_time: f32) {
		let gpu = Arc::clone(&self.gpu);
		let device = gpu.device.as_ref();
		let alloc = gpu.allocator.as_ref();
		let pipemng = gpu.pipeline_manager.as_ref();
		let uploader = gpu.uploader.as_ref();
		if self.frame_gen_enabled && self.frame_gen_phase == FrameGenPhase::PresentReal {
			// Optional pacing when VSync is disabled: wait until half of Phase A's duration has elapsed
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
			let width = display.width();
			let height = display.height();

			let cmd = &mut self.cmd_buffers[frame];
			cmd.begin();

			if let (Some(fg), Some(swapchain_target)) = (&self.frame_gen_manager, display.render_target(img_idx))
				&& let Some(fg_targets) = &fg.targets
			{
				let target_no_depth = swapchain_target.without_depth().clear_color([0.0, 0.0, 0.0, 1.0]);
				cmd.record_graphics(target_no_depth.as_ref(), |pass| {
					pass.set_viewport_and_scissor(width, height);
					pass.bind_pipeline(fg.blit_pipeline.as_ref());

					let pc = FullscreenBlitPushConstants {
						texture_id: fg_targets.color_descriptor_ids[self.fg_curr_idx],
						_pad0: 0,
						_pad1: 0,
						_pad2: 0,
					};
					pass.push_constant(rhi::ShaderStage::Pixel, 0, &pc);
					pass.draw(3, 1, 0, 0);
				});
			}

			cmd.end();
			display.present(cmd.as_ref(), img_idx);

			// Transition back to Generate phase for next frame
			self.frame_gen_phase = FrameGenPhase::Generate;
			self.fg_prev_idx = self.fg_curr_idx;
			self.fg_curr_idx = 1 - self.fg_curr_idx;
			return;
		}

		let phase_a_start = std::time::Instant::now();

		let frame = (self.frame_index as usize) % (Self::MAX_FRAMES_IN_FLIGHT as usize);
		let acquire_start = std::time::Instant::now();
		let img_idx = display.acquire_next_image();
		self.cpu_wait.acquire_ns = acquire_start.elapsed().as_nanos() as u64;

		let width = display.width();
		let height = display.height();
		let aspect = if height > 0 { width as f32 / height as f32 } else { 1.0 };
		let (render_w, render_h) = self.aa_mode.render_extent(width, height);
		let target_w = render_w;
		let target_h = render_h;
		let fg_curr_idx = self.fg_curr_idx;
		let fg_prev_idx = self.fg_prev_idx;

		let (cam_transform, camera) = scene.active_camera().map(|(_e, t, c)| (t, c)).unwrap_or_else(|| {
			let default_t = TransformComponent(mochi_math::Transform::from_translation(mochi_math::Vec3::new(0.0, 1.0, 3.0)));
			(default_t, CameraComponent::default())
		});

		let clear_color = camera.clear_color;

		let mut cascade_view_proj = [[[mochi_math::Mat4x4::IDENTITY.to_array(); 4]; MAX_DIRECTIONAL_LIGHTS]; 1][0];
		let mut cascade_shadow_ids = [[0u32; 4]; MAX_DIRECTIONAL_LIGHTS];
		let cascade_split_depths = [2.5, 8.0, 24.0, 80.0];
		let mut spot_shadow_view_proj = [[mochi_math::Mat4x4::IDENTITY.to_array(); MAX_SHADOW_CASTING_SPOT_LIGHTS]; 1][0];
		let mut spot_shadow_ids = [0u32; MAX_SHADOW_CASTING_SPOT_LIGHTS];
		let mut point_shadow_view_proj = [[mochi_math::Mat4x4::IDENTITY.to_array(); 6]; MAX_SHADOW_CASTING_POINT_LIGHTS];
		let mut point_shadow_ids = [[0u32; 6]; MAX_SHADOW_CASTING_POINT_LIGHTS];

		if let Some(sm) = &mut self.shadow_manager {
			for (light_idx, (_e, (t, light))) in scene
				.world()
				.query::<(&TransformComponent, &DirectionalLightComponent)>()
				.iter()
				.take(MAX_DIRECTIONAL_LIGHTS)
				.enumerate()
			{
				if light.cast_shadows {
					let dir = t.rotation * light.direction;
					sm.ensure_cascade_set(device, alloc, light_idx).ok();
					sm.update_cascades(light_idx, &camera, &cam_transform, aspect, dir);
					cascade_view_proj[light_idx] = sm.cascade_view_proj(light_idx);
					cascade_shadow_ids[light_idx] = sm.cascade_shadow_ids(light_idx);
				}
			}

			let mut spot_slot = 0;
			for (_e, (t, g, light)) in scene
				.world()
				.query::<(&TransformComponent, Option<&GlobalTransformComponent>, &SpotLightComponent)>()
				.iter()
			{
				if light.cast_shadows && spot_slot < MAX_SHADOW_CASTING_SPOT_LIGHTS {
					let (pos, dir) = crate::frame::light_pose(t, g);
					sm.ensure_spot_shadow_set(device, alloc, spot_slot).ok();
					sm.update_spot_shadow(spot_slot, pos, dir, light.outer_cone_angle_deg, light.radius);
					spot_shadow_view_proj[spot_slot] = sm.spot_shadow_view_proj(spot_slot);
					spot_shadow_ids[spot_slot] = sm.spot_shadow_id(spot_slot);
					spot_slot += 1;
				}
			}
			sm.active_spot_count = spot_slot;

			let mut pt_slot = 0;
			for (_e, (t, g, light)) in scene
				.world()
				.query::<(&TransformComponent, Option<&GlobalTransformComponent>, &PointLightComponent)>()
				.iter()
			{
				if light.cast_shadows && pt_slot < MAX_SHADOW_CASTING_POINT_LIGHTS {
					let (pos, _) = crate::frame::light_pose(t, g);
					sm.ensure_point_shadow_set(device, alloc, pt_slot).ok();
					sm.update_point_shadow(pt_slot, pos, light.radius);
					point_shadow_view_proj[pt_slot] = sm.point_shadow_view_projs(pt_slot);
					point_shadow_ids[pt_slot] = sm.point_shadow_ids(pt_slot);
					pt_slot += 1;
				}
			}
			sm.active_point_count = pt_slot;
		}

		let (grid_addr, pt_index_addr, spot_index_addr) = if let Some(cm) = &self.cluster_manager {
			(
				cm.grid_address(frame),
				cm.point_index_list_address(frame),
				cm.spot_index_list_address(frame),
			)
		} else {
			(0, 0, 0)
		};

		self.frame_index += 1;
		let jitter = if self.aa_mode.needs_camera_jitter() {
			crate::aa::get_subpixel_jitter(self.aa_mode, self.frame_index)
		} else {
			(0.0, 0.0)
		};

		let mip_bias = if self.aa_mode.is_fsr() && render_w < width {
			// AMD FSR recommendation: log2(render_width / display_width)
			(render_w as f32 / width as f32).log2()
		} else {
			0.0
		};

		let pp_settings = scene.post_process().clone();
		let sky_settings = scene.sky().clone();
		let (ibl_ids, ibl_params) = self
			.environment
			.as_ref()
			.map(|env| env.ibl_gpu_data(&sky_settings))
			.unwrap_or(([0; 4], [0.0; 4]));

		let ssao_data = if pp_settings.ssao_enabled
			&& pp_settings.ssao_intensity > 0.0
			&& let Some(ssao) = &mut self.ssao
		{
			let (ao_tex_id, depth_tex_id) = ssao.ensure_targets(device, alloc, target_w, target_h, frame);
			[ao_tex_id, 1, depth_tex_id, 0]
		} else {
			[0; 4]
		};

		// Update frame scene buffer (Camera + Dynamic Lights + Shadows + MipBias + IBL + SSAO)
		let (curr_vp, curr_jitter) = self.frame_buffers[frame].update(
			alloc,
			uploader,
			scene,
			&cam_transform,
			&camera,
			aspect,
			time,
			delta_time,
			grid_addr,
			pt_index_addr,
			spot_index_addr,
			target_w,
			target_h,
			cascade_view_proj,
			cascade_split_depths,
			cascade_shadow_ids,
			spot_shadow_view_proj,
			spot_shadow_ids,
			point_shadow_view_proj,
			point_shadow_ids,
			jitter,
			mip_bias,
			self.prev_view_proj,
			self.prev_jitter,
			ibl_ids,
			ibl_params,
			ssao_data,
		);
		self.prev_view_proj = Some(curr_vp);
		self.prev_jitter = curr_jitter;

		// Update GPU buffers for active skeletons
		for (_entity, skeleton) in scene.world().query::<&mut SkeletonComponent>().iter() {
			skeleton.update_gpu(alloc, uploader, frame);
		}

		let camera_frustum = crate::queue::Frustum::from_view_proj(&curr_vp);

		// Extract packets for ShadowCaster pass (uncullable by camera frustum so off-screen casters still cast shadows)
		self.shadow_queue.extract_from_scene(
			scene,
			PassKind::ShadowCaster,
			cam_transform.translation,
			None,
			&mut self.material_storage,
		);

		// Extract packets and sort for ForwardLit pass (with camera frustum culling)
		self.render_queue.extract_from_scene(
			scene,
			PassKind::ForwardLit,
			cam_transform.translation,
			Some(&camera_frustum),
			&mut self.material_storage,
		);

		// Update material storage GPU buffer
		self.material_storage.update_gpu(alloc, uploader);
		if let Some(sm) = &self.shadow_manager {
			for view_proj in sm.shadow_view_projs() {
				self.shadow_queue.add_culled_view(&view_proj);
			}
		}
		self.shadow_queue.upload_instances(alloc, uploader, frame);
		self.render_queue.upload_instances(alloc, uploader, frame);

		let swapchain_format = display
			.render_target(img_idx)
			.and_then(|t| t.color_formats().first().copied())
			.unwrap_or(Format::Undefined);
		let swapchain_depth_fmt = display.render_target(0).and_then(|t| t.depth_format()).unwrap_or(Format::Depth32f);

		let msaa_samples = self.aa_mode.required_msaa();
		self.ensure_offscreen_target(target_w, target_h, HDR_COLOR_FORMAT, swapchain_depth_fmt, msaa_samples, frame);

		if let Some(pp) = &mut self.post_process {
			pp.update_output_format(pipemng, swapchain_format);
		}
		if let Some(env) = &mut self.environment {
			env.ensure_skybox_pipeline(pipemng, swapchain_depth_fmt, msaa_samples);
		}

		let scene_addr = self.frame_buffers[frame].address();
		let material_addr = self.material_storage.buffer_address();
		let has_debug = self.debug_draw.draw_grid || !self.debug_draw.is_empty();
		let debug_depth_fmt = if target_w == width && target_h == height {
			swapchain_depth_fmt
		} else {
			Format::Undefined
		};

		if let Some(dr) = &mut self.debug_renderer {
			dr.ensure_format(pipemng, swapchain_format, debug_depth_fmt, rhi::MsaaSamples::Off);
			dr.upload(alloc, uploader, frame, &self.debug_draw);
		}
		if let Some(hr) = &mut self.hud_renderer {
			hr.ensure_format(pipemng, swapchain_format);
			hr.upload(alloc, uploader, frame, &self.hud_draw);
		}
		if let Some(pr) = &mut self.particle_renderer {
			pr.upload(alloc, uploader, frame, scene, cam_transform.translation);
		}

		let cmd = &mut self.cmd_buffers[frame];
		cmd.begin();
		self.gpu_profiler.begin(device, cmd.as_mut(), frame);

		// Cascaded Shadow Map render passes for all active shadow-casting directional lights
		if let Some(sm) = &self.shadow_manager {
			let mut shadow_view = 0usize;
			for light_idx in 0..MAX_DIRECTIONAL_LIGHTS {
				if let Some(set) = &sm.cascade_sets[light_idx] {
					for cascade in set.cascades.iter().take(CASCADE_COUNT) {
						cmd.record_graphics(cascade.render_target.as_ref(), |pass| {
							pass.set_viewport_and_scissor(SHADOW_MAP_SIZE, SHADOW_MAP_SIZE);
							pass.bind_pipeline(sm.pipeline.as_ref());

							record_shadow_casters(pass, &self.shadow_queue, shadow_view, cascade.view_proj);
						});
						shadow_view += 1;
					}
				}
			}

			// Spot Light Shadow Map render passes for all active shadow-casting spot lights
			for slot in 0..sm.active_spot_count {
				if let Some(spot) = &sm.spot_shadow_sets[slot] {
					if spot.needs_redraw(self.shadow_queue.view_signature(shadow_view, &spot.view_proj)) {
						cmd.record_graphics(spot.render_target.as_ref(), |pass| {
							pass.set_viewport_and_scissor(SPOT_SHADOW_MAP_SIZE, SPOT_SHADOW_MAP_SIZE);
							pass.bind_pipeline(sm.pipeline.as_ref());
							record_shadow_casters(pass, &self.shadow_queue, shadow_view, spot.view_proj);
						});
					}
					shadow_view += 1;
				}
			}

			// Point Light 6-Face Shadow Map render passes for all active shadow-casting point lights
			for slot in 0..sm.active_point_count {
				if let Some(pt) = &sm.point_shadow_sets[slot] {
					for face in &pt.faces {
						if face.needs_redraw(self.shadow_queue.view_signature(shadow_view, &face.view_proj)) {
							cmd.record_graphics(face.render_target.as_ref(), |pass| {
								pass.set_viewport_and_scissor(POINT_SHADOW_MAP_SIZE, POINT_SHADOW_MAP_SIZE);
								pass.bind_pipeline(sm.pipeline.as_ref());
								record_shadow_casters(pass, &self.shadow_queue, shadow_view, face.view_proj);
							});
						}
						shadow_view += 1;
					}
				}
			}
		}

		self.gpu_profiler.mark(cmd.as_mut(), GpuPass::Shadows);

		// Clustered Forward compute dispatch (Camera AABBs + Light Culling)
		if let Some(cm) = &mut self.cluster_manager {
			let proj = camera.projection_matrix(aspect);
			let inv_proj = proj.inverse();
			cm.update_camera(cmd.as_mut(), inv_proj.to_array(), camera.near, camera.far);
			cm.cull_lights(cmd.as_mut(), scene_addr, frame);
		}

		// Bake BRDF LUT (once) and Sky/IBL cubemaps (only when sky/sun changes)
		if let Some(env) = &mut self.environment {
			env.bake_if_needed(cmd.as_mut(), device, scene);
		}

		self.gpu_profiler.mark(cmd.as_mut(), GpuPass::LightingSetup);

		if let (Some(prepass), Some(offscreen)) = (&mut self.depth_prepass, &self.offscreen_targets[frame]) {
			prepass.record(pipemng, cmd.as_mut(), device, offscreen, target_w, target_h, &self.render_queue, curr_vp);
		}
		self.gpu_profiler.mark(cmd.as_mut(), GpuPass::DepthPrepass);

		if let (Some(ssao), Some(offscreen)) = (&self.ssao, &self.offscreen_targets[frame]) {
			ssao.record(cmd.as_mut(), device, frame, offscreen.depth_descriptor_id, scene_addr, &pp_settings);
		}
		self.gpu_profiler.mark(cmd.as_mut(), GpuPass::Ssao);

		let linear_clear = srgb_to_linear_rgba([clear_color.x, clear_color.y, clear_color.z, clear_color.w]);

		if let Some(offscreen) = &self.offscreen_targets[frame] {
			// Main ForwardLit Scene Pass into HDR Offscreen Target (RGBA16F)
			let target_builder = if let Some(msaa) = &offscreen.msaa_attachments {
				RenderTargetBuilder::new(target_w, target_h)
					.samples(offscreen.msaa_samples)
					.colors(&[
						ColorAttachmentBuilder::new(msaa.color_image.as_ref(), msaa.color_view.as_ref(), offscreen.color_format)
							.resolve(offscreen.color_image.as_ref(), offscreen.color_view.as_ref())
							.load_op(LoadOp::Clear)
							.store_op(StoreOp::DontCare)
							.clear_color(linear_clear)
							.build(),
					])
					.depth(
						DepthAttachmentBuilder::new(msaa.depth_image.as_ref(), msaa.depth_view.as_ref(), offscreen.depth_format)
							.resolve(offscreen.depth_image.as_ref(), offscreen.depth_view.as_ref())
							.load_op(LoadOp::Load)
							.store_op(StoreOp::DontCare)
							.build(),
					)
			} else {
				RenderTargetBuilder::new(target_w, target_h)
					.colors(&[ColorAttachmentBuilder::new(
						offscreen.color_image.as_ref(),
						offscreen.color_view.as_ref(),
						offscreen.color_format,
					)
					.load_op(LoadOp::Clear)
					.store_op(StoreOp::Store)
					.clear_color(linear_clear)
					.build()])
					.depth(
						DepthAttachmentBuilder::new(
							offscreen.depth_image.as_ref(),
							offscreen.depth_view.as_ref(),
							offscreen.depth_format,
						)
						.load_op(LoadOp::Load)
						.store_op(StoreOp::Store)
						.build(),
					)
			};

			let scene_target = target_builder.build(device);
			cmd.record_graphics(scene_target.as_ref(), |pass| {
				Self::record_scene_packets_with_sky(
					pass,
					target_w,
					target_h,
					&self.render_queue,
					scene_addr,
					material_addr,
					self.environment.as_ref(),
					&sky_settings,
				);
			});

			self.gpu_profiler.mark(cmd.as_mut(), GpuPass::Forward);
			if let Some(pr) = &self.particle_renderer {
				pr.record(cmd.as_mut(), device, frame, offscreen, target_w, target_h, scene_addr);
			}
			self.gpu_profiler.mark(cmd.as_mut(), GpuPass::Particles);

			// On-demand Velocity Buffer generation (only if active mode, Frame Gen, Motion Blur, or custom post-process requires it)
			if self.aa_mode.needs_velocity()
				|| self.frame_gen_enabled
				|| pp_settings.motion_blur_enabled
				|| !pp_settings.custom_stages.is_empty()
			{
				if let Some(vm) = &mut self.velocity_manager {
					vm.ensure_target(device, alloc, target_w, target_h, frame);
					if let Some(vt) = vm.target(frame) {
						cmd.record_graphics(vt.render_target.as_ref(), |pass| {
							pass.set_viewport_and_scissor(target_w, target_h);
							pass.bind_pipeline(vm.pipeline.as_ref());

							let pc = VelocityPushConstants {
								scene_addr,
								depth_tex_id: offscreen.depth_descriptor_id,
								_pad: 0,
							};
							pass.push_constant(rhi::ShaderStage::Pixel, 0, &pc);
							pass.draw(3, 1, 0, 0);
						});
					}
				}
			} else if let Some(vm) = &mut self.velocity_manager {
				vm.free_target();
			}

			let velocity_tex_id = self
				.velocity_manager
				.as_ref()
				.and_then(|v| v.target(frame))
				.map(|vt| vt.descriptor_id)
				.unwrap_or(0);

			// HDR Temporal AA / Upscaling (TAA & FSR3 run in linear HDR with Karis weighting)
			let (hdr_tex_id, hdr_w, hdr_h) = if self.aa_mode.is_taa()
				&& let Some(taa) = &mut self.taa_manager
			{
				taa.update_swapchain_format(pipemng, swapchain_format);
				taa.ensure_targets(device, alloc, width, height);
				if let Some(targets) = &taa.targets {
					let rt_metrics = [1.0 / width as f32, 1.0 / height as f32, width as f32, height as f32];
					let curr_idx = (self.frame_index % 2) as usize;
					let prev_idx = 1 - curr_idx;

					let resolve_rt = RenderTargetBuilder::new(width, height)
						.colors(&[ColorAttachmentBuilder::new(
							targets.history_images[curr_idx].as_ref(),
							targets.history_views[curr_idx].as_ref(),
							HDR_COLOR_FORMAT,
						)
						.load_op(LoadOp::Clear)
						.store_op(StoreOp::Store)
						.build()])
						.build(device);
					cmd.record_graphics(resolve_rt.as_ref(), |pass| {
						pass.set_viewport_and_scissor(width, height);
						pass.bind_pipeline(taa.resolve_pipeline.as_ref());

						let pc = TaaPushConstants {
							rt_metrics,
							color_tex_id: offscreen.descriptor_id,
							history_tex_id: targets.history_descriptor_ids[prev_idx],
							velocity_tex_id,
							depth_tex_id: offscreen.depth_descriptor_id,
							has_history: if taa.has_history { 1 } else { 0 },
							blend_factor: taa.blend_factor,
							_pad: 0.0,
						};
						pass.push_constant(rhi::ShaderStage::Pixel, 0, &pc);
						pass.draw(3, 1, 0, 0);
					});
					taa.has_history = true;
					(targets.history_descriptor_ids[curr_idx], width, height)
				} else {
					(offscreen.descriptor_id, target_w, target_h)
				}
			} else if self.aa_mode.is_fsr()
				&& let Some(fsr) = &mut self.fsr_manager
			{
				fsr.update_swapchain_format(pipemng, swapchain_format);
				fsr.ensure_targets(device, alloc, width, height);
				if let Some(targets) = &fsr.targets {
					let curr_idx = (self.frame_index % 2) as usize;
					let prev_idx = 1 - curr_idx;
					let render_metrics = [1.0 / render_w as f32, 1.0 / render_h as f32, render_w as f32, render_h as f32];
					let display_metrics = [1.0 / width as f32, 1.0 / height as f32, width as f32, height as f32];
					let jitter_ndc_x = if jitter.0 != 0.0 { 2.0 * jitter.0 / render_w as f32 } else { 0.0 };
					let jitter_ndc_y = if jitter.1 != 0.0 { -2.0 * jitter.1 / render_h as f32 } else { 0.0 };
					let jitter_params = [jitter_ndc_x, jitter_ndc_y, jitter.0, jitter.1];

					let resolve_rt = RenderTargetBuilder::new(width, height)
						.colors(&[ColorAttachmentBuilder::new(
							targets.history_images[curr_idx].as_ref(),
							targets.history_views[curr_idx].as_ref(),
							HDR_COLOR_FORMAT,
						)
						.load_op(LoadOp::Clear)
						.store_op(StoreOp::Store)
						.build()])
						.build(device);
					cmd.record_graphics(resolve_rt.as_ref(), |pass| {
						pass.set_viewport_and_scissor(width, height);
						pass.bind_pipeline(fsr.upscale_pipeline.as_ref());

						let pc = Fsr3UpscalePushConstants {
							render_metrics,
							display_metrics,
							jitter: jitter_params,
							color_tex_id: offscreen.descriptor_id,
							velocity_tex_id,
							depth_tex_id: offscreen.depth_descriptor_id,
							history_tex_id: targets.history_descriptor_ids[prev_idx],
							has_history: if fsr.has_history { 1 } else { 0 },
							blend_factor: fsr.blend_factor,
							_pad0: 0.0,
							_pad1: 0.0,
						};
						pass.push_constant(rhi::ShaderStage::Pixel, 0, &pc);
						pass.draw(3, 1, 0, 0);
					});
					fsr.has_history = true;
					(targets.history_descriptor_ids[curr_idx], width, height)
				} else {
					(offscreen.descriptor_id, target_w, target_h)
				}
			} else {
				(offscreen.descriptor_id, target_w, target_h)
			};

			self.gpu_profiler.mark(cmd.as_mut(), GpuPass::AaUpscale);

			// Prepare Frame Gen target (if enabled)
			if self.frame_gen_enabled
				&& let Some(fg) = &mut self.frame_gen_manager
			{
				fg.update_swapchain_format(pipemng, swapchain_format);
				fg.ensure_targets(device, alloc, width, height);
			}

			let owned_fg_target = if self.frame_gen_enabled
				&& let Some(fg) = &self.frame_gen_manager
				&& let Some(fg_targets) = &fg.targets
			{
				Some(
					RenderTargetBuilder::new(width, height)
						.colors(&[ColorAttachmentBuilder::new(
							fg_targets.color_images[fg_curr_idx].as_ref(),
							fg_targets.color_views[fg_curr_idx].as_ref(),
							fg.swapchain_color_format,
						)
						.load_op(LoadOp::Clear)
						.store_op(StoreOp::Store)
						.build()])
						.build(device),
				)
			} else {
				None
			};
			let final_output_target = owned_fg_target.as_deref().or_else(|| display.render_target(img_idx));

			// HDR Motion Blur + Bloom + Tonemap / Color Grading + Post-LDR AA & Debug Overlay
			if let Some(pp) = &mut self.post_process {
				let hdr_tex_id = pp.record_motion_blur(
					cmd.as_mut(),
					device,
					alloc,
					frame,
					hdr_tex_id,
					velocity_tex_id,
					offscreen.depth_descriptor_id,
					hdr_w,
					hdr_h,
					&pp_settings,
				);
				let hdr_tex_id = pp.record_dof(
					cmd.as_mut(),
					device,
					alloc,
					frame,
					hdr_tex_id,
					offscreen.depth_descriptor_id,
					hdr_w,
					hdr_h,
					scene_addr,
					&pp_settings,
				);
				let hdr_tex_id = pp.record_custom_stages_hdr(
					pipemng,
					cmd.as_mut(),
					device,
					alloc,
					frame,
					hdr_tex_id,
					offscreen.depth_descriptor_id,
					velocity_tex_id,
					hdr_w,
					hdr_h,
					scene_addr,
					time,
					&pp_settings,
				);
				pp.record_auto_exposure(cmd.as_mut(), hdr_tex_id, hdr_w, hdr_h, delta_time, &pp_settings);
				let bloom_tex_id = pp.record_bloom(cmd.as_mut(), device, alloc, hdr_tex_id, hdr_w, hdr_h, &pp_settings);
				self.gpu_profiler.mark(cmd.as_mut(), GpuPass::Bloom);

				let needs_ldr_post = self.aa_mode.is_fxaa() || self.aa_mode.is_smaa() || self.aa_mode.is_taa() || self.aa_mode.is_fsr();
				let has_ldr_custom = pp_settings.has_active_custom_stages(mochi_scene::PostProcessInjection::AfterTonemap);

				if needs_ldr_post || has_debug || has_ldr_custom {
					pp.ensure_ldr_target(device, alloc, width, height);
					if let Some(ldr) = &pp.ldr_target {
						// Tonemap into LDR intermediate target
						let ldr_rt = RenderTargetBuilder::new(width, height)
							.colors(&[ColorAttachmentBuilder::new(ldr.image.as_ref(), ldr.view.as_ref(), ldr.format)
								.load_op(LoadOp::Clear)
								.store_op(StoreOp::Store)
								.build()])
							.build(device);
						pp.record_tonemap(cmd.as_mut(), ldr_rt.as_ref(), width, height, hdr_tex_id, bloom_tex_id, &pp_settings);
					}
					if let Some(base_ldr_tex_id) = pp.ldr_target.as_ref().map(|l| l.descriptor_id) {
						let custom_ldr_tex_id = pp.record_custom_stages_ldr(
							pipemng,
							cmd.as_mut(),
							device,
							alloc,
							base_ldr_tex_id,
							offscreen.depth_descriptor_id,
							velocity_tex_id,
							width,
							height,
							scene_addr,
							time,
							&pp_settings,
						);

						// Draw Debug Overlay (grid, gizmos, billboards) onto LDR target so it is not bloomed or tonemapped
						if has_debug && let Some(dr) = &self.debug_renderer {
							if custom_ldr_tex_id != base_ldr_tex_id
								&& let Some(ldr) = &pp.ldr_target
							{
								let blit_rt = RenderTargetBuilder::new(width, height)
									.colors(&[ColorAttachmentBuilder::new(ldr.image.as_ref(), ldr.view.as_ref(), ldr.format)
										.load_op(LoadOp::Clear)
										.store_op(StoreOp::Store)
										.build()])
									.build(device);
								pp.record_blit(cmd.as_mut(), blit_rt.as_ref(), width, height, custom_ldr_tex_id);
							}
							if let Some(ldr) = &pp.ldr_target {
								let mut debug_rt_builder = RenderTargetBuilder::new(width, height).colors(&[ColorAttachmentBuilder::new(
									ldr.image.as_ref(),
									ldr.view.as_ref(),
									ldr.format,
								)
								.load_op(LoadOp::Load)
								.store_op(StoreOp::Store)
								.build()]);
								if target_w == width && target_h == height {
									debug_rt_builder = debug_rt_builder.depth(
										DepthAttachmentBuilder::new(
											offscreen.depth_image.as_ref(),
											offscreen.depth_view.as_ref(),
											offscreen.depth_format,
										)
										.load_op(LoadOp::Load)
										.store_op(StoreOp::Store)
										.build(),
									);
								}
								let debug_rt = debug_rt_builder.build(device);
								cmd.record_graphics(debug_rt.as_ref(), |pass| {
									dr.record(pass, width, height, scene_addr, frame, self.debug_draw.draw_grid);
								});
							}
						}

						let ldr_tex_id = if has_debug { base_ldr_tex_id } else { custom_ldr_tex_id };
						let display_metrics = [1.0 / width as f32, 1.0 / height as f32, width as f32, height as f32];

						if self.aa_mode.is_fxaa() {
							if let (Some(target), Some(fxaa_pipeline)) = (final_output_target, &self.fxaa_pipeline) {
								let target_no_depth = target.without_depth().clear_color([0.0, 0.0, 0.0, 1.0]);
								cmd.record_graphics(target_no_depth.as_ref(), |pass| {
									pass.set_viewport_and_scissor(width, height);
									pass.bind_pipeline(fxaa_pipeline.as_ref());

									let pc = FxaaPushConstants {
										texture_id: ldr_tex_id,
										texel_w: 1.0 / width as f32,
										texel_h: 1.0 / height as f32,
										_pad: 0.0,
									};
									pass.push_constant(rhi::ShaderStage::Pixel, 0, &pc);
									pass.draw(3, 1, 0, 0);
								});
							}
						} else if self.aa_mode.is_smaa()
							&& let Some(smaa) = &mut self.smaa_manager
						{
							smaa.update_swapchain_format(pipemng, swapchain_format);
							let needs_history = self.aa_mode.needs_history();
							smaa.ensure_targets(device, alloc, width, height, needs_history);
							if let Some(targets) = &smaa.targets {
								let rt_metrics = display_metrics;

								// SMAA Edge Detection (Color)
								let edges_rt = RenderTargetBuilder::new(width, height)
									.colors(&[
										ColorAttachmentBuilder::new(targets.edges_image.as_ref(), targets.edges_view.as_ref(), Format::V2Norm8U)
											.load_op(LoadOp::Clear)
											.store_op(StoreOp::Store)
											.build(),
									])
									.build(device);
								cmd.record_graphics(edges_rt.as_ref(), |pass| {
									pass.set_viewport_and_scissor(width, height);
									pass.bind_pipeline(smaa.edge_pipeline.as_ref());

									let pc = SmaaEdgePushConstants {
										rt_metrics,
										color_tex_id: ldr_tex_id,
										_pad0: 0,
										_pad1: 0,
										_pad2: 0,
									};
									pass.push_constant(rhi::ShaderStage::Vertex | rhi::ShaderStage::Pixel, 0, &pc);
									pass.draw(3, 1, 0, 0);
								});

								// SMAA Blending Weight Calculation
								let blend_rt = RenderTargetBuilder::new(width, height)
									.colors(&[
										ColorAttachmentBuilder::new(targets.blend_image.as_ref(), targets.blend_view.as_ref(), Format::V4Norm8U)
											.load_op(LoadOp::Clear)
											.store_op(StoreOp::Store)
											.build(),
									])
									.build(device);
								cmd.record_graphics(blend_rt.as_ref(), |pass| {
									pass.set_viewport_and_scissor(width, height);
									pass.bind_pipeline(smaa.blend_pipeline.as_ref());

									let subsample_indices = match self.aa_mode {
										AntiAliasingMode::SmaaT2x | AntiAliasingMode::Smaa4x => {
											if (self.frame_index % 2) == 0 {
												[1.0, 1.0, 1.0, 0.0]
											} else {
												[2.0, 2.0, 2.0, 0.0]
											}
										}
										_ => [0.0, 0.0, 0.0, 0.0],
									};

									let pc = SmaaBlendPushConstants {
										rt_metrics,
										subsample_indices,
										edges_tex_id: targets.edges_descriptor_id,
										area_tex_id: smaa.area_descriptor_id,
										search_tex_id: smaa.search_descriptor_id,
										_pad: 0,
									};
									pass.push_constant(rhi::ShaderStage::Vertex | rhi::ShaderStage::Pixel, 0, &pc);
									pass.draw(3, 1, 0, 0);
								});

								if needs_history {
									if let (Some(history_images), Some(history_views), Some(history_descs)) =
										(&targets.history_images, &targets.history_views, &targets.history_descriptor_ids)
									{
										let curr_idx = (self.frame_index % 2) as usize;
										let prev_idx = 1 - curr_idx;

										let history_rt = RenderTargetBuilder::new(width, height)
											.colors(&[ColorAttachmentBuilder::new(
												history_images[curr_idx].as_ref(),
												history_views[curr_idx].as_ref(),
												smaa.swapchain_color_format,
											)
											.load_op(LoadOp::Clear)
											.store_op(StoreOp::Store)
											.build()])
											.build(device);
										cmd.record_graphics(history_rt.as_ref(), |pass| {
											pass.set_viewport_and_scissor(width, height);
											pass.bind_pipeline(smaa.neighbor_reproject_pipeline.as_ref());

											let pc = SmaaNeighborPushConstants {
												rt_metrics,
												color_tex_id: ldr_tex_id,
												blend_tex_id: targets.blend_descriptor_id,
												velocity_tex_id,
												_pad: 0,
											};
											pass.push_constant(rhi::ShaderStage::Vertex | rhi::ShaderStage::Pixel, 0, &pc);
											pass.draw(3, 1, 0, 0);
										});

										if let Some(target) = final_output_target {
											let target_no_depth = target.without_depth().clear_color([0.0, 0.0, 0.0, 1.0]);
											cmd.record_graphics(target_no_depth.as_ref(), |pass| {
												pass.set_viewport_and_scissor(width, height);
												pass.bind_pipeline(smaa.resolve_pipeline.as_ref());

												let pc = SmaaResolvePushConstants {
													rt_metrics,
													current_color_tex_id: history_descs[curr_idx],
													previous_color_tex_id: history_descs[prev_idx],
													velocity_tex_id,
													has_history: if smaa.has_history { 1 } else { 0 },
												};
												pass.push_constant(rhi::ShaderStage::Pixel, 0, &pc);
												pass.draw(3, 1, 0, 0);
											});
										}
										smaa.has_history = true;
									}
								} else if let Some(target) = final_output_target {
									let target_no_depth = target.without_depth().clear_color([0.0, 0.0, 0.0, 1.0]);
									cmd.record_graphics(target_no_depth.as_ref(), |pass| {
										pass.set_viewport_and_scissor(width, height);
										pass.bind_pipeline(smaa.neighbor_pipeline.as_ref());

										let pc = SmaaNeighborPushConstants {
											rt_metrics,
											color_tex_id: ldr_tex_id,
											blend_tex_id: targets.blend_descriptor_id,
											velocity_tex_id: 0,
											_pad: 0,
										};
										pass.push_constant(rhi::ShaderStage::Vertex | rhi::ShaderStage::Pixel, 0, &pc);
										pass.draw(3, 1, 0, 0);
									});
								}
							}
						} else if self.aa_mode.is_taa()
							&& let Some(taa) = &self.taa_manager
							&& let Some(target) = final_output_target
						{
							let target_no_depth = target.without_depth().clear_color([0.0, 0.0, 0.0, 1.0]);
							cmd.record_graphics(target_no_depth.as_ref(), |pass| {
								pass.set_viewport_and_scissor(width, height);
								pass.bind_pipeline(taa.sharpen_pipeline.as_ref());

								let pc = TaaSharpenPushConstants {
									rt_metrics: display_metrics,
									texture_id: ldr_tex_id,
									sharpness: taa.sharpness,
									_pad0: 0.0,
									_pad1: 0.0,
								};
								pass.push_constant(rhi::ShaderStage::Pixel, 0, &pc);
								pass.draw(3, 1, 0, 0);
							});
						} else if self.aa_mode.is_fsr()
							&& let Some(fsr) = &self.fsr_manager
							&& let Some(target) = final_output_target
						{
							let target_no_depth = target.without_depth().clear_color([0.0, 0.0, 0.0, 1.0]);
							cmd.record_graphics(target_no_depth.as_ref(), |pass| {
								pass.set_viewport_and_scissor(width, height);
								pass.bind_pipeline(fsr.rcas_pipeline.as_ref());

								let sharpness = match self.aa_mode {
									AntiAliasingMode::FsrNativeAa => 0.25,
									AntiAliasingMode::FsrQuality => 0.35,
									AntiAliasingMode::FsrBalanced => 0.40,
									AntiAliasingMode::FsrPerformance => 0.45,
									AntiAliasingMode::FsrUltraPerformance => 0.55,
									_ => fsr.sharpness,
								};
								let pc = FsrRcasPushConstants {
									rt_metrics: display_metrics,
									texture_id: ldr_tex_id,
									sharpness,
									_pad0: 0.0,
									_pad1: 0.0,
								};
								pass.push_constant(rhi::ShaderStage::Pixel, 0, &pc);
								pass.draw(3, 1, 0, 0);
							});
						} else if let Some(target) = final_output_target {
							pp.record_blit(cmd.as_mut(), target, width, height, ldr_tex_id);
						}
					}
				} else if let Some(target) = final_output_target {
					// Direct Tonemap -> Final Output Target (zero extra intermediate pass)
					pp.record_tonemap(cmd.as_mut(), target, width, height, hdr_tex_id, bloom_tex_id, &pp_settings);
				}
			}
		}

		let offscreen_depth_id = self.offscreen_targets[frame].as_ref().map(|o| o.depth_descriptor_id).unwrap_or(0);
		let velocity_tex_id = self
			.velocity_manager
			.as_ref()
			.and_then(|v| v.target(frame))
			.map(|vt| vt.descriptor_id)
			.unwrap_or(0);
		let display_metrics = [1.0 / width as f32, 1.0 / height as f32, width as f32, height as f32];

		if self.frame_gen_enabled
			&& let Some(fg) = &mut self.frame_gen_manager
			&& let Some(fg_targets) = &fg.targets
		{
			if fg.has_history {
				// Render Generated Frame into img_idx
				if let Some(swapchain_target) = display.render_target(img_idx) {
					let target_no_depth = swapchain_target
						.without_depth()
						.clear_color([clear_color.x, clear_color.y, clear_color.z, clear_color.w]);
					cmd.record_graphics(target_no_depth.as_ref(), |pass| {
						pass.set_viewport_and_scissor(width, height);
						pass.bind_pipeline(fg.frame_gen_pipeline.as_ref());

						let pc = Fsr3FrameGenPushConstants {
							display_metrics,
							prev_color_tex_id: fg_targets.color_descriptor_ids[fg_prev_idx],
							curr_color_tex_id: fg_targets.color_descriptor_ids[fg_curr_idx],
							velocity_tex_id,
							depth_tex_id: offscreen_depth_id,
							interpolation_factor: fg.interpolation_factor,
							disocclusion_threshold: fg.disocclusion_threshold,
							has_history: 1,
							_pad0: 0.0,
						};
						pass.push_constant(rhi::ShaderStage::Pixel, 0, &pc);
						pass.draw(3, 1, 0, 0);
					});
				}

				if !self.hud_draw.is_empty()
					&& let Some(hr) = &self.hud_renderer
					&& let Some(swapchain_target) = display.render_target(img_idx)
				{
					let hud_target = swapchain_target.preserve_color();
					cmd.record_graphics(hud_target.as_ref(), |pass| {
						hr.record(pass, width, height, frame);
					});
				}

				self.gpu_profiler.finish(cmd.as_mut());
				cmd.end();
				let present_start = std::time::Instant::now();
				display.present(cmd.as_ref(), img_idx);
				self.cpu_wait.present_ns = present_start.elapsed().as_nanos() as u64;

				self.last_phase_a_time = Some(std::time::Instant::now());
				self.phase_a_duration = phase_a_start.elapsed();
				self.frame_gen_phase = FrameGenPhase::PresentReal;
			} else {
				// First frame after initialization/reset: blit curr_idx directly to img_idx
				if let Some(swapchain_target) = display.render_target(img_idx) {
					let target_no_depth = swapchain_target
						.without_depth()
						.clear_color([clear_color.x, clear_color.y, clear_color.z, clear_color.w]);
					cmd.record_graphics(target_no_depth.as_ref(), |pass| {
						pass.set_viewport_and_scissor(width, height);
						pass.bind_pipeline(fg.blit_pipeline.as_ref());

						let pc = FullscreenBlitPushConstants {
							texture_id: fg_targets.color_descriptor_ids[fg_curr_idx],
							_pad0: 0,
							_pad1: 0,
							_pad2: 0,
						};
						pass.push_constant(rhi::ShaderStage::Pixel, 0, &pc);
						pass.draw(3, 1, 0, 0);
					});
				}

				if !self.hud_draw.is_empty()
					&& let Some(hr) = &self.hud_renderer
					&& let Some(swapchain_target) = display.render_target(img_idx)
				{
					let hud_target = swapchain_target.preserve_color();
					cmd.record_graphics(hud_target.as_ref(), |pass| {
						hr.record(pass, width, height, frame);
					});
				}

				self.gpu_profiler.finish(cmd.as_mut());
				cmd.end();
				let present_start = std::time::Instant::now();
				display.present(cmd.as_ref(), img_idx);
				self.cpu_wait.present_ns = present_start.elapsed().as_nanos() as u64;

				fg.has_history = true;
				self.fg_prev_idx = self.fg_curr_idx;
				self.fg_curr_idx = 1 - self.fg_curr_idx;
			}
		} else {
			if !self.hud_draw.is_empty()
				&& let Some(hr) = &self.hud_renderer
				&& let Some(swapchain_target) = display.render_target(img_idx)
			{
				let hud_target = swapchain_target.preserve_color();
				cmd.record_graphics(hud_target.as_ref(), |pass| {
					hr.record(pass, width, height, frame);
				});
			}

			self.gpu_profiler.finish(cmd.as_mut());
			cmd.end();
			let present_start = std::time::Instant::now();
			display.present(cmd.as_ref(), img_idx);
			self.cpu_wait.present_ns = present_start.elapsed().as_nanos() as u64;
		}
		self.debug_draw.clear();
		self.hud_draw.clear();
	}
}
