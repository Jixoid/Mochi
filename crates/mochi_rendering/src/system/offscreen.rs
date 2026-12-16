// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use super::*;


impl RenderingSystem {
	#[allow(clippy::too_many_arguments)]
	pub fn render_to_target(
		&mut self,
		target: &dyn rhi::RenderTarget,
		width: u32,
		height: u32,
		scene: &Scene,
		cam_transform: &TransformComponent,
		camera: &CameraComponent,
		time: f32,
		delta_time: f32,
	) {
		let gpu = Arc::clone(&self.gpu);
		let cmdmng = gpu.command_manager.as_ref();
		let device = gpu.device.as_ref();
		let alloc = gpu.allocator.as_ref();
		let uploader = gpu.uploader.as_ref();
		let frame = 0usize;
		let aspect = if height > 0 { width as f32 / height as f32 } else { 1.0 };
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
					sm.update_cascades(light_idx, camera, cam_transform, aspect, dir);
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
			let (ao_tex_id, depth_tex_id) = ssao.ensure_targets(device, alloc, width, height, frame);
			[ao_tex_id, 1, depth_tex_id, 0]
		} else {
			[0; 4]
		};

		self.frame_index += 1;
		let (curr_vp, curr_jitter) = self.frame_buffers[frame].update(
			alloc,
			uploader,
			scene,
			cam_transform,
			camera,
			aspect,
			time,
			delta_time,
			grid_addr,
			pt_index_addr,
			spot_index_addr,
			width,
			height,
			cascade_view_proj,
			cascade_split_depths,
			cascade_shadow_ids,
			spot_shadow_view_proj,
			spot_shadow_ids,
			point_shadow_view_proj,
			point_shadow_ids,
			(0.0, 0.0),
			0.0,
			self.prev_view_proj,
			self.prev_jitter,
			ibl_ids,
			ibl_params,
			ssao_data,
		);
		self.prev_view_proj = Some(curr_vp);
		self.prev_jitter = curr_jitter;

		for (_entity, skeleton) in scene.world().query::<&mut SkeletonComponent>().iter() {
			skeleton.update_gpu(alloc, uploader, frame);
		}

		let camera_frustum = crate::queue::Frustum::from_view_proj(&curr_vp);

		self.shadow_queue.extract_from_scene(
			scene,
			PassKind::ShadowCaster,
			cam_transform.translation,
			None,
			&mut self.material_storage,
		);
		self.render_queue.extract_from_scene(
			scene,
			PassKind::ForwardLit,
			cam_transform.translation,
			Some(&camera_frustum),
			&mut self.material_storage,
		);
		self.material_storage.update_gpu(alloc, uploader);
		if let Some(sm) = &self.shadow_manager {
			for view_proj in sm.shadow_view_projs() {
				self.shadow_queue.add_culled_view(&view_proj);
			}
		}
		self.shadow_queue.upload_instances(alloc, uploader, frame);
		self.render_queue.upload_instances(alloc, uploader, frame);

		let scene_addr = self.frame_buffers[frame].address();
		let material_addr = self.material_storage.buffer_address();
		let color_fmt = target.color_formats().first().copied().unwrap_or(Format::V4Norm8U);
		let depth_fmt = target.depth_format().unwrap_or(Format::Depth32f);
		let pipemng = gpu.pipeline_manager.as_ref();

		self.ensure_offscreen_target(width, height, HDR_COLOR_FORMAT, depth_fmt, rhi::MsaaSamples::Off, frame);
		if let Some(pp) = &mut self.post_process {
			pp.update_output_format(pipemng, color_fmt);
		}
		if let Some(env) = &mut self.environment {
			env.ensure_skybox_pipeline(pipemng, depth_fmt, rhi::MsaaSamples::Off);
		}

		let has_debug = self.debug_draw.draw_grid || !self.debug_draw.is_empty();
		if let Some(dr) = &mut self.debug_renderer {
			dr.ensure_format(pipemng, color_fmt, depth_fmt, rhi::MsaaSamples::Off);
			dr.upload(alloc, uploader, frame, &self.debug_draw);
		}
		if let Some(hr) = &mut self.hud_renderer {
			hr.ensure_format(pipemng, color_fmt);
			hr.upload(alloc, uploader, frame, &self.hud_draw);
		}
		if let Some(pr) = &mut self.particle_renderer {
			pr.upload(alloc, uploader, frame, scene, cam_transform.translation);
		}

		let cmd = &mut self.cmd_buffers[frame];
		cmd.begin();
		self.gpu_profiler.begin(device, cmd.as_mut(), frame);

		// Cascaded Shadow Maps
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

		// Clustered Forward light culling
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
			prepass.record(pipemng, cmd.as_mut(), device, offscreen, width, height, &self.render_queue, curr_vp);
		}
		self.gpu_profiler.mark(cmd.as_mut(), GpuPass::DepthPrepass);

		if let (Some(ssao), Some(offscreen)) = (&self.ssao, &self.offscreen_targets[frame]) {
			ssao.record(cmd.as_mut(), device, frame, offscreen.depth_descriptor_id, scene_addr, &pp_settings);
		}
		self.gpu_profiler.mark(cmd.as_mut(), GpuPass::Ssao);

		// Main ForwardLit render pass into the HDR offscreen target (RGBA16F), then Bloom + Tonemap -> target
		let linear_clear = srgb_to_linear_rgba([clear_color.x, clear_color.y, clear_color.z, clear_color.w]);
		if let Some(offscreen) = &self.offscreen_targets[frame] {
			let scene_target = RenderTargetBuilder::new(width, height)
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
				.build(device);

			cmd.record_graphics(scene_target.as_ref(), |pass| {
				Self::record_scene_packets_with_sky(
					pass,
					width,
					height,
					&self.render_queue,
					scene_addr,
					material_addr,
					self.environment.as_ref(),
					&sky_settings,
				);
			});

			self.gpu_profiler.mark(cmd.as_mut(), GpuPass::Forward);
			if let Some(pr) = &self.particle_renderer {
				pr.record(cmd.as_mut(), device, frame, offscreen, width, height, scene_addr);
			}
			self.gpu_profiler.mark(cmd.as_mut(), GpuPass::Particles);
			self.gpu_profiler.mark(cmd.as_mut(), GpuPass::AaUpscale);

			if (pp_settings.motion_blur_enabled || !pp_settings.custom_stages.is_empty())
				&& let Some(vm) = &mut self.velocity_manager
			{
				vm.ensure_target(device, alloc, width, height, frame);
				if let Some(vt) = vm.target(frame) {
					cmd.record_graphics(vt.render_target.as_ref(), |pass| {
						pass.set_viewport_and_scissor(width, height);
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
			let velocity_tex_id = self
				.velocity_manager
				.as_ref()
				.and_then(|v| v.target(frame))
				.map(|vt| vt.descriptor_id)
				.unwrap_or(0);

			if let Some(pp) = &mut self.post_process {
				let hdr_tex_id = pp.record_motion_blur(
					cmd.as_mut(),
					device,
					alloc,
					frame,
					offscreen.descriptor_id,
					velocity_tex_id,
					offscreen.depth_descriptor_id,
					width,
					height,
					&pp_settings,
				);
				let hdr_tex_id = pp.record_dof(
					cmd.as_mut(),
					device,
					alloc,
					frame,
					hdr_tex_id,
					offscreen.depth_descriptor_id,
					width,
					height,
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
					width,
					height,
					scene_addr,
					time,
					&pp_settings,
				);
				pp.record_auto_exposure(cmd.as_mut(), hdr_tex_id, width, height, delta_time, &pp_settings);
				let bloom_tex_id = pp.record_bloom(cmd.as_mut(), device, alloc, hdr_tex_id, width, height, &pp_settings);
				self.gpu_profiler.mark(cmd.as_mut(), GpuPass::Bloom);

				let has_ldr_custom = pp_settings.has_active_custom_stages(mochi_scene::PostProcessInjection::AfterTonemap);
				if has_debug || has_ldr_custom {
					pp.ensure_ldr_target(device, alloc, width, height);
					if let Some(ldr) = &pp.ldr_target {
						let ldr_rt = RenderTargetBuilder::new(width, height)
							.colors(&[ColorAttachmentBuilder::new(ldr.image.as_ref(), ldr.view.as_ref(), ldr.format)
								.load_op(LoadOp::Clear)
								.store_op(StoreOp::Store)
								.build()])
							.build(device);
						pp.record_tonemap(
							cmd.as_mut(),
							ldr_rt.as_ref(),
							width,
							height,
							hdr_tex_id,
							bloom_tex_id,
							&pp_settings,
						);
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
								let debug_rt = RenderTargetBuilder::new(width, height)
									.colors(&[ColorAttachmentBuilder::new(ldr.image.as_ref(), ldr.view.as_ref(), ldr.format)
										.load_op(LoadOp::Load)
										.store_op(StoreOp::Store)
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
									.build(device);
								cmd.record_graphics(debug_rt.as_ref(), |pass| {
									dr.record(pass, width, height, scene_addr, frame, self.debug_draw.draw_grid);
								});
							}
						}

						let blit_src = if has_debug { base_ldr_tex_id } else { custom_ldr_tex_id };
						pp.record_blit(cmd.as_mut(), target, width, height, blit_src);
					}
				} else {
					pp.record_tonemap(cmd.as_mut(), target, width, height, hdr_tex_id, bloom_tex_id, &pp_settings);
				}
			}
		}

		if !self.hud_draw.is_empty()
			&& let Some(hr) = &self.hud_renderer
		{
			let hud_target = target.preserve_color();
			cmd.record_graphics(hud_target.as_ref(), |pass| {
				hr.record(pass, width, height, frame);
			});
		}

		self.gpu_profiler.finish(cmd.as_mut());
		cmd.end();
		cmdmng.submit_sync(cmd.as_ref());
		self.gpu_profiler.collect(frame);
		self.debug_draw.clear();
		self.hud_draw.clear();
	}

	#[allow(clippy::too_many_arguments)]
	pub(super) fn record_scene_packets_with_sky(
		pass: &mut dyn rhi::RecordGraphics,
		width: u32,
		height: u32,
		render_queue: &RenderQueue,
		scene_addr: u64,
		material_addr: u64,
		environment: Option<&EnvironmentManager>,
		sky: &mochi_scene::SkySettings,
	) {
		pass.set_viewport_and_scissor(width, height);

		// Opaque packets
		let mut currently_bound_pipeline_id: Option<u32> = None;
		for batch in &render_queue.batches {
			if render_queue.batch_packet(batch).is_transparent() {
				continue;
			}
			Self::draw_batch(
				pass,
				render_queue,
				batch,
				scene_addr,
				material_addr,
				&mut currently_bound_pipeline_id,
			);
		}

		// Skybox (depth LessOrEqual, z = 1.0, drawn after opaque for early-Z culling and before transparent for alpha blending)
		if let Some(env) = environment {
			env.record_skybox(pass, width, height, scene_addr, sky);
		}

		// Transparent / Additive packets
		let mut currently_bound_pipeline_id: Option<u32> = None;
		for batch in &render_queue.batches {
			if !render_queue.batch_packet(batch).is_transparent() {
				continue;
			}
			Self::draw_batch(
				pass,
				render_queue,
				batch,
				scene_addr,
				material_addr,
				&mut currently_bound_pipeline_id,
			);
		}
	}

	fn draw_batch(
		pass: &mut dyn rhi::RecordGraphics,
		render_queue: &RenderQueue,
		batch: &crate::DrawBatch,
		scene_addr: u64,
		material_addr: u64,
		currently_bound_pipeline_id: &mut Option<u32>,
	) {
		let packet = render_queue.batch_packet(batch);
		let template = packet.material.template();
		let template_id = template.id();

		// Masked packets get their own pipeline; the high bit keeps the two apart in the bound-pipeline cache.
		let bind_key = (template_id as u32) | ((packet.alpha_masked as u32) << 16);
		if *currently_bound_pipeline_id != Some(bind_key) {
			let pipeline = if packet.alpha_masked {
				Some(template.masked_forward_pipeline())
			} else {
				template.pipeline(PassKind::ForwardLit)
			};
			if let Some(pipeline) = pipeline {
				pass.bind_pipeline(pipeline.as_ref());
				*currently_bound_pipeline_id = Some(bind_key);
			}
		}

		let pc = ObjectPushConstants {
			scene_addr,
			vertex_addr: packet.vertex_buffer_addr,
			material_addr,
			instance_addr: render_queue.batch_instance_address(batch),
			material_id: packet.material_id,
			flags: 0,
		};

		pass.push_constant(rhi::ShaderStage::Vertex | rhi::ShaderStage::Pixel, 0, &pc);
		packet.record_draw(pass, batch.count);
	}
}
