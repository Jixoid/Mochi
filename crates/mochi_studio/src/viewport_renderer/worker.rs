// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use super::*;
use super::assets::ProjectAssets;
use crate::editor::inspector::reflect_ui::registry;


const EXPOSURE_SETTLE_TIME: Duration = Duration::from_secs(4);
/// Indirect light and volumetric fog are the average of several frames.
const LIGHT_SETTLE_TIME: Duration = Duration::from_millis(1500);


pub(super) fn mochi_render_thread_main(
	cmd_rx: Receiver<RenderCommand>,
	event_tx: Sender<RenderEvent>,
	ui_tasks: TaskQueue,
	frame_stats: FrameStatsSlot,
	frame_waiting: Arc<AtomicBool>,
) {
	let mut mochi: Option<MochiGpuContext> = None;
	let mut told_failure = false;
	let mut current_size: (u32, u32) = (0, 0);
	let mut view = crate::editor::state::OrbitCameraState::default().view();
	let mut selected: Vec<usize> = Vec::new();
	let mut overlays = ViewportOverlayOptions::default();
	let mut active = false;
	let mut focused = true;
	let mut game: Option<Game> = None;
	let mut free_view = false;
	let mut is_paused = false;
	let mut step_once = false;
	let start_time = Instant::now();
	let mut last_frame_time = start_time;
	// Live particles and drifting fog keep the viewport animating even outside Play-in-Editor.
	let mut effects_animating = false;
	// Some of the image adapts over several frames: keep redrawing for a while after the last change in edit mode.
	let mut settle_until: Option<Instant> = None;
	let mut vram_sampled_at: Option<Instant> = None;
	let mut vram_mb = [0.0f32; 4];
	let mut project_assets: Option<ProjectAssets> = None;
	let mut masks = picking::Masks::default();
	let mut posed = super::pose::Posed::default();

	loop {
		let settling = settle_until.is_some_and(|t| Instant::now() < t);
		let animating = active && focused && ((game.is_some() && !is_paused) || effects_animating || settling);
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
		let mut pending_play: Option<(bool, Box<dyn FnOnce() + Send>)> = None;
		let mut stop = false;
		let mut delta_cmds: Vec<RenderCommand> = Vec::new();
		let mut needs_render = animating && !frame_waiting.load(Ordering::Acquire);
		let mut shutdown = false;
		let mut repose = false;

		for cmd in batch {
			match cmd {
				RenderCommand::Shutdown => {
					shutdown = true;
					break;
				}
				RenderCommand::Deactivate => {
					active = false;
					needs_render = false;
					stop = true;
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
					stop = true;
					delta_cmds.clear();
				}
				RenderCommand::UpdateCamera(v) => {
					view = v;
					needs_render = true;
				}
				RenderCommand::SetFocused(focus) => {
					focused = focus;
					needs_render |= focus;
				}
				RenderCommand::SetSelection(entities) => {
					selected = entities;
					needs_render = true;
				}
				RenderCommand::SetOverlays(opts) => {
					overlays = opts;
					needs_render = true;
				}
				RenderCommand::Play { scripts, on_exit } => {
					pending_play = Some((scripts, on_exit));
					needs_render = true;
				}
				RenderCommand::Stop => {
					(stop, pending_play) = (true, None);
					needs_render = true;
				}
				RenderCommand::SetFreeView(free) => {
					free_view = free;
					needs_render = true;
				}
				RenderCommand::PoseTimeline(pose) => {
					posed.wanted = pose.map(|p| *p);
					repose = true;
					needs_render = true;
				}
				RenderCommand::GameInput(input) => {
					if let (Some(ctx), Some(_)) = (mochi.as_mut(), &game) {
						give_input(&mut ctx.engine, &input);
					}
				}
				other => {
					delta_cmds.push(other);
				}
			}
		}

		if shutdown {
			break;
		}

		if stop
			&& game.take().is_some()
			&& let (Some(ctx), Some(pa)) = (mochi.as_mut(), project_assets.as_mut())
		{
			end_game(ctx, pa);
			ui_tasks.push_window(|w| w.set_cursor_captured(false));
			(is_paused, step_once, free_view) = (false, false, false);
		}

		if !active {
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
					if !std::mem::replace(&mut told_failure, true) {
						thread::spawn(move || crate::ui_kit::app::show_error("The viewport could not start", &e));
					}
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

		if repose || pending_scene.is_some() || pending_play.is_some() || delta_cmds.iter().any(|c| !matches!(c, RenderCommand::Pick { .. })) {
			posed.restore(ctx.engine.scene.world_mut());
		}

		// Full scene load (only when opening a new .mscene.ron file)
		if let Some((doc, root)) = pending_scene {
			ctx.engine.device.wait_idle();
			ctx.engine.physics.clear();
			ctx.engine.scene = Scene::new();
			posed.forget();
			ctx.entity_map.clear();

			if project_assets.as_ref().is_some_and(|pa| pa.root() != root)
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
			pa.resolve(&mut ctx.engine);
			ctx.engine.rendering.redraw_sub_viewports();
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
						pa.resolve(&mut ctx.engine);
					}
					needs_render = true;
				}
				RenderCommand::RemoveComponent { index, name } => {
					if let (Some(&entity), Some(info)) = (ctx.entity_map.get(index), registry().get(name)) {
						info.remove(ctx.engine.scene.world_mut(), entity);
						if let Some(pa) = project_assets.as_mut() {
							pa.resolve(&mut ctx.engine);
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
							pa.resolve(&mut ctx.engine);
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
							pa.resolve(&mut ctx.engine);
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
				RenderCommand::Pick { origin, dir, reply } => {
					ctx.engine.scene.propagate_transforms();
					let root = project_assets.as_ref().map(|pa| pa.root().to_path_buf());
					reply(picking::pick(ctx.engine.scene.world(), &ctx.entity_map, origin, dir, &mut |file, at| {
						root.as_ref().is_none_or(|root| masks.is_solid(root, file, at))
					}));
				}
				RenderCommand::SetPlayPaused(paused) => {
					is_paused = paused;
					needs_render = true;
				}
				RenderCommand::StepPlayFrame if game.is_some() => {
					step_once = true;
					needs_render = true;
				}
				_ => {}
			}
		}

		if let Some((scripts, on_exit)) = pending_play
			&& game.is_none()
			&& let Some(pa) = project_assets.as_mut()
		{
			std::mem::swap(&mut ctx.engine.assets, &mut pa.manager);
			let mut config = ProjectConfig::load(pa.root()).unwrap_or_else(|_| ctx.engine.config.clone());
			(config.rhi, config.phi, config.ahi) = (ctx.engine.config.rhi.clone(), ctx.engine.config.phi.clone(), ctx.engine.config.ahi.clone());
			ctx.engine.begin_game(config);
			reset_scene_particles(&mut ctx.engine.scene);
			game = Some(Game {
				scripts,
				on_exit: Some(on_exit),
				#[cfg(not(target_os = "android"))]
				gamepads: Gamepads::new(),
			});
			last_frame_time = Instant::now();
			needs_render = true;
		}

		if game.is_none()
			&& posed.show(ctx.engine.scene.world_mut())
			&& let (Some(pa), Some(pose)) = (project_assets.as_mut(), &posed.wanted)
		{
			let files = pose.timeline.files();
			files.iter().for_each(|f| pa.cook_source(f));
			if !files.is_empty() {
				pa.resolve(&mut ctx.engine);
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

		if let Some(game) = game.as_mut().filter(|_| !is_paused || step_once) {
			let step_dt = if step_once { ctx.engine.physics.config().fixed_timestep.max(1.0 / 60.0) } else { dt };
			step_once = false;
			#[cfg(not(target_os = "android"))]
			game.gamepads.poll(&mut ctx.engine.input);
			let size = (current_size.0 as f32, current_size.1 as f32);
			ctx.engine.script.link_mut().status.screen_size = size;
			let outcome = ctx.engine.step_simulation(step_dt, StepOptions { scripts: game.scripts, ..StepOptions::all() });
			ctx.engine.input.reset_frame();
			if let Some(captured) = outcome.cursor_captured {
				set_captured(&mut ctx.engine, captured);
				ui_tasks.push_window(move |w| w.set_cursor_captured(captured));
			}
			if outcome.exit_requested
				&& let Some(on_exit) = game.on_exit.take()
			{
				on_exit();
			}
		}

		let through_game = game.is_some() && !free_view && mochi::rendering::active_camera(ctx.engine.scene.world()).is_some();
		let (cam_transform, camera) = view.camera(flat_depth(ctx.engine.scene.world()));

		let render_target = match surface.as_render_target() {
			Ok(rt) => rt,
			Err(e) => {
				mochi_error!("Failed to create render target: {e}");
				continue;
			}
		};

		// The game steps its own particles.
		if game.is_none() {
			loop_finished_particle_previews(&mut ctx.engine.scene);
			mochi::rendering::update_particles(ctx.engine.scene.world_mut(), dt);
		}
		let world = ctx.engine.scene.world();
		let fog = mochi::ecs::environment::<FogSettings>(world);
		let volumetric = fog.enabled && fog.volumetric;
		effects_animating = world.query::<&ParticleEmitter>().iter().any(|(_, e)| e.is_alive())
			|| (volumetric && world.query::<&FogVolume>().iter().any(|(_, v)| v.noise_strength > 0.0 && v.wind != Vec3::ZERO));
		if had_commands {
			if game.is_none() {
				ctx.engine.rendering.redraw_sub_viewports();
			}
			let adapts = volumetric
				|| world.query::<&SubViewport>().iter().next().is_some()
				|| mochi::ecs::environment::<GlobalIlluminationSettings>(world).mode != GiMode::Off;
			let exposed = mochi::ecs::environment::<mochi::rendering::ExposureSettings>(world).auto;
			settle_until = match (exposed, adapts) {
				(true, _) => Some(now + EXPOSURE_SETTLE_TIME),
				(false, true) => Some(now + LIGHT_SETTLE_TIME),
				(false, false) => None,
			};
		}
		let selected_entities: Vec<Entity> = selected
			.iter()
			.filter_map(|&i| ctx.entity_map.get(i))
			.flat_map(|&e| model_parts(ctx.engine.scene.world(), e))
			.collect();
		let debug = ctx.engine.rendering.debug_draw_mut();
		let icon_px = 40.0 / current_size.1.max(1) as f32;
		let icons = crate::scene_overlays::IconView {
			eye: cam_transform.translation,
			scale: icon_px * if view.flat { camera.ortho_height } else { 2.0 * (FOV_DEG.to_radians() * 0.5).tan() },
			flat: view.flat,
		};
		if through_game {
			debug.draw_grid = false;
		} else {
			populate_scene_overlays(&ctx.engine.scene, &selected_entities, overlays, icons, debug);
			picking::outline_selection(ctx.engine.scene.world(), &selected_entities, debug);
		}
		if view.flat && !through_game {
			debug.draw_grid = false;
			if overlays.show_grid {
				crate::scene_overlays::flat_grid(view.target, camera.ortho_height, current_size, debug);
			}
		}

		let t_render = Instant::now();
		ctx.engine.render_to_target(
			render_target.as_ref(),
			current_size.0,
			current_size.1,
			(!through_game).then_some((&cam_transform, &camera)),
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

	if let (Some(_), Some(ctx), Some(pa)) = (game.take(), mochi.as_mut(), project_assets.as_mut()) {
		end_game(ctx, pa);
	}
	// Project assets own GPU meshes and textures: free them while the device is still alive.
	if let (Some(ctx), Some(mut pa)) = (mochi.as_mut(), project_assets.take()) {
		ctx.engine.device.wait_idle();
		pa.manager.release_all(ctx.engine.device.as_ref(), &mut ctx.engine.rendering);
	}
	drop(project_assets);
	drop(mochi);
}

/// The game that Play runs in the viewport.
struct Game {
	scripts: bool,
	on_exit: Option<Box<dyn FnOnce() + Send>>,
	#[cfg(not(target_os = "android"))]
	gamepads: Gamepads,
}

fn end_game(ctx: &mut MochiGpuContext, assets: &mut ProjectAssets) {
	ctx.engine.device.wait_idle();
	ctx.engine.end_game();
	std::mem::swap(&mut ctx.engine.assets, &mut assets.manager);
}

fn set_captured(engine: &mut Engine, captured: bool) {
	engine.input.set_cursor_captured(captured);
	engine.script.link_mut().status.cursor_captured = captured;
}

fn give_input(engine: &mut Engine, input: &GameInput) {
	match input {
		GameInput::Window(event) => engine.input.handle_window_event(event),
		GameInput::Device(event) => engine.input.handle_device_event(event),
		GameInput::Captured(captured) => set_captured(engine, *captured),
		GameInput::Released => {
			set_captured(engine, false);
			engine.input.release_all();
		}
	}
}

/// How far from the XY plane the 2D view looks from: as far as the scene's own 2D camera, so that fog is the same.
fn flat_depth(world: &mochi::ecs::World) -> f32 {
	let mut cameras = world.query::<(&LocalTransform, &Camera)>();
	let flat = cameras.iter().find(|(_, (_, c))| c.projection == mochi::rendering::Projection::Orthographic);
	flat.map_or(100.0, |(_, (at, _))| at.translation.z.clamp(1.0, 500.0))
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
		if emitter.settings.autoplay && !emitter.is_triggered() && !emitter.is_alive() {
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
