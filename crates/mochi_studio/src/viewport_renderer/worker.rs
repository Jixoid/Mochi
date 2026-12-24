// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use super::*;
use crate::editor::inspector::reflect_ui::registry;


const EXPOSURE_SETTLE_TIME: Duration = Duration::from_secs(4);


/// Assets stay loaded across scene reloads of the same project; uploading every texture again on each
/// edit would leak the previous copies
struct ProjectAssets {
	root: PathBuf,
	manager: AssetManager,
	cooked_at: HashMap<String, SystemTime>,
	surface_shader: Option<String>,
}

impl ProjectAssets {
	fn new(root: &Path) -> Self {
		Self {
			root: root.to_path_buf(),
			manager: AssetManager::from_dir(root.join("target")),
			cooked_at: HashMap::new(),
			surface_shader: None,
		}
	}

	/// Follows `rendering.default_surface_shader` of the project's `mochi.ron`, cooking it when stale.
	fn sync_surface_shader(&mut self) {
		let shader = mochi::project::ProjectConfig::load(&self.root).ok().and_then(|c| c.rendering.default_surface_shader);
		if let Some(shader) = &shader {
			self.cook_source(shader);
		}
		if shader != self.surface_shader {
			self.manager.set_default_surface_shader(shader.clone());
			self.surface_shader = shader;
		}
	}

	fn target_dir(&self) -> PathBuf {
		self.root.join("target")
	}

	fn cooked_mtime(&self, rel: &str) -> Option<SystemTime> {
		std::fs::metadata(self.target_dir().join(rel)).and_then(|m| m.modified()).ok()
	}

	/// Cooks a project file a scene refers to (`models/car.glb`, `prefabs/door.mprefab.ron`) and what it needs, when
	/// stale. Prefabs are cooked with the files they refer to.
	fn cook_source(&self, source: &str) {
		let source = split_label(source).0;
		if source.starts_with("engine://") {
			return;
		}
		if AssetKind::of(source) == Some(AssetKind::Prefab) {
			let Ok(text) = std::fs::read_to_string(self.root.join(source)) else {
				return;
			};
			match Document::from_text(&text) {
				Ok(doc) => {
					self.cook_document_files(&doc);
					self.write(&cooked_path(source), &doc.to_bytes(DocumentKind::Prefab));
				}
				Err(e) => mochi_error!("{source}: {e}"),
			}
			return;
		}
		if !import::is_cookable(source) {
			return;
		}
		for dependency in import::dependencies(&self.root, source) {
			self.cook_source(&dependency);
		}
		let compression = TextureCompression::default();
		if import::is_cooked_current(&self.root, &self.target_dir(), source, compression) {
			return;
		}
		match import::cook(&self.root, source, compression) {
			Ok(files) => files.iter().for_each(|f| self.write(&f.path, &f.bytes)),
			Err(e) => mochi_error!("Failed to cook '{source}': {e}"),
		}
	}

	fn write(&self, cooked: &str, bytes: &[u8]) {
		let out = self.target_dir().join(cooked);
		if let Some(p) = out.parent() {
			let _ = std::fs::create_dir_all(p);
		}
		if let Err(e) = std::fs::write(&out, bytes) {
			mochi_error!("Failed to write {}: {e}", out.display());
		}
	}

	fn cook_document_files(&self, doc: &Document) {
		for (path, _) in mochi::asset::document_files(registry(), doc) {
			self.cook_source(&path);
		}
	}

	/// Builds the runtime parts of new or changed components.
	fn resolve(&mut self, ctx: &mut MochiGpuContext) {
		ctx.engine.device.wait_idle();
		self.manager.resolve(
			ctx.engine.device.as_ref(),
			ctx.engine.alloca.as_ref(),
			ctx.engine.uploader.as_ref(),
			&mut ctx.engine.rendering,
			&mut ctx.engine.scene,
		);
		self.record_loaded();
	}

	/// Frees cached assets whose cooked file changed since they were loaded. The GPU must be idle.
	fn release_changed(&mut self, device: &dyn MochiDevice, rendering: &mut RenderingSystem) {
		let changed: Vec<String> = self
			.manager
			.loaded_paths()
			.into_iter()
			.filter(|p| self.cooked_at.get(p) != self.cooked_mtime(p).as_ref())
			.collect();
		for path in changed {
			self.manager.release(&path, device, rendering);
			self.cooked_at.remove(&path);
		}
	}

	fn record_loaded(&mut self) {
		for path in self.manager.loaded_paths() {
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
	frame_waiting: Arc<AtomicBool>,
) {
	let mut mochi: Option<MochiGpuContext> = None;
	let mut current_size: (u32, u32) = (0, 0);
	let mut yaw_deg: f32 = 25.0;
	let mut pitch_deg: f32 = 20.0;
	let mut distance: f32 = 10.0;
	let mut target: [f32; 3] = [0.0, 0.0, 0.0];
	let mut selected_index: Option<usize> = None;
	let mut overlays = ViewportOverlayOptions::default();
	let mut active = false;
	let mut focused = true;
	let mut is_playing = false;
	let mut is_paused = false;
	let mut step_once = false;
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
		let animating = active && focused && ((is_playing && !is_paused) || particles_animating || exposure_settling);
		let first_cmd = if animating {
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
		let mut pending_scene: Option<(Document, PathBuf)> = None;
		let mut pending_navmesh: Option<Option<Vec<u8>>> = None;
		let mut pending_playing: Option<bool> = None;
		let mut delta_cmds: Vec<RenderCommand> = Vec::new();
		let mut needs_render = animating && !frame_waiting.load(Ordering::Acquire);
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
					scene,
					project_root,
					navmesh_path,
				} => {
					active = true;
					pending_navmesh = Some(
						navmesh_path
							.filter(|_| mochi::nav::scene_nav_settings(&scene).is_some())
							.and_then(|p| std::fs::read(p).ok()),
					);
					pending_scene = Some((*scene, project_root));
					if is_playing {
						is_playing = false;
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
				RenderCommand::SetFocused(focus) => {
					focused = focus;
					needs_render |= focus;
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
				pie_snapshot.clear();
				if let Some(ctx) = mochi.as_mut() {
					ctx.engine.physics.clear();
				}
			}
			continue;
		}

		// Lazily initialize Mochi's separate Vulkan device on the background thread
		if mochi.is_none() {
			let init_root = pending_scene.as_ref().map(|(_, root)| root.as_path());
			match MochiGpuContext::new(init_root) {
				Ok(ctx) => {
					mochi = Some(ctx);
				}
				Err(e) => {
					mochi_error!("Failed to initialize Mochi GPU context: {e}");
					continue;
				}
			}
		}

		let Some(ctx) = mochi.as_mut() else {
			continue;
		};

		// Handle resize & external memory export (OpaqueFd on Unix, OpaqueWin32 / D3D12Resource on Windows)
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
						adapter_luid: ctx.engine.device.adapter_luid(),
					});
					ui_tasks.push_tree(|tree| {
						tree.needs_redraw = true;
					});
					needs_render = true;
				}
				Err(e) => {
					mochi_error!("Failed to create ExportableImage: {e}");
					continue;
				}
			}
		}

		// Full scene load (only when opening a new .mscene.ron file)
		if let Some((doc, root)) = pending_scene {
			ctx.engine.device.wait_idle();
			ctx.engine.physics.clear();
			ctx.engine.scene = Scene::new();
			ctx.entity_map.clear();

			if project_assets.as_ref().is_some_and(|pa| pa.root != root)
				&& let Some(mut old) = project_assets.take()
			{
				old.manager.release_all(ctx.engine.device.as_ref(), &mut ctx.engine.rendering);
			}
			let pa = project_assets.get_or_insert_with(|| ProjectAssets::new(&root));
			pa.sync_surface_shader();
			pa.cook_document_files(&doc);
			pa.release_changed(ctx.engine.device.as_ref(), &mut ctx.engine.rendering);

			for entity in &doc.entities {
				match pa.manager.spawn_entity(entity, None, &mut ctx.engine.scene) {
					Ok(e) => ctx.entity_map.push(e),
					Err(err) => {
						mochi_error!("Failed to spawn entity: {err}");
						let placeholder = ctx.engine.scene.spawn((LocalTransform::default(),));
						ctx.entity_map.push(placeholder);
					}
				}
			}
			ctx.engine.scene.propagate_transforms();
			pa.resolve(ctx);
			let gravity = mochi::ecs::environment::<mochi::physics::PhysicsSettings>(ctx.engine.scene.world()).gravity;
			ctx.engine.physics.set_gravity(gravity);
			needs_render = true;
		}

		if let Some(bytes) = pending_navmesh.take() {
			let nav = bytes.and_then(|b| match mochi::nav::NavMesh::from_bytes(&b) {
				Ok(n) => Some(n),
				Err(e) => {
					mochi_error!("Failed to load navmesh preview: {e}");
					None
				}
			});
			mochi::nav::set_navmesh(&mut ctx.engine.scene, nav);
			needs_render = true;
		}

		// Incremental in-memory ECS delta updates (ZERO disk I/O, ZERO scene reload!)
		for delta in delta_cmds {
			match delta {
				RenderCommand::SetComponent { index, name, value } => {
					let (Some(&entity), Some(info)) = (ctx.entity_map.get(index), registry().get(name)) else {
						continue;
					};
					let world = ctx.engine.scene.world_mut();
					let result = if info.has(world, entity) {
						info.apply(world, entity, &value)
					} else {
						info.insert(world, entity, &value)
					};
					if let Err(e) = result {
						mochi_error!("Component '{name}': {e}");
					}
					if let Some(pa) = project_assets.as_mut() {
						let mut files = Vec::new();
						mochi::asset::asset_paths(&info.type_info(), &value, &mut files);
						for (path, _) in files {
							pa.cook_source(&path);
						}
						pa.resolve(ctx);
					}
					needs_render = true;
				}
				RenderCommand::RemoveComponent { index, name } => {
					if let (Some(&entity), Some(info)) = (ctx.entity_map.get(index), registry().get(name)) {
						info.remove(ctx.engine.scene.world_mut(), entity);
						if let Some(pa) = project_assets.as_mut() {
							pa.resolve(ctx);
						}
						needs_render = true;
					}
				}
				RenderCommand::RestartParticleEmitter { index } => {
					if let Some(&entity) = ctx.entity_map.get(index)
						&& let Ok(mut emitter) = ctx.engine.scene.world_mut().get::<&mut ParticleEmitter>(entity)
					{
						emitter.restart();
						needs_render = true;
					}
				}
				RenderCommand::AddEntity(doc) => {
					let entity = match project_assets.as_mut() {
						Some(pa) => {
							pa.cook_document_files(&Document { entities: vec![(*doc).clone()] });
							let spawned = pa.manager.spawn_entity(&doc, None, &mut ctx.engine.scene);
							let entity = spawned.unwrap_or_else(|_| ctx.engine.scene.spawn((LocalTransform::default(),)));
							pa.resolve(ctx);
							entity
						}
						None => ctx.engine.scene.spawn((LocalTransform::default(),)),
					};
					ctx.entity_map.push(entity);
					needs_render = true;
				}
				RenderCommand::ReplaceEntity { index, entity: doc } if index < ctx.entity_map.len() => {
					let old = ctx.entity_map[index];
					mochi::ecs::despawn_recursive(ctx.engine.scene.world_mut(), old);
					let entity = match project_assets.as_mut() {
						Some(pa) => {
							ctx.engine.device.wait_idle();
							pa.cook_document_files(&Document { entities: vec![(*doc).clone()] });
							pa.release_changed(ctx.engine.device.as_ref(), &mut ctx.engine.rendering);
							let spawned = pa.manager.spawn_entity(&doc, None, &mut ctx.engine.scene);
							let entity = spawned.unwrap_or_else(|e| {
								mochi_error!("Failed to spawn entity: {e}");
								ctx.engine.scene.spawn((LocalTransform::default(),))
							});
							ctx.engine.scene.propagate_transforms();
							pa.resolve(ctx);
							entity
						}
						None => ctx.engine.scene.spawn((LocalTransform::default(),)),
					};
					ctx.entity_map[index] = entity;
					needs_render = true;
				}
				RenderCommand::RemoveEntity { index } if index < ctx.entity_map.len() => {
					let removed = ctx.entity_map.remove(index);
					mochi::ecs::despawn_recursive(ctx.engine.scene.world_mut(), removed);
					needs_render = true;
				}
				RenderCommand::SetNavMesh(bytes) => {
					let nav = bytes.and_then(|b| mochi::nav::NavMesh::from_bytes(&b).ok());
					mochi::nav::set_navmesh(&mut ctx.engine.scene, nav);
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
				pie_snapshot = snapshot_scene_transforms(&ctx.engine.scene);
				ctx.engine.physics.clear();
				ctx.engine.physics.sync(ctx.engine.scene.world());
				reset_scene_particles(&mut ctx.engine.scene);
				is_playing = true;
				last_frame_time = Instant::now();
				needs_render = true;
			} else {
				ctx.engine.physics.clear();
				restore_scene_transforms(&mut ctx.engine.scene, &pie_snapshot);
				pie_snapshot.clear();
				reset_scene_particles(&mut ctx.engine.scene);
				is_playing = false;
				is_paused = false;
				step_once = false;
				needs_render = true;
			}
		}

		if !needs_render || current_size.0 < 2 || current_size.1 < 2 {
			continue;
		}

		let Some(surface) = &ctx.surface else {
			continue;
		};

		let now = Instant::now();
		let time = (now - start_time).as_secs_f32();
		let dt = (now - last_frame_time).as_secs_f32().clamp(0.001, 0.05);
		last_frame_time = now;

		let should_step_physics = is_playing && (!is_paused || step_once);
		let step_dt = if step_once {
			step_once = false;
			ctx.engine.physics.config().fixed_timestep.max(1.0 / 60.0)
		} else {
			dt
		};

		if should_step_physics {
			ctx.engine.step_simulation(
				step_dt,
				StepOptions {
					physics: true,
					scripts: false,
					animations: true,
					particles: true,
					audio: false,
				},
			);
		}

		let yaw = Rad { rad: yaw_deg.to_radians() };
		let pitch = Rad {
			rad: -pitch_deg.to_radians(),
		};
		let rotation = Quat::from_axis_angle(Vec3::new(0.0, 1.0, 0.0), yaw) * Quat::from_axis_angle(Vec3::new(1.0, 0.0, 0.0), pitch);
		let position = Vec3::new(target[0], target[1], target[2]) + rotation * Vec3::new(0.0, 0.0, distance.max(0.5));
		let cam_transform = LocalTransform(Transform {
			translation: position,
			rotation,
			scale: Vec3::ONE,
		});
		let camera = Camera {
			fov_deg: 60.0,
			near: 0.1,
			far: 1000.0,
			clear_color: Vec4::new(0.07, 0.08, 0.11, 1.0),
			..Default::default()
		};

		let render_target = match surface.as_render_target() {
			Ok(rt) => rt,
			Err(e) => {
				mochi_error!("Failed to create render target: {e}");
				continue;
			}
		};

		// Edit mode: always preview (finished autoplay emitters loop); PIE steps particles via step_simulation.
		if !is_playing {
			loop_finished_particle_previews(&mut ctx.engine.scene);
			mochi::rendering::update_particles(ctx.engine.scene.world_mut(), dt);
		}
		particles_animating = ctx
			.engine
			.scene
			.world()
			.query::<&ParticleEmitter>()
			.iter()
			.any(|(_, e)| e.is_alive());
		exposure_settle_until = if !mochi::ecs::environment::<mochi::rendering::ExposureSettings>(ctx.engine.scene.world()).auto {
			None
		} else if had_commands {
			Some(now + EXPOSURE_SETTLE_TIME)
		} else {
			exposure_settle_until
		};
		let selected_entities = selected_index
			.and_then(|i| ctx.entity_map.get(i))
			.map(|&e| model_parts(ctx.engine.scene.world(), e))
			.unwrap_or_default();
		populate_scene_overlays(
			&ctx.engine.scene,
			&selected_entities,
			overlays,
			ctx.engine.rendering.debug_draw_mut(),
		);

		let t_render = Instant::now();
		ctx.engine.render_to_target(
			render_target.as_ref(),
			current_size.0,
			current_size.1,
			Some((&cam_transform, &camera)),
			time,
			dt,
		);
		let cpu_ms = t_render.elapsed().as_secs_f32() * 1000.0;

		// The allocator report walks every live allocation, so it is sampled at a lower rate.
		if vram_sampled_at.is_none_or(|t| t.elapsed() >= Duration::from_millis(500))
			&& let Some(st) = ctx.engine.alloca.get_statistics()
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
		let (forward, shadow) = ctx.engine.rendering.draw_stats();
		*frame_stats.lock().unwrap() = Some(ViewportFrameStats {
			cpu_ms,
			gpu: ctx.engine.rendering.gpu_timings(),
			forward,
			shadow,
			vram_used_mb: vram_mb[0],
			vram_reserved_mb: vram_mb[1],
			vram_buffers_mb: vram_mb[2],
			vram_images_mb: vram_mb[3],
		});

		frame_waiting.store(true, Ordering::Release);
		let _ = event_tx.send(RenderEvent::FrameReady);
		ui_tasks.push_tree(|tree| {
			tree.needs_redraw = true;
		});
	}

	// Project assets own GPU meshes and textures: free them while the device is still alive.
	if let (Some(ctx), Some(mut pa)) = (mochi.as_mut(), project_assets.take()) {
		ctx.engine.device.wait_idle();
		pa.manager.release_all(ctx.engine.device.as_ref(), &mut ctx.engine.rendering);
	}
	drop(project_assets);
	drop(mochi);
}

/// Restarts autoplay emitters and clears the rest (scene start / Play-in-Editor transitions).
fn reset_scene_particles(scene: &mut Scene) {
	for (_entity, emitter) in scene.world_mut().query_mut::<&mut ParticleEmitter>() {
		if emitter.settings.autoplay {
			emitter.restart();
		} else {
			emitter.stop(true);
		}
	}
}


/// Editor preview: one-shot autoplay emitters restart once all their particles have died.
fn loop_finished_particle_previews(scene: &mut Scene) {
	for (_entity, emitter) in scene.world_mut().query_mut::<&mut ParticleEmitter>() {
		if emitter.settings.autoplay && !emitter.is_alive() {
			emitter.restart();
		}
	}
}


/// The entity and the submesh children drawing the rest of its model.
fn model_parts(world: &mochi::ecs::World, entity: Entity) -> Vec<Entity> {
	let mut parts = vec![entity];
	if let Ok(children) = world.get::<&mochi::ecs::Children>(entity) {
		parts.extend(
			children
				.as_slice()
				.iter()
				.copied()
				.filter(|&c| world.satisfies::<&mochi::rendering::SubmeshPart>(c).unwrap_or(false)),
		);
	}
	parts
}


fn snapshot_scene_transforms(scene: &Scene) -> Vec<(Entity, Transform<f32>)> {
	scene
		.world()
		.query::<&LocalTransform>()
		.iter()
		.map(|(entity, tc)| (entity, tc.0))
		.collect()
}


fn restore_scene_transforms(scene: &mut Scene, snapshot: &[(Entity, Transform<f32>)]) {
	for &(entity, tf) in snapshot {
		if let Ok(mut tc) = scene.world_mut().get::<&mut LocalTransform>(entity) {
			tc.0 = tf;
		}
	}
}
