// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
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
					sm.ensure_cascade_set(device, alloc, frame, light_idx).ok();
					sm.update_cascades(frame, light_idx, camera, cam_transform, aspect, dir);
					cascade_view_proj[light_idx] = sm.cascade_view_proj(frame, light_idx);
					cascade_shadow_ids[light_idx] = sm.cascade_shadow_ids(frame, light_idx);
				}
			}

			let mut spot_slot = 0;
			for (_e, (t, light)) in scene.world().query::<(&TransformComponent, &SpotLightComponent)>().iter() {
				if light.cast_shadows && spot_slot < MAX_SHADOW_CASTING_SPOT_LIGHTS {
					let pos = t.translation;
					let dir = t.rotation * mochi_math::Vec3::new(0.0, 0.0, -1.0);
					sm.ensure_spot_shadow_set(device, alloc, frame, spot_slot).ok();
					sm.update_spot_shadow(frame, spot_slot, pos, dir, light.outer_cone_angle_deg, light.radius);
					spot_shadow_view_proj[spot_slot] = sm.spot_shadow_view_proj(frame, spot_slot);
					spot_shadow_ids[spot_slot] = sm.spot_shadow_id(frame, spot_slot);
					spot_slot += 1;
				}
			}
			sm.active_spot_counts[frame] = spot_slot;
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

		let pp_settings = *scene.post_process();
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
			let ssao_tex_id = ssao.ensure_targets(device, alloc, width, height, frame);
			[ssao_tex_id, 1, 0, 0]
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
			skeleton.update_gpu(alloc, uploader);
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

		// Cascaded Shadow Maps
		if let Some(sm) = &self.shadow_manager {
			for light_idx in 0..MAX_DIRECTIONAL_LIGHTS {
				if let Some(set) = &sm.cascade_sets[frame][light_idx] {
					for cascade in set.cascades.iter().take(CASCADE_COUNT) {
						cmd.record_graphics(cascade.render_target.as_ref(), |pass| {
							pass.set_viewport_and_scissor(SHADOW_MAP_SIZE, SHADOW_MAP_SIZE);
							pass.bind_pipeline(sm.pipeline.as_ref());

							let view_proj = mochi_math::Mat4x4::from_array(cascade.view_proj);
							for packet in &self.shadow_queue.packets {
								let model = mochi_math::Mat4x4::from_array(packet.model_matrix);
								let mvp = (view_proj * model).to_array();
								let pc = ShadowPushConstants {
									mvp,
									vertex_addr: packet.vertex_buffer_addr,
									joint_addr: packet.joint_buffer_addr,
								};
								pass.push_constant(rhi::ShaderStage::Vertex, 0, &pc);

								if packet.is_indexed && packet.index_count > 0 {
									if let Some(idx_buf) = packet.mesh.index_buffer() {
										pass.bind_index_buffer(idx_buf, 0, rhi::IndexType::Uint32);
										pass.draw_indexed(packet.index_count, 1, 0, 0, 0);
									} else {
										pass.draw(packet.vertex_count, 1, 0, 0);
									}
								} else {
									pass.draw(packet.vertex_count, 1, 0, 0);
								}
							}
						});
					}
				}
			}

			// Spot Light Shadow Map render passes for all active shadow-casting spot lights
			for slot in 0..sm.active_spot_counts[frame] {
				if let Some(spot) = &sm.spot_shadow_sets[frame][slot] {
					cmd.record_graphics(spot.render_target.as_ref(), |pass| {
						pass.set_viewport_and_scissor(SPOT_SHADOW_MAP_SIZE, SPOT_SHADOW_MAP_SIZE);
						pass.bind_pipeline(sm.pipeline.as_ref());

						let view_proj = mochi_math::Mat4x4::from_array(spot.view_proj);

						for packet in &self.shadow_queue.packets {
							let model = mochi_math::Mat4x4::from_array(packet.model_matrix);
							let mvp = (view_proj * model).to_array();

							let pc = ShadowPushConstants {
								mvp,
								vertex_addr: packet.vertex_buffer_addr,
								joint_addr: packet.joint_buffer_addr,
							};

							pass.push_constant(rhi::ShaderStage::Vertex, 0, &pc);

							if packet.is_indexed && packet.index_count > 0 {
								if let Some(index_buf) = packet.mesh.index_buffer() {
									pass.bind_index_buffer(index_buf, 0, rhi::IndexType::Uint32);
									pass.draw_indexed(packet.index_count, 1, 0, 0, 0);
								} else {
									pass.draw(packet.vertex_count, 1, 0, 0);
								}
							} else {
								pass.draw(packet.vertex_count, 1, 0, 0);
							}
						}
					});
				}
			}
		}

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

		// Forward+ SSAO (Opaque Depth Prepass -> SSAO -> Separable Bilateral Blur)
		if let Some(ssao) = &self.ssao {
			ssao.record(cmd.as_mut(), device, frame, &self.render_queue, curr_vp, scene_addr, &pp_settings);
		}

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
					.load_op(LoadOp::Clear)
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

			if let Some(pr) = &self.particle_renderer {
				pr.record(cmd.as_mut(), device, frame, offscreen, width, height, scene_addr);
			}

			if let Some(pp) = &mut self.post_process {
				pp.record_auto_exposure(cmd.as_mut(), offscreen.descriptor_id, width, height, delta_time, &pp_settings);
				let bloom_tex_id = pp.record_bloom(cmd.as_mut(), device, alloc, offscreen.descriptor_id, width, height, &pp_settings);

				if has_debug {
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
							offscreen.descriptor_id,
							bloom_tex_id,
							&pp_settings,
						);

						if let Some(dr) = &self.debug_renderer {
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

						pp.record_blit(cmd.as_mut(), target, width, height, ldr.descriptor_id);
					}
				} else {
					pp.record_tonemap(
						cmd.as_mut(),
						target,
						width,
						height,
						offscreen.descriptor_id,
						bloom_tex_id,
						&pp_settings,
					);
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

		cmd.end();
		cmdmng.submit_sync(cmd.as_ref());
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
		let mut currently_bound_pipeline_id: Option<u16> = None;
		for packet in &render_queue.packets {
			if matches!(packet.material.blend_mode(), BlendMode::Transparent | BlendMode::Additive) {
				continue;
			}
			Self::draw_packet(pass, packet, scene_addr, material_addr, &mut currently_bound_pipeline_id);
		}

		// Skybox (depth LessOrEqual, z = 1.0, drawn after opaque for early-Z culling and before transparent for alpha blending)
		if let Some(env) = environment {
			env.record_skybox(pass, width, height, scene_addr, sky);
		}

		// Transparent / Additive packets
		let mut currently_bound_pipeline_id: Option<u16> = None;
		for packet in &render_queue.packets {
			if !matches!(packet.material.blend_mode(), BlendMode::Transparent | BlendMode::Additive) {
				continue;
			}
			Self::draw_packet(pass, packet, scene_addr, material_addr, &mut currently_bound_pipeline_id);
		}
	}

	fn draw_packet(
		pass: &mut dyn rhi::RecordGraphics,
		packet: &crate::RenderPacket,
		scene_addr: u64,
		material_addr: u64,
		currently_bound_pipeline_id: &mut Option<u16>,
	) {
		let template = packet.material.template();
		let template_id = template.id();

		if *currently_bound_pipeline_id != Some(template_id)
			&& let Some(pipeline) = template.pipeline(PassKind::ForwardLit)
		{
			pass.bind_pipeline(pipeline.as_ref());
			*currently_bound_pipeline_id = Some(template_id);
		}

		let pc = ObjectPushConstants {
			model: packet.model_matrix,
			scene_addr,
			vertex_addr: packet.vertex_buffer_addr,
			material_addr,
			joint_addr: packet.joint_buffer_addr,
			material_id: packet.material_id,
			flags: 0,
			_pad: [0, 0],
		};

		pass.push_constant(rhi::ShaderStage::Vertex | rhi::ShaderStage::Pixel, 0, &pc);

		if packet.is_indexed && packet.index_count > 0 {
			if let Some(index_buf) = packet.mesh.index_buffer() {
				pass.bind_index_buffer(index_buf, 0, rhi::IndexType::Uint32);
				pass.draw_indexed(packet.index_count, 1, 0, 0, 0);
			} else {
				pass.draw(packet.vertex_count, 1, 0, 0);
			}
		} else {
			pass.draw(packet.vertex_count, 1, 0, 0);
		}
	}
}
