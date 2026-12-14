// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use super::*;


const EXPOSURE_SETTLE_TIME: Duration = Duration::from_secs(4);


/// Assets stay loaded across scene reloads of the same project; uploading every texture again on each
/// edit would leak the previous copies
struct ProjectAssets {
	root: PathBuf,
	manager: AssetManager,
	cooked_at: HashMap<String, SystemTime>,
}

impl ProjectAssets {
	fn new(root: &Path) -> Self {
		Self {
			root: root.to_path_buf(),
			manager: AssetManager::from_dir(root.join("target")),
			cooked_at: HashMap::new(),
		}
	}

	fn target_dir(&self) -> PathBuf {
		self.root.join("target")
	}

	fn cooked_mtime(&self, rel: &str) -> Option<SystemTime> {
		std::fs::metadata(self.target_dir().join(rel)).and_then(|m| m.modified()).ok()
	}

	/// Cooks `rel` when the cooked file is missing, older than its source or built with another texture codec
	fn cook_if_stale(&self, rel: &str) {
		let cooked = self.target_dir().join(rel);
		let raw_ron = self.root.join(format!("{rel}.ron"));
		let source_mtime = std::fs::metadata(&raw_ron).and_then(|m| m.modified()).ok();
		let Some(source_mtime) = source_mtime else { return };
		let fresh = self.cooked_mtime(rel).is_some_and(|t| t >= source_mtime)
			&& (!rel.ends_with(".masset") || TextureCompression::default().matches_cooked_file(&cooked));
		if fresh {
			return;
		}
		match RawAsset::compile_file(&self.root, &raw_ron) {
			Ok(bytes) => {
				if let Some(p) = cooked.parent() {
					let _ = std::fs::create_dir_all(p);
				}
				if let Err(e) = std::fs::write(&cooked, bytes) {
					mochi_error!("{} yazılamadı: {e}", cooked.display());
				}
			}
			Err(e) => mochi_error!("{rel} derlenemedi: {e}"),
		}
	}

	/// Frees cached assets whose cooked file changed since they were loaded. The GPU must be idle.
	fn release_changed(&mut self, device: &dyn MochiDevice, rendering: &mut RenderingSystem) {
		let changed: Vec<String> = self
			.manager
			.loaded_paths()
			.filter(|p| self.cooked_at.get(*p) != self.cooked_mtime(p).as_ref())
			.map(str::to_string)
			.collect();
		for path in changed {
			self.manager.release(&path, device, rendering);
			self.cooked_at.remove(&path);
		}
	}

	fn record_loaded(&mut self) {
		let paths: Vec<String> = self.manager.loaded_paths().map(str::to_string).collect();
		for path in paths {
			if !self.cooked_at.contains_key(&path)
				&& let Some(t) = self.cooked_mtime(&path)
			{
				self.cooked_at.insert(path, t);
			}
		}
	}
}

pub(super) fn mochi_render_thread_main(
	cmd_rx: Receiver<RenderCommand>,
	event_tx: Sender<RenderEvent>,
	ui_tasks: TaskQueue,
	frame_stats: FrameStatsSlot,
) {
	let mut mochi: Option<MochiGpuContext> = None;
	let mut current_size: (u32, u32) = (0, 0);
	let mut yaw_deg: f32 = 25.0;
	let mut pitch_deg: f32 = 20.0;
	let mut distance: f32 = 10.0;
	let mut target: [f32; 3] = [0.0, 0.0, 0.0];
	let mut selected_index: Option<usize> = None;
	let mut overlays = ViewportOverlayOptions::default();
	let mut last_hdri_loaded: Option<(String, u32)> = None;
	let mut active = false;
	let mut is_playing = false;
	let mut is_paused = false;
	let mut step_once = false;
	let mut pie_physics: Option<PhysicsWorld> = None;
	let mut pie_snapshot: Vec<(Entity, Transform<f32>)> = Vec::new();
	let start_time = Instant::now();
	let mut last_frame_time = start_time;
	// Live particles keep the viewport animating even outside Play-in-Editor.
	let mut particles_animating = false;
	// Auto-exposure adapts over time: keep redrawing for a while after the last change in edit mode.
	let mut exposure_settle_until: Option<Instant> = None;
	let mut vram_sampled_at: Option<Instant> = None;
	let mut vram_mb = [0.0f32; 4];
	let mut project_assets: Option<ProjectAssets> = None;

	loop {
		let exposure_settling = exposure_settle_until.is_some_and(|t| Instant::now() < t);
		let first_cmd = if ((is_playing && !is_paused) || particles_animating || exposure_settling) && active {
			match cmd_rx.recv_timeout(Duration::from_millis(16)) {
				Ok(cmd) => Some(cmd),
				Err(RecvTimeoutError::Timeout) => None,
				Err(RecvTimeoutError::Disconnected) => break,
			}
		} else {
			match cmd_rx.recv() {
				Ok(cmd) => Some(cmd),
				Err(_) => break,
			}
		};

		let mut batch = Vec::new();
		if let Some(cmd) = first_cmd {
			batch.push(cmd);
		}
		while let Ok(more) = cmd_rx.try_recv() {
			batch.push(more);
		}
		let had_commands = !batch.is_empty();

		let mut pending_resize: Option<(u32, u32)> = None;
		let mut pending_scene: Option<(RawScene, Option<PathBuf>, Option<PathBuf>)> = None;
		let mut pending_playing: Option<bool> = None;
		let mut delta_cmds: Vec<RenderCommand> = Vec::new();
		let mut needs_render = is_playing || particles_animating || exposure_settling;
		let mut shutdown = false;

		for cmd in batch {
			match cmd {
				RenderCommand::Shutdown => {
					shutdown = true;
					break;
				}
				RenderCommand::Deactivate => {
					active = false;
					needs_render = false;
					if is_playing {
						pending_playing = Some(false);
					}
				}
				RenderCommand::Resize { width, height } => {
					active = true;
					pending_resize = Some((width, height));
				}
				RenderCommand::LoadScene {
					asset,
					scene_dir,
					project_root,
				} => {
					active = true;
					pending_scene = Some((*asset, scene_dir, project_root));
					if is_playing {
						is_playing = false;
						pie_physics = None;
						pie_snapshot.clear();
					}
					delta_cmds.clear();
				}
				RenderCommand::UpdateCamera {
					yaw_deg: y,
					pitch_deg: p,
					distance: d,
					target: t,
				} => {
					yaw_deg = y;
					pitch_deg = p;
					distance = d;
					target = t;
					needs_render = true;
				}
				RenderCommand::SetSelection { index } => {
					selected_index = index;
					needs_render = true;
				}
				RenderCommand::SetOverlays(opts) => {
					overlays = opts;
					needs_render = true;
				}
				RenderCommand::SetPlaying(play) => {
					pending_playing = Some(play);
					needs_render = true;
				}
				other => {
					delta_cmds.push(other);
				}
			}
		}

		if shutdown {
			break;
		}

		if !active {
			if let Some(false) = pending_playing {
				is_playing = false;
				pie_physics = None;
				pie_snapshot.clear();
			}
			continue;
		}

		// Lazily initialize Mochi's separate Vulkan device on the background thread
		if mochi.is_none() {
			match MochiGpuContext::new() {
				Ok(ctx) => {
					mochi = Some(ctx);
				}
				Err(e) => {
					mochi_error!("Mochi GPU context başlatılamadı: {e}");
					continue;
				}
			}
		}

		let Some(ctx) = mochi.as_mut() else {
			continue;
		};

		// Handle resize & external memory export (OpaqueFd on Unix, OpaqueWin32 on Windows)
		if let Some((w, h)) = pending_resize
			&& (w, h) != current_size
		{
			#[cfg(any(unix, windows))]
			match ctx.recreate_export_target(w, h) {
				Ok((handle, allocation_size)) => {
					current_size = (w, h);
					let _ = event_tx.send(RenderEvent::ExportedTarget {
						handle,
						allocation_size,
						width: w,
						height: h,
					});
					ui_tasks.push_tree(|tree| {
						tree.needs_redraw = true;
					});
					needs_render = true;
				}
				Err(e) => {
					mochi_error!("ExportableImage oluşturulamadı: {e}");
					continue;
				}
			}
		}

		// Full scene load (only when opening a new .mscene.ron file)
		if let Some((asset, scene_dir, project_root)) = pending_scene {
			ctx.device.wait_idle();
			ctx.scene = Scene::new();
			ctx.entity_map.clear();

			let root = project_root.or_else(|| scene_dir.clone()).unwrap_or_else(|| PathBuf::from("."));
			let base = scene_dir.unwrap_or_else(|| root.clone());
			last_hdri_loaded = None;

			if project_assets.as_ref().is_some_and(|pa| pa.root != root)
				&& let Some(mut old) = project_assets.take()
			{
				old.manager.release_all(ctx.device.as_ref(), &mut ctx.rendering);
			}
			let pa = project_assets.get_or_insert_with(|| ProjectAssets::new(&root));

			match asset.compile(&root, &base) {
				Ok(mscene_bytes) => {
					// Eksik binary .masset dosyaları varsa anlık olarak target/ içine derle
					if let Ok(reader) = MSceneReader::load(&mscene_bytes) {
						let mut assets_to_cook: Vec<String> = reader.data().assets.clone();
						let hdri_rel = &reader.data().settings.sky.hdri_path;
						if !hdri_rel.is_empty() {
							assets_to_cook.push(hdri_rel.clone());
						}
						for rec in &reader.data().entities {
							for comp in &rec.components {
								if let mochi_files::mscene::Component::ParticleEmitter(desc) = comp
									&& !desc.texture.is_empty()
								{
									assets_to_cook.push(desc.texture.clone());
								}
							}
						}
						for asset_rel in &assets_to_cook {
							pa.cook_if_stale(asset_rel);
						}
					}

					pa.release_changed(ctx.device.as_ref(), &mut ctx.rendering);
					let result = pa.manager.load_scene_bytes_tracked(
						&mscene_bytes,
						ctx.device.as_ref(),
						ctx.alloc.as_ref(),
						ctx.uploader.as_ref(),
						&mut ctx.rendering,
						&mut ctx.scene,
					);
					pa.record_loaded();
					match result {
						Ok((_data, map)) => {
							ctx.entity_map = map;
							needs_render = true;
						}
						Err(e) => {
							mochi_error!("3D sahne yüklenemedi: {e}");
						}
					}
				}
				Err(e) => {
					mochi_error!("3D sahne derlenemedi: {e}");
				}
			}
		}

		// Incremental in-memory ECS delta updates (ZERO disk I/O, ZERO scene reload!)
		for delta in delta_cmds {
			match delta {
				RenderCommand::UpdateTransform { index, transform } => {
					if let Some(entities) = ctx.entity_map.get(index) {
						let t = raw_to_transform(&transform);
						for &entity in entities {
							if let Ok(mut tc) = ctx.scene.world_mut().get::<&mut TransformComponent>(entity) {
								tc.0 = t;
							}
						}
						needs_render = true;
					}
				}
				RenderCommand::UpdateDirectionalLight {
					index,
					color,
					intensity,
					direction,
					cast_shadows,
				} => {
					if let Some(entities) = ctx.entity_map.get(index) {
						let dir = Vec3::new(direction[0], direction[1], direction[2]);
						let len_sq = dir.x * dir.x + dir.y * dir.y + dir.z * dir.z;
						let dir_norm = if len_sq > 1e-6 {
							dir.normalize()
						} else {
							Vec3::new(0.0, -1.0, 0.0)
						};
						for &entity in entities {
							if let Ok(mut dl) = ctx.scene.world_mut().get::<&mut DirectionalLightComponent>(entity) {
								dl.color = Vec3::new(color[0], color[1], color[2]);
								dl.intensity = intensity;
								dl.direction = dir_norm;
								dl.cast_shadows = cast_shadows;
							}
						}
						needs_render = true;
					}
				}
				RenderCommand::UpdatePointLight {
					index,
					color,
					intensity,
					radius,
					cast_shadows,
				} => {
					if let Some(entities) = ctx.entity_map.get(index) {
						for &entity in entities {
							if let Ok(mut pl) = ctx.scene.world_mut().get::<&mut PointLightComponent>(entity) {
								pl.color = Vec3::new(color[0], color[1], color[2]);
								pl.intensity = intensity;
								pl.radius = radius;
								pl.cast_shadows = cast_shadows;
							}
						}
						needs_render = true;
					}
				}
				RenderCommand::UpdateSpotLight {
					index,
					color,
					intensity,
					radius,
					inner_cone_angle_deg,
					outer_cone_angle_deg,
					cast_shadows,
				} => {
					if let Some(entities) = ctx.entity_map.get(index) {
						for &entity in entities {
							if let Ok(mut sl) = ctx.scene.world_mut().get::<&mut SpotLightComponent>(entity) {
								sl.color = Vec3::new(color[0], color[1], color[2]);
								sl.intensity = intensity;
								sl.radius = radius;
								sl.inner_cone_angle_deg = inner_cone_angle_deg;
								sl.outer_cone_angle_deg = outer_cone_angle_deg;
								sl.cast_shadows = cast_shadows;
							}
						}
						needs_render = true;
					}
				}
				RenderCommand::UpdateParticleEmitter { index, desc } => {
					if let Some(entities) = ctx.entity_map.get(index) {
						let mut settings = mochi::asset::particle_settings_from_desc(&desc);
						for &entity in entities {
							if let Ok(mut emitter) = ctx.scene.world_mut().get::<&mut ParticleEmitterComponent>(entity) {
								// Texture changes go through a scene reload (cooking + GPU upload)
								settings.texture = emitter.settings.texture.clone();
								emitter.settings = settings.clone();
								if !emitter.is_alive() && emitter.settings.autoplay {
									emitter.restart();
								}
							}
						}
						needs_render = true;
					}
				}
				RenderCommand::UpdateCharacterController { index, desc } => {
					if let Some(entities) = ctx.entity_map.get(index) {
						for &entity in entities {
							if let Ok(mut cc) = ctx.scene.world_mut().get::<&mut mochi::scene::CharacterControllerComponent>(entity) {
								*cc = mochi::asset::character_controller_from_desc(&desc);
							}
						}
						needs_render = true;
					}
				}
				RenderCommand::RestartParticleEmitter { index } => {
					if let Some(entities) = ctx.entity_map.get(index) {
						for &entity in entities {
							if let Ok(mut emitter) = ctx.scene.world_mut().get::<&mut ParticleEmitterComponent>(entity) {
								emitter.restart();
							}
						}
						needs_render = true;
					}
				}
				RenderCommand::UpdateMeshFlags {
					index,
					is_visible,
					cast_shadows,
				} => {
					if let Some(entities) = ctx.entity_map.get(index) {
						for &entity in entities {
							if let Ok(mut mr) = ctx.scene.world_mut().get::<&mut MeshRendererComponent>(entity) {
								mr.is_visible = is_visible;
								mr.cast_shadows = cast_shadows;
							}
						}
						needs_render = true;
					}
				}
				RenderCommand::AddEntity { transform } => {
					let entity = ctx.scene.spawn((TransformComponent(raw_to_transform(&transform)),));
					ctx.entity_map.push(vec![entity]);
					needs_render = true;
				}
				RenderCommand::RemoveEntity { index } if index < ctx.entity_map.len() => {
					let removed = ctx.entity_map.remove(index);
					for entity in removed {
						let _ = ctx.scene.world_mut().despawn(entity);
					}
					needs_render = true;
				}
				RenderCommand::UpdatePostProcess(pp) => {
					let mut resolved = mochi::asset::post_process_from_desc(&pp);
					if let Some(pa) = project_assets.as_mut() {
						for stage in &resolved.custom_stages {
							if !stage.shader_asset.is_empty() {
								pa.cook_if_stale(&stage.shader_asset);
							}
						}
						pa.manager.resolve_post_process_shaders(&mut resolved);
					}
					ctx.scene.set_post_process(resolved);
					needs_render = true;
				}
				RenderCommand::UpdateFog(fog) => {
					ctx.scene.set_fog(mochi::asset::fog_from_desc(&fog));
					needs_render = true;
				}
				RenderCommand::UpdateSky(sky) => {
					if sky.mode == mochi_files::mscene::SkyMode::Hdri && !sky.hdri_path.is_empty() {
						if let Some((cached_path, tex_id)) = &last_hdri_loaded
							&& cached_path == &sky.hdri_path
						{
							ctx.rendering.set_hdri_equirect_tex(Some(*tex_id));
						} else if let Some(pa) = project_assets.as_mut() {
							pa.cook_if_stale(&sky.hdri_path);
							let result = pa.manager.load_hdri_texture(
								&sky.hdri_path,
								ctx.device.as_ref(),
								ctx.alloc.as_ref(),
								ctx.uploader.as_ref(),
								&mut ctx.rendering,
							);
							pa.record_loaded();
							match result {
								Ok(tex_id) => {
									last_hdri_loaded = Some((sky.hdri_path.clone(), tex_id));
									ctx.rendering.set_hdri_equirect_tex(Some(tex_id));
								}
								Err(_) => {
									ctx.rendering.set_hdri_equirect_tex(None);
								}
							}
						}
					} else {
						ctx.rendering.set_hdri_equirect_tex(None);
					}
					ctx.scene.set_sky(mochi::scene::SkySettings {
						mode: match sky.mode {
							mochi_files::mscene::SkyMode::SolidColor => mochi::scene::SkyMode::SolidColor,
							mochi_files::mscene::SkyMode::Procedural => mochi::scene::SkyMode::Procedural,
							mochi_files::mscene::SkyMode::Hdri => mochi::scene::SkyMode::Hdri,
						},
						hdri_path: sky.hdri_path.clone(),
						ibl_intensity: sky.ibl_intensity,
						sky_intensity: sky.sky_intensity,
						rotation_deg: sky.rotation_deg,
						sync_with_directional_light: sky.sync_with_directional_light,
						sun_elevation_deg: sky.sun_elevation_deg,
						sun_azimuth_deg: sky.sun_azimuth_deg,
						sun_intensity: sky.sun_intensity,
						sun_size_deg: sky.sun_size_deg,
						rayleigh_scale: sky.rayleigh_scale,
						mie_scale: sky.mie_scale,
						ground_color: sky.ground_color,
					});
					needs_render = true;
				}
				RenderCommand::SetPlayPaused(paused) => {
					is_paused = paused;
					needs_render = true;
				}
				RenderCommand::StepPlayFrame if is_playing => {
					step_once = true;
					needs_render = true;
				}
				_ => {}
			}
		}

		// Apply Play-in-Editor (PIE) state transitions
		if let Some(play) = pending_playing
			&& play != is_playing
		{
			if play {
				pie_snapshot = snapshot_scene_transforms(&ctx.scene);
				reset_scene_physics_handles(&mut ctx.scene);
				match PhysicsWorld::new(&BaryonBackend, PhysicsConfig::default()) {
					Ok(mut world) => {
						register_pie_physics(&mut world, &mut ctx.scene);
						reset_scene_particles(&mut ctx.scene);
						pie_physics = Some(world);
						is_playing = true;
						last_frame_time = Instant::now();
						needs_render = true;
					}
					Err(e) => {
						mochi_error!("PIE fizik dünyası başlatılamadı: {e}");
						pie_snapshot.clear();
					}
				}
			} else {
				pie_physics = None;
				restore_scene_transforms(&mut ctx.scene, &pie_snapshot);
				pie_snapshot.clear();
				reset_scene_physics_handles(&mut ctx.scene);
				reset_scene_particles(&mut ctx.scene);
				is_playing = false;
				is_paused = false;
				step_once = false;
				needs_render = true;
			}
		}

		if !needs_render || current_size.0 < 2 || current_size.1 < 2 {
			continue;
		}

		let (Some(export_img), Some(depth_img), Some(depth_view)) = (&ctx.export_image, &ctx.depth_image, &ctx.depth_view) else {
			continue;
		};

		let now = Instant::now();
		let time = (now - start_time).as_secs_f32();
		let dt = (now - last_frame_time).as_secs_f32().clamp(0.001, 0.05);
		last_frame_time = now;

		let should_step_physics = is_playing && (!is_paused || step_once);
		let step_dt = if step_once {
			step_once = false;
			1.0 / 60.0
		} else {
			dt
		};

		if should_step_physics && let Some(phys) = pie_physics.as_mut() {
			phys.step(step_dt);
			for (_entity, (transform, rb)) in ctx.scene.world_mut().query_mut::<(&mut TransformComponent, &RigidBodyComponent)>() {
				if rb.handle.is_valid()
					&& let Ok((pos, rot)) = phys.body_transform(rb.handle)
				{
					transform.0.translation = pos;
					transform.0.rotation = rot;
				}
			}
		}

		let yaw = Rad { rad: yaw_deg.to_radians() };
		let pitch = Rad {
			rad: -pitch_deg.to_radians(),
		};
		let rotation = Quat::from_axis_angle(Vec3::new(0.0, 1.0, 0.0), yaw) * Quat::from_axis_angle(Vec3::new(1.0, 0.0, 0.0), pitch);
		let position = Vec3::new(target[0], target[1], target[2]) + rotation * Vec3::new(0.0, 0.0, distance.max(0.5));
		let cam_transform = TransformComponent(Transform {
			translation: position,
			rotation,
			scale: Vec3::ONE,
		});
		let camera = CameraComponent {
			fov_deg: 60.0,
			near: 0.1,
			far: 1000.0,
			is_active: true,
			clear_color: Vec4::new(0.07, 0.08, 0.11, 1.0),
		};

		let render_target = match export_img.as_render_target(depth_img.as_ref(), depth_view.as_ref(), MochiFormat::Depth32f) {
			Ok(rt) => rt,
			Err(e) => {
				mochi_error!("Render target oluşturulamadı: {e}");
				continue;
			}
		};

		ctx.scene.propagate_transforms();
		// Edit mode: always preview (finished autoplay emitters loop); PIE: follow pause/step like physics.
		if !is_playing {
			loop_finished_particle_previews(&mut ctx.scene);
			ctx.scene.update_particles(dt);
		} else if should_step_physics {
			ctx.scene.update_particles(step_dt);
		}
		particles_animating = ctx
			.scene
			.world()
			.query::<&ParticleEmitterComponent>()
			.iter()
			.any(|(_, e)| e.is_alive());
		exposure_settle_until = if !ctx.scene.post_process().auto_exposure_enabled {
			None
		} else if had_commands {
			Some(now + EXPOSURE_SETTLE_TIME)
		} else {
			exposure_settle_until
		};
		let selected_entities = selected_index
			.and_then(|i| ctx.entity_map.get(i))
			.map(|v| v.as_slice())
			.unwrap_or(&[]);
		populate_scene_overlays(&ctx.scene, selected_entities, overlays, ctx.rendering.debug_draw_mut());

		let t_render = Instant::now();
		ctx.rendering.render_to_target(
			render_target.as_ref(),
			current_size.0,
			current_size.1,
			&ctx.scene,
			&cam_transform,
			&camera,
			time,
			dt,
		);
		let cpu_ms = t_render.elapsed().as_secs_f32() * 1000.0;

		// The allocator report walks every live allocation, so it is sampled at a lower rate.
		if vram_sampled_at.is_none_or(|t| t.elapsed() >= Duration::from_millis(500))
			&& let Some(st) = ctx.alloc.get_statistics()
		{
			let mb = |b: u64| b as f32 / (1024.0 * 1024.0);
			vram_mb = [
				mb(st.used_vram),
				mb(st.total_vram),
				mb(st.live_buffer_size),
				mb(st.live_image2_size),
			];
			vram_sampled_at = Some(Instant::now());
		}
		let (forward, shadow) = ctx.rendering.draw_stats();
		*frame_stats.lock().unwrap() = Some(ViewportFrameStats {
			cpu_ms,
			gpu: ctx.rendering.gpu_timings(),
			forward,
			shadow,
			vram_used_mb: vram_mb[0],
			vram_reserved_mb: vram_mb[1],
			vram_buffers_mb: vram_mb[2],
			vram_images_mb: vram_mb[3],
		});

		let _ = event_tx.send(RenderEvent::FrameReady);
		ui_tasks.push_tree(|tree| {
			tree.needs_redraw = true;
		});
	}

	// Explicitly drop MochiGpuContext on the worker thread before exiting
	drop(mochi);
}

/// Restarts autoplay emitters and clears the rest (scene start / Play-in-Editor transitions).
fn reset_scene_particles(scene: &mut Scene) {
	for (_entity, emitter) in scene.world_mut().query_mut::<&mut ParticleEmitterComponent>() {
		if emitter.settings.autoplay {
			emitter.restart();
		} else {
			emitter.stop(true);
		}
	}
}


/// Editor preview: one-shot autoplay emitters restart once all their particles have died.
fn loop_finished_particle_previews(scene: &mut Scene) {
	for (_entity, emitter) in scene.world_mut().query_mut::<&mut ParticleEmitterComponent>() {
		if emitter.settings.autoplay && !emitter.is_alive() {
			emitter.restart();
		}
	}
}


fn raw_to_transform(t: &RawTransform) -> Transform<f32> {
	Transform {
		translation: Vec3::new(t.translation[0], t.translation[1], t.translation[2]),
		rotation: Quat::new(t.rotation[0], t.rotation[1], t.rotation[2], t.rotation[3]),
		scale: Vec3::new(t.scale[0], t.scale[1], t.scale[2]),
	}
}


fn snapshot_scene_transforms(scene: &Scene) -> Vec<(Entity, Transform<f32>)> {
	scene
		.world()
		.query::<&TransformComponent>()
		.iter()
		.map(|(entity, tc)| (entity, tc.0))
		.collect()
}


fn restore_scene_transforms(scene: &mut Scene, snapshot: &[(Entity, Transform<f32>)]) {
	for &(entity, tf) in snapshot {
		if let Ok(mut tc) = scene.world_mut().get::<&mut TransformComponent>(entity) {
			tc.0 = tf;
		}
	}
}


fn reset_scene_physics_handles(scene: &mut Scene) {
	for (_entity, rb) in scene.world_mut().query_mut::<&mut RigidBodyComponent>() {
		rb.handle = BodyHandle::INVALID;
	}
	for (_entity, col) in scene.world_mut().query_mut::<&mut ColliderComponent>() {
		col.handle = ColliderHandle::INVALID;
	}
	for (_entity, springs) in scene.world_mut().query_mut::<&mut SpringJointsComponent>() {
		for joint in &mut springs.joints {
			joint.handle = JointHandle::INVALID;
		}
	}
}


fn register_pie_physics(physics: &mut PhysicsWorld, scene: &mut Scene) {
	for (_entity, (transform, rb)) in scene.world_mut().query_mut::<(&TransformComponent, &mut RigidBodyComponent)>() {
		rb.def.position = transform.0.translation;
		rb.def.rotation = transform.0.rotation;
		if let Ok(handle) = physics.create_body(&rb.def) {
			rb.handle = handle;
		}
	}

	for (_entity, (rb, col)) in scene.world_mut().query_mut::<(&RigidBodyComponent, &mut ColliderComponent)>() {
		if rb.handle.is_valid()
			&& let Ok(col_handle) = physics.add_collider(rb.handle, &col.def)
		{
			col.handle = col_handle;
		}
	}

	let mut name_to_body = std::collections::HashMap::new();
	for (_entity, (name, rb)) in scene.world().query::<(&NameComponent, &RigidBodyComponent)>().iter() {
		if rb.handle.is_valid() {
			name_to_body.insert(name.0.clone(), rb.handle);
		}
	}

	for (_entity, (rb, springs)) in scene.world_mut().query_mut::<(&RigidBodyComponent, &mut SpringJointsComponent)>() {
		if !rb.handle.is_valid() {
			continue;
		}
		for joint in &mut springs.joints {
			if let Some(&target_body) = name_to_body.get(&joint.target_entity_name) {
				let def = SpringJointDef {
					body_a: rb.handle,
					body_b: target_body,
					local_anchor_a: joint.local_anchor_a,
					local_anchor_b: joint.local_anchor_b,
					rest_length: joint.rest_length,
					stiffness: joint.stiffness,
					damping: joint.damping,
				};
				if let Ok(handle) = physics.add_spring_joint(&def) {
					joint.handle = handle;
				}
			}
		}
	}
}
