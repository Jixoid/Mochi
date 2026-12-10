// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


pub mod backends;
pub mod config;

use std::sync::Arc;
use std::time::Instant;
use winit::application::ApplicationHandler;
use winit::event::{DeviceEvent, DeviceId, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::WindowId;
use mochi_asset::AssetManager;
use mochi_audio::AudioSystem;
use mochi_display::Display;
use mochi_rendering::RenderingSystem;
use mochi_rhi::{self as rhi, Allocator, CommandManager, Device, DeviceOptions, PipelineManager, Uploader};
use mochi_scene::Scene;
use mochi_script::ScriptSystem;
use mochi_phi::{PhysicsConfig, PhysicsWorld};
use mochi_except::*;

pub use backends::*;
pub use config::*;
pub use mochi_input::*;


#[derive(Default)]
struct FrameBudget {
	phys_step_ns: u64,
	phys_sync_ns: u64,
	phys_synced_bodies: u32,
	script_ns: u64,
	audio_ns: u64,
	render_ns: u64,
	acquire_ns: u64,
	present_ns: u64,
	total_ns: u64,
	samples: u32,
	forward_draws: mochi_rendering::DrawStats,
	shadow_draws: mochi_rendering::DrawStats,
	gpu: mochi_rendering::GpuPassTimings,
	vram: Option<rhi::AllocatorStatisticsHelper>,
}

impl FrameBudget {
	fn flush_and_log(&mut self, fps: u32) {
		if self.samples == 0 {
			return;
		}
		let n = self.samples as f64;
		let to_ms = |ns: u64| (ns as f64 / n) / 1_000_000.0;
		eprintln!(
			"Frame budget ({fps} FPS): total={:.2}ms | phys_step={:.2}ms | phys_sync={:.3}ms ({} bodies) | script={:.2}ms | audio={:.3}ms | render={:.2}ms | draws={}/{} inst, shadow={}/{} inst",
			to_ms(self.total_ns),
			to_ms(self.phys_step_ns),
			to_ms(self.phys_sync_ns),
			self.phys_synced_bodies,
			to_ms(self.script_ns),
			to_ms(self.audio_ns),
			to_ms(self.render_ns),
			self.forward_draws.draw_calls,
			self.forward_draws.instances,
			self.shadow_draws.draw_calls,
			self.shadow_draws.instances,
		);
		let sync_submits = rhi::SYNC_SUBMITS.swap(0, std::sync::atomic::Ordering::Relaxed);
		eprintln!(
			"  CPU render {:.2}ms = acquire wait {:.2}ms + present {:.2}ms + record {:.2}ms | blocking submits/s={sync_submits}",
			to_ms(self.render_ns),
			to_ms(self.acquire_ns),
			to_ms(self.present_ns),
			to_ms(self.render_ns.saturating_sub(self.acquire_ns + self.present_ns)),
		);
		if let Some(st) = &self.vram {
			eprintln!(
				"  VRAM used {:.0} MiB / reserved {:.0} MiB (buffers {:.0} MiB, images {:.0} MiB)",
				st.used_vram as f64 / 1048576.0,
				st.total_vram as f64 / 1048576.0,
				st.live_buffer_size as f64 / 1048576.0,
				st.live_image2_size as f64 / 1048576.0
			);
		}
		let passes: Vec<String> = mochi_rendering::GpuPass::ALL
			.iter()
			.map(|p| format!("{}={:.2}", p.label(), self.gpu.get(*p)))
			.collect();
		eprintln!("  GPU {:.2}ms | {}", self.gpu.total_ms, passes.join(" | "));
		*self = Self::default();
	}
}


type SetupSceneFn = Box<dyn FnOnce(&mut Scene, &dyn rhi::Allocator, &dyn rhi::Uploader, &mut RenderingSystem)>;

pub struct EngineApp {
	// WIN
	title: String,
	width: u32,
	height: u32,
	start_time: Instant,
	last_frame_time: Option<Instant>,
	fps_timer: Instant,
	real_fps_counter: u32,
	display_fps_counter: u32,
	last_real_fps: u32,
	last_display_fps: u32,
	frame_count: u64,
	hitstop_remaining: f32,
	fixed_accumulator: f32,
	budget: FrameBudget,
	profile_enabled: bool,
	idle_cb: Option<Box<dyn FnMut(f32)>>,
	setup_cb: Option<SetupSceneFn>,

	// RHI
	pub device: Arc<dyn rhi::Device>,
	pub alloca: Arc<dyn rhi::Allocator>,
	uploader: Arc<dyn rhi::Uploader>,

	// PHI
	physics: PhysicsWorld,

	// SYS
	rendering: RenderingSystem,
	pub assets: AssetManager,
	pub audio: AudioSystem,
	audio_clip_cache: std::collections::HashMap<String, Arc<mochi_audio::AudioClip>>,
	pub script: ScriptSystem,

	pub input: Input,
	pub display: Option<Display>,
	pub scene: Scene,
	pub config: ProjectConfig,
}

impl EngineApp {
	pub fn from_config(config: ProjectConfig) -> Self {
		let assets = AssetManager::from_dir(config.root_dir.join("target"));
		Self::from_config_with_assets(config, assets)
	}

	pub fn from_pak(pak_paths: &[std::path::PathBuf], configure: impl FnOnce(&mut ProjectConfig)) -> Result<Self, String> {
		let assets = AssetManager::from_pak_files(pak_paths).map_err(|e| format!("failed to load mpak archive: {e}"))?;
		Self::from_pak_assets(assets, configure)
	}

	pub fn from_pak_bytes(buffer: Vec<u8>, configure: impl FnOnce(&mut ProjectConfig)) -> Result<Self, String> {
		let assets = AssetManager::from_pak_bytes(buffer).map_err(|e| format!("failed to load mpak bytes: {e}"))?;
		Self::from_pak_assets(assets, configure)
	}

	fn from_pak_assets(assets: AssetManager, configure: impl FnOnce(&mut ProjectConfig)) -> Result<Self, String> {
		let config_bytes = assets
			.read_bytes("mochi.ron")
			.map_err(|e| format!("failed to read 'mochi.ron' from mpak: {e}"))?;
		let config_str = std::str::from_utf8(&config_bytes).map_err(|e| format!("invalid UTF-8 in mochi.ron: {e}"))?;
		let mut config = ProjectConfig::from_ron_str(config_str)?;
		configure(&mut config);
		Ok(Self::from_config_with_assets(config, assets))
	}

	fn from_config_with_assets(config: ProjectConfig, assets: AssetManager) -> Self {
		let (rhi, phi, ahi) = {
			let rhi = backends::select_rhi_builder(config.rhi.as_deref());
			mochi_log!("RHI backend selected: {}", rhi.id);

			let phi = backends::select_phi_builder(config.phi.as_deref());
			mochi_log!("PHI backend selected: {}", phi.id);

			let ahi = backends::select_ahi_builder(config.ahi.as_deref());
			mochi_log!("AHI backend selected: {}", ahi.id);

			(rhi, phi, ahi)
		};


		// RHI
		let (device, alloca, pipemng, cmdmng, uploader) = {
			let device: Arc<dyn Device> = rhi
				.builder
				.build(
					"Mochi Engine",
					0,
					1,
					0,
					DeviceOptions {
						validation: config.rendering.validation,
					},
				)
				.expect("RHI: failed to initialize device")
				.into();

			let alloca: Arc<dyn Allocator> = device.create_allocator().expect("RHI: failed to initialize allocator").into();

			let pipemng: Arc<dyn PipelineManager> = device
				.create_pipeline_manager()
				.expect("RHI: failed to initialize pipeline manager")
				.into();

			let cmdmng: Arc<dyn CommandManager> = device
				.create_command_manager()
				.expect("RHI: failed to initialize command manager")
				.into();

			let uploader: Arc<dyn Uploader> = device
				.create_uploader(alloca.clone(), cmdmng.clone())
				.expect("RHI: failed to initialize upload manager")
				.into();


			device.init_descriptor_heap(alloca.as_ref());

			(device, alloca, pipemng, cmdmng, uploader)
		};

		// PHI
		let physics = {
			PhysicsWorld::new(phi.builder.as_ref(), PhysicsConfig::default())
				.unwrap_or_else(|err| mochi_panic!("PHI: failed to initialize: {err}"))
		};

		// AHI
		let audio = {
			AudioSystem::new(ahi.builder.as_ref(), "Mochi Audio", 0, 1, 0).unwrap_or_else(|err| mochi_panic!("AHI: failed to initialize: {err}"))
		};


		// SYS
		let gpu = mochi_rhi::GpuContext::from_parts(device.clone(), alloca.clone(), pipemng.clone(), cmdmng.clone(), uploader.clone());
		let rendering = RenderingSystem::new(gpu).expect("failed to create RenderingSystem");
		let script = ScriptSystem::new();

		let input = Input::new();
		let profile_enabled = std::env::var("MOCHI_PROFILE")
			.map(|v| matches!(v.as_str(), "1" | "true" | "TRUE" | "yes" | "on"))
			.unwrap_or(false);

		Self {
			// WIN
			title: config.window.title.clone(),
			width: config.window.width,
			height: config.window.height,
			start_time: Instant::now(),

			// RHI
			device,
			alloca,
			uploader,

			// PHI
			physics,

			// SYS
			rendering,
			assets,
			audio,
			audio_clip_cache: std::collections::HashMap::new(),
			script,

			input,
			display: None,
			scene: Scene::new(),
			config,
			last_frame_time: None,
			fps_timer: Instant::now(),
			real_fps_counter: 0,
			display_fps_counter: 0,
			last_real_fps: 0,
			last_display_fps: 0,
			frame_count: 0,
			hitstop_remaining: 0.0,
			fixed_accumulator: 0.0,
			budget: FrameBudget::default(),
			profile_enabled,
			idle_cb: None,
			setup_cb: None,
		}
	}

	pub fn set_idle<F: FnMut(f32) + 'static>(&mut self, cb: F) {
		self.idle_cb = Some(Box::new(cb));
	}

	fn register_scene_physics(physics: &mut PhysicsWorld, scene: &mut Scene) {
		let mut body_count = 0usize;
		for (_entity, (transform, rb)) in scene
			.world_mut()
			.query_mut::<(&mochi_scene::TransformComponent, &mut mochi_scene::RigidBodyComponent)>()
		{
			if rb.handle.is_valid() {
				continue;
			}
			rb.def.position = transform.0.translation;
			rb.def.rotation = transform.0.rotation;
			if let Ok(handle) = physics.create_body(&rb.def) {
				rb.handle = handle;
				body_count += 1;
			}
		}

		let mut collider_count = 0usize;
		for (_entity, (rb, col)) in scene
			.world_mut()
			.query_mut::<(&mochi_scene::RigidBodyComponent, &mut mochi_scene::ColliderComponent)>()
		{
			if rb.handle.is_valid()
				&& !col.handle.is_valid()
				&& let Ok(col_handle) = physics.add_collider(rb.handle, &col.def)
			{
				col.handle = col_handle;
				collider_count += 1;
			}
		}

		let mut name_to_body = std::collections::HashMap::new();
		for (_entity, (name, rb)) in scene
			.world()
			.query::<(&mochi_scene::NameComponent, &mochi_scene::RigidBodyComponent)>()
			.iter()
		{
			if rb.handle.is_valid() {
				name_to_body.insert(name.0.clone(), rb.handle);
			}
		}

		let mut spring_count = 0usize;
		for (_entity, (rb, springs)) in scene
			.world_mut()
			.query_mut::<(&mochi_scene::RigidBodyComponent, &mut mochi_scene::SpringJointsComponent)>()
		{
			if !rb.handle.is_valid() {
				continue;
			}
			for joint in &mut springs.joints {
				if joint.handle.is_valid() {
					continue;
				}
				if let Some(&target_body) = name_to_body.get(&joint.target_entity_name) {
					let def = mochi_phi::SpringJointDef {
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
						spring_count += 1;
					} else {
						mochi_warn!(
							"Failed to add spring joint between {:?} and '{}'",
							rb.handle,
							joint.target_entity_name
						);
					}
				} else {
					mochi_warn!(
						"Target entity '{}' for spring joint not found or has no rigid body",
						joint.target_entity_name
					);
				}
			}
		}

		if body_count > 0 || collider_count > 0 || spring_count > 0 {
			mochi_log!("PHI: registered {body_count} bodies, {collider_count} colliders, {spring_count} spring joints");
		}
	}
}

impl ApplicationHandler for EngineApp {
	fn resumed(&mut self, event_loop: &ActiveEventLoop) {
		if self.display.is_none() {
			match Display::new(
				event_loop,
				self.device.as_ref(),
				&self.title,
				self.width,
				self.height,
				self.config.window.vsync,
			) {
				Ok(display) => {
					if let (rendering, Some(target)) = (&mut self.rendering, display.render_target(0)) {
						rendering.init_pipeline(
							target.color_formats().first().copied().unwrap_or(mochi_rhi::Format::Undefined),
							target.depth_format().unwrap_or(mochi_rhi::Format::Undefined),
							display.msaa_samples(),
						);

						if let Some(cb) = self.setup_cb.take() {
							cb(&mut self.scene, self.alloca.as_ref(), self.uploader.as_ref(), rendering);
						}
						let start_scene_rel = self
							.config
							.scene
							.start_scene
							.strip_suffix(".ron")
							.unwrap_or(&self.config.scene.start_scene)
							.to_string();
						if start_scene_rel.is_empty() {
							Self::register_scene_physics(&mut self.physics, &mut self.scene);
						} else {
							match self.assets.load_scene(
								&start_scene_rel,
								self.device.as_ref(),
								self.alloca.as_ref(),
								self.uploader.as_ref(),
								rendering,
								&mut self.scene,
							) {
								Ok(scene_data) => {
									mochi_log!("Loaded compiled scene '{}' from '{}'", scene_data.name, start_scene_rel);
									self.physics.set_gravity(mochi_math::Vec3::new(
										scene_data.settings.gravity[0],
										scene_data.settings.gravity[1],
										scene_data.settings.gravity[2],
									));
									Self::register_scene_physics(&mut self.physics, &mut self.scene);
								}
								Err(err) => {
									mochi_error!("Could not load scene '{start_scene_rel}': {err}");
								}
							}
						}
					}
					display.request_redraw();
					let win_size = display.window().inner_size();
					self.input.set_viewport_size(win_size.width as f32, win_size.height as f32);
					self.input.set_cursor_captured(false);
					mochi_script::api::set_current_cursor_captured(false);
					self.display = Some(display);
					mochi_log!("Display and Swapchain attached successfully");
				}
				Err(err) => {
					mochi_error!("Failed to initialize display: {err}");
					event_loop.exit();
				}
			}
		}
	}

	fn device_event(&mut self, _event_loop: &ActiveEventLoop, _device_id: DeviceId, event: DeviceEvent) {
		self.input.handle_device_event(&event);
	}

	fn window_event(&mut self, event_loop: &ActiveEventLoop, _window_id: WindowId, event: WindowEvent) {
		self.input.handle_window_event(&event);

		match event {
			WindowEvent::Focused(focused) => {
				if !focused && let Some(display) = &self.display {
					display.set_cursor_captured(false);
					self.input.set_cursor_captured(false);
					mochi_script::api::set_current_cursor_captured(false);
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
				let dt = self.last_frame_time.map_or(0.016, |t| (now - t).as_secs_f32());
				self.last_frame_time = Some(now);
				let time = self.start_time.elapsed().as_secs_f32();

				let is_fg_present = self.rendering.is_frame_gen_present_phase();

				if !is_fg_present {
					if let Some(cb) = &mut self.idle_cb {
						cb(dt);
					}

					let req_hitstop = mochi_script::api::take_requested_hitstop();
					if req_hitstop > 0.0 {
						self.hitstop_remaining = self.hitstop_remaining.max(req_hitstop);
					}
					let hitstop_active = if self.hitstop_remaining > 0.0 {
						self.hitstop_remaining = (self.hitstop_remaining - dt).max(0.0);
						true
					} else {
						false
					};
					mochi_script::api::set_hitstop_active(hitstop_active);

					let time_scale = mochi_script::api::current_time_scale();
					let sim_dt = if hitstop_active { 0.0 } else { dt.min(0.1) * time_scale };

					let fixed_dt = self.physics.config().fixed_timestep;
					let max_substeps = self.physics.config().max_substeps;
					if sim_dt > 0.0 && fixed_dt > 0.0 {
						self.fixed_accumulator += sim_dt;
						let mut steps = 0u32;
						while self.fixed_accumulator >= fixed_dt && steps < max_substeps {
							let t_script = Instant::now();
							let assets = &self.assets;
							self
								.script
								.fixed_update(&mut self.scene, &mut self.physics, &self.input, fixed_dt, time, |rel| {
									assets.read_bytes(rel).ok()
								});
							self.budget.script_ns += t_script.elapsed().as_nanos() as u64;

							let t_phys = Instant::now();
							self.physics.step_direct(fixed_dt);
							self.budget.phys_step_ns += t_phys.elapsed().as_nanos() as u64;

							let t_ev = Instant::now();
							self
								.script
								.dispatch_physics_events(&mut self.scene, &mut self.physics, &self.input, time);
							self.budget.script_ns += t_ev.elapsed().as_nanos() as u64;

							self.fixed_accumulator -= fixed_dt;
							steps += 1;
						}
						if steps >= max_substeps {
							self.fixed_accumulator = 0.0;
						}
					}

					let t_sync = Instant::now();
					let mut synced_bodies = 0u32;
					for (_entity, (transform, rb)) in self
						.scene
						.world_mut()
						.query_mut::<(&mut mochi_scene::TransformComponent, &mochi_scene::RigidBodyComponent)>()
					{
						if rb.handle.is_valid()
							&& rb.def.body_type == mochi_phi::BodyType::Dynamic
							&& let Ok((pos, rot)) = self.physics.body_transform(rb.handle)
						{
							transform.0.translation = pos;
							transform.0.rotation = rot;
							synced_bodies += 1;
						}
					}
					self.budget.phys_sync_ns += t_sync.elapsed().as_nanos() as u64;
					self.budget.phys_synced_bodies = synced_bodies;

					// Execute QW scripts on active entities (unscaled dt so camera/HUD/input stay responsive during hitstop)
					if let Some(display) = &self.display {
						let sz = display.window().inner_size();
						mochi_script::api::set_hud_screen_size(sz.width as f32, sz.height as f32);
					}
					let t_script = Instant::now();
					let assets = &self.assets;
					self
						.script
						.update(&mut self.scene, &mut self.physics, &self.input, dt, time, |rel| {
							assets.read_bytes(rel).ok()
						});
					self.scene.update_animations(sim_dt);
					self.scene.update_particles(sim_dt);
					self.budget.script_ns += t_script.elapsed().as_nanos() as u64;

					// Built-in Android dual-zone touch camera controls when no camera script is driving it:
					// Left half = move (forward/backward/strafe), Right half = look (yaw/pitch)
					#[cfg(target_os = "android")]
					if let Some((cam_entity, _, _)) = self.scene.active_camera()
						&& !self.script.has_active_loaded_script(&self.scene, cam_entity)
					{
						let (move_right, move_forward) = self.input.touch_move_axis();
						let (look_dx, look_dy) = self.input.touch_look_delta();
						if (move_right.abs() > 1e-4 || move_forward.abs() > 1e-4 || look_dx.abs() > 1e-4 || look_dy.abs() > 1e-4)
							&& let Ok(mut tf) = self.scene.world_mut().get::<&mut mochi_scene::TransformComponent>(cam_entity)
						{
							if look_dx.abs() > 1e-4 || look_dy.abs() > 1e-4 {
								let sensitivity = 0.0045_f32;
								let yaw =
									mochi_math::Quat::from_axis_angle(mochi_math::Vec3::new(0.0, 1.0, 0.0), mochi_math::Rad::new(-look_dx * sensitivity));
								let r1 = (yaw * tf.rotation).normalize();
								let local_right = r1 * mochi_math::Vec3::new(1.0, 0.0, 0.0);
								let pitch = mochi_math::Quat::from_axis_angle(local_right, mochi_math::Rad::new(-look_dy * sensitivity));
								let candidate = (pitch * r1).normalize();
								// Clamp vertical look to avoid flipping past straight up/down
								let cand_up = candidate * mochi_math::Vec3::new(0.0, 1.0, 0.0);
								tf.rotation = if cand_up.y > 0.05 { candidate } else { r1 };
							}
							if move_right.abs() > 1e-4 || move_forward.abs() > 1e-4 {
								let speed = 6.0_f32 * dt;
								let forward = tf.rotation * mochi_math::Vec3::new(0.0, 0.0, -1.0);
								let right = tf.rotation * mochi_math::Vec3::new(1.0, 0.0, 0.0);
								tf.translation += forward * (move_forward * speed) + right * (move_right * speed);
							}
						}
					}

					for req in mochi_script::api::take_requested_sounds() {
						let clip = if let Some(cached) = self.audio_clip_cache.get(&req.path) {
							Some(Arc::clone(cached))
						} else {
							let decoded = self
								.assets
								.read_bytes(&req.path)
								.ok()
								.and_then(|bytes| mochi_audio::AudioClip::from_memory(&bytes).ok())
								.or_else(|| {
									let disk_path = self.config.resolve_path(&req.path);
									mochi_audio::AudioClip::from_file(&disk_path).ok()
								});
							if let Some(c) = decoded {
								let arc = Arc::new(c);
								self.audio_clip_cache.insert(req.path.clone(), Arc::clone(&arc));
								Some(arc)
							} else {
								mochi_warn!("mochi_play_sound: failed to load audio clip '{}'", req.path);
								None
							}
						};
						if let Some(clip) = clip {
							if let Some(pos) = req.position {
								self.audio.play_one_shot_3d(clip, pos, req.volume);
							} else {
								self.audio.play_one_shot(clip, req.volume);
							}
						}
					}
				}

				if let Some(req_captured) = mochi_script::api::take_requested_cursor_capture()
					&& let Some(display) = &self.display
				{
					display.set_cursor_captured(req_captured);
					self.input.set_cursor_captured(req_captured);
					mochi_script::api::set_current_cursor_captured(req_captured);
				}

				if mochi_script::api::take_requested_exit() {
					mochi_log!("Exit requested by script, shutting down");
					event_loop.exit();
					return;
				}

				let mut title_dirty = false;

				if let Some(req_aa) = mochi_script::api::take_requested_aa_mode() {
					if let Some(display) = &mut self.display {
						self.rendering.set_aa_mode(display, req_aa);
						mochi_script::api::set_current_aa_mode(req_aa);
						mochi_script::api::set_current_msaa(req_aa.msaa_samples());
						title_dirty = true;
					}
				} else if let Some(req_msaa) = mochi_script::api::take_requested_msaa()
					&& let Some(display) = &mut self.display
				{
					self.rendering.set_msaa(display, req_msaa);
					mochi_script::api::set_current_msaa(req_msaa);
					title_dirty = true;
				}

				if let Some(req_fg) = mochi_script::api::take_requested_frame_gen()
					&& let Some(display) = &mut self.display
				{
					self.rendering.set_frame_generation(display, req_fg);
					mochi_script::api::set_current_frame_gen(req_fg);
					title_dirty = true;
				}

				for req_pp in mochi_script::api::take_requested_post_process() {
					match req_pp {
						mochi_script::api::PostProcessRequest::Tonemapper(t) => self.scene.post_process_mut().tonemapper = t,
						mochi_script::api::PostProcessRequest::Exposure(e) => self.scene.post_process_mut().exposure = e,
						mochi_script::api::PostProcessRequest::Bloom {
							enabled,
							threshold,
							intensity,
						} => {
							let pp = self.scene.post_process_mut();
							pp.bloom_enabled = enabled;
							pp.bloom_threshold = threshold;
							pp.bloom_intensity = intensity;
						}
						mochi_script::api::PostProcessRequest::ColorGrading {
							contrast,
							saturation,
							temperature,
							tint,
						} => {
							let pp = self.scene.post_process_mut();
							pp.contrast = contrast;
							pp.saturation = saturation;
							pp.temperature = temperature;
							pp.tint = tint;
						}
						mochi_script::api::PostProcessRequest::Vignette { intensity, smoothness } => {
							let pp = self.scene.post_process_mut();
							pp.vignette_intensity = intensity;
							pp.vignette_smoothness = smoothness;
						}
						mochi_script::api::PostProcessRequest::SkyMode(mode) => self.scene.sky_mut().mode = mode,
						mochi_script::api::PostProcessRequest::IblIntensity(i) => self.scene.sky_mut().ibl_intensity = i,
						mochi_script::api::PostProcessRequest::SkyRotation(deg) => self.scene.sky_mut().rotation_deg = deg,
						mochi_script::api::PostProcessRequest::SunAngles {
							elevation_deg,
							azimuth_deg,
						} => {
							let sky = self.scene.sky_mut();
							sky.sync_with_directional_light = false;
							sky.sun_elevation_deg = elevation_deg;
							sky.sun_azimuth_deg = azimuth_deg;
						}
						mochi_script::api::PostProcessRequest::Ssao {
							enabled,
							radius,
							intensity,
						} => {
							let pp = self.scene.post_process_mut();
							pp.ssao_enabled = enabled;
							pp.ssao_radius = radius;
							pp.ssao_intensity = intensity;
						}
						mochi_script::api::PostProcessRequest::Fog {
							enabled,
							density,
							height_falloff,
							base_height,
						} => {
							let fog = self.scene.fog_mut();
							fog.enabled = enabled;
							fog.density = density;
							fog.height_falloff = height_falloff;
							fog.base_height = base_height;
						}
						mochi_script::api::PostProcessRequest::FogColor(color) => {
							self.scene.fog_mut().color = color;
						}
						mochi_script::api::PostProcessRequest::AutoExposure { enabled, min_ev, max_ev } => {
							let pp = self.scene.post_process_mut();
							pp.auto_exposure_enabled = enabled;
							pp.auto_exposure_min_ev = min_ev;
							pp.auto_exposure_max_ev = max_ev;
						}
					}
				}

				for scene_op in mochi_script::api::take_requested_scene_ops() {
					match scene_op {
						mochi_script::api::SceneRequest::SpawnPrefab {
							path,
							position,
							rotation,
						} => {
							let pos = mochi_math::Vec3::new(position[0], position[1], position[2]);
							let rot = mochi_math::Quat::new(rotation[0], rotation[1], rotation[2], rotation[3]);
							match self.assets.instantiate_prefab(
								&path,
								pos,
								rot,
								self.device.as_ref(),
								self.alloca.as_ref(),
								self.uploader.as_ref(),
								&mut self.rendering,
								&mut self.scene,
							) {
								Ok((_root, _spawned)) => {
									Self::register_scene_physics(&mut self.physics, &mut self.scene);
								}
								Err(err) => {
									mochi_error!("Could not spawn prefab '{path}': {err}");
								}
							}
						}
						mochi_script::api::SceneRequest::LoadScene(path) => {
							let scene_rel = path.strip_suffix(".ron").unwrap_or(&path).to_string();
							self.device.wait_idle();
							let handles: Vec<_> = self
								.scene
								.world()
								.query::<&mochi_scene::RigidBodyComponent>()
								.iter()
								.filter_map(|(_, rb)| rb.handle.is_valid().then_some(rb.handle))
								.collect();
							self.script.shutdown_scene(&mut self.scene, &mut self.physics, &self.input, time);
							for h in handles {
								let _ = self.physics.destroy_body(h);
							}
							self.scene = Scene::new();
							match self.assets.load_scene(
								&scene_rel,
								self.device.as_ref(),
								self.alloca.as_ref(),
								self.uploader.as_ref(),
								&mut self.rendering,
								&mut self.scene,
							) {
								Ok(scene_data) => {
									mochi_log!("Loaded scene '{}' from '{}'", scene_data.name, scene_rel);
									self.physics.set_gravity(mochi_math::Vec3::new(
										scene_data.settings.gravity[0],
										scene_data.settings.gravity[1],
										scene_data.settings.gravity[2],
									));
									Self::register_scene_physics(&mut self.physics, &mut self.scene);
								}
								Err(err) => {
									mochi_error!("Could not load scene '{scene_rel}': {err}");
								}
							}
						}
					}
				}

				if !is_fg_present {
					self.real_fps_counter += 1;
				}
				self.display_fps_counter += 1;

				if title_dirty && let Some(display) = &self.display {
					let title = if self.rendering.frame_gen_enabled() {
						format!(
							"{} - [{}/{} FPS] Frame: {} (FG: ON) | AA: {}",
							self.title,
							self.last_real_fps,
							self.last_display_fps,
							self.frame_count,
							self.rendering.aa_mode().name()
						)
					} else {
						format!(
							"{} - [{} FPS] Frame: {} | AA: {}",
							self.title,
							self.last_real_fps,
							self.frame_count,
							self.rendering.aa_mode().name()
						)
					};
					display.window().set_title(&title);
				}

				let t_audio = Instant::now();
				if let Some((_cam_entity, cam_tf, _cam)) = self.scene.active_camera() {
					let forward = cam_tf.rotation * mochi_math::Vec3::new(0.0, 0.0, -1.0);
					let up = cam_tf.rotation * mochi_math::Vec3::new(0.0, 1.0, 0.0);
					self.audio.set_listener_transform(cam_tf.translation, forward, up);
				}
				self.audio.update();
				self.budget.audio_ns += t_audio.elapsed().as_nanos() as u64;

				if let Some(display) = &mut self.display {
					let pending_hud = mochi_script::api::take_pending_hud();
					if !pending_hud.is_empty() {
						self.rendering.hud_draw_mut().quads.extend(pending_hud.quads);
					}
					self.scene.propagate_transforms();
					let t_render = Instant::now();
					self.rendering.render(display, &self.scene, time, dt);
					self.budget.render_ns += t_render.elapsed().as_nanos() as u64;
					let waits = self.rendering.cpu_wait_times();
					self.budget.acquire_ns += waits.acquire_ns;
					self.budget.present_ns += waits.present_ns;
					(self.budget.forward_draws, self.budget.shadow_draws) = self.rendering.draw_stats();
					self.budget.gpu = self.rendering.gpu_timings();

					if !is_fg_present {
						self.frame_count += 1;
					}

					if let Ok(limit_str) = std::env::var("MOCHI_TEST_EXIT_FRAMES")
						&& let Ok(limit) = limit_str.parse::<u64>()
						&& self.frame_count >= limit
					{
						mochi_log!("Reached test frame limit ({limit}), exiting");
						event_loop.exit();
						return;
					}

					display.request_redraw();
				}

				self.budget.total_ns += frame_start.elapsed().as_nanos() as u64;
				self.budget.samples += 1;

				if self.fps_timer.elapsed().as_secs() >= 1 {
					self.last_real_fps = self.real_fps_counter;
					self.last_display_fps = self.display_fps_counter;
					self.real_fps_counter = 0;
					self.display_fps_counter = 0;
					self.fps_timer = Instant::now();
					if self.profile_enabled {
						self.budget.vram = self.alloca.get_statistics();
						self.budget.flush_and_log(self.last_real_fps);
					} else {
						self.budget = FrameBudget::default();
					}
					if let Some(display) = &self.display {
						let title = if self.rendering.frame_gen_enabled() {
							format!(
								"{} - [{}/{} FPS] Frame: {} (FG: ON) | AA: {}",
								self.title,
								self.last_real_fps,
								self.last_display_fps,
								self.frame_count,
								self.rendering.aa_mode().name()
							)
						} else {
							format!(
								"{} - [{} FPS] Frame: {} | AA: {}",
								self.title,
								self.last_real_fps,
								self.frame_count,
								self.rendering.aa_mode().name()
							)
						};
						display.window().set_title(&title);
					}
				}

				if !is_fg_present {
					self.input.reset_frame();
				}
			}
			_ => {}
		}
	}

	fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
		mochi_log!("Cleaning up Engine resources");
		//self.audio = None;

		//if let Some(device) = &self.device {
		self.device.wait_idle();
		//}

		let time = self.start_time.elapsed().as_secs_f32();
		self.script.shutdown_scene(&mut self.scene, &mut self.physics, &self.input, time);
		self.scene = Scene::new();
		//self.rendering = None;
		//self.display = None;

		//self.uploader = None;
		//self.cmdmng = None;
		//self.pipemng = None;
		//self.alloca = None;
		//self.device = None;

		mochi_log!("Cleanup completed cleanly");
	}
}

pub struct Engine {
	app: EngineApp,
}

impl Engine {
	pub fn new(config: ProjectConfig) -> Self {
		Self {
			app: EngineApp::from_config(config),
		}
	}

	pub fn from_pak(pak_paths: &[std::path::PathBuf], configure: impl FnOnce(&mut ProjectConfig)) -> Result<Self, String> {
		Ok(Self {
			app: EngineApp::from_pak(pak_paths, configure)?,
		})
	}

	pub fn from_pak_bytes(buffer: Vec<u8>, configure: impl FnOnce(&mut ProjectConfig)) -> Result<Self, String> {
		Ok(Self {
			app: EngineApp::from_pak_bytes(buffer, configure)?,
		})
	}

	pub fn set_idle<F: FnMut(f32) + 'static>(&mut self, cb: F) {
		self.app.set_idle(cb);
	}

	pub fn setup_scene(&mut self, f: impl FnOnce(&mut Scene, &dyn rhi::Allocator, &dyn rhi::Uploader, &mut RenderingSystem) + 'static) {
		self.app.setup_cb = Some(Box::new(f));
	}

	pub fn run(mut self) -> Result<(), Box<dyn std::error::Error>> {
		let event_loop = EventLoop::new()?;
		event_loop.set_control_flow(ControlFlow::Poll);
		event_loop.run_app(&mut self.app)?;
		Ok(())
	}

	#[cfg(target_os = "android")]
	pub fn run_android(mut self, android_app: winit::platform::android::activity::AndroidApp) -> Result<(), Box<dyn std::error::Error>> {
		use winit::platform::android::EventLoopBuilderExtAndroid;
		let event_loop = EventLoop::builder().with_android_app(android_app).build()?;
		event_loop.set_control_flow(ControlFlow::Poll);
		event_loop.run_app(&mut self.app)?;
		Ok(())
	}
}
