// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::sync::Arc;
use std::time::Instant;

use mochi_asset::AssetManager;
use mochi_audio::AudioSystem;
use mochi_display::Display;
use mochi_except::*;
use mochi_input::Input;
use mochi_phi::{PhysicsConfig, PhysicsWorld};
use mochi_rendering::RenderingSystem;
use mochi_rhi::{self as rhi, Allocator, CommandManager, Device, DeviceOptions, PipelineManager, Uploader};
use mochi_ecs::Scene;
use mochi_script::ScriptSystem;

use crate::backends;
use crate::config::ProjectConfig;
use crate::audio::AudioSync;
use crate::runner;


#[derive(Default)]
pub(crate) struct FrameBudget {
	pub(crate) phys_step_ns: u64,
	pub(crate) phys_sync_ns: u64,
	pub(crate) phys_synced_bodies: u32,
	pub(crate) script_ns: u64,
	pub(crate) audio_ns: u64,
	pub(crate) render_ns: u64,
	pub(crate) acquire_ns: u64,
	pub(crate) present_ns: u64,
	pub(crate) total_ns: u64,
	pub(crate) samples: u32,
	pub(crate) forward_draws: mochi_rendering::DrawStats,
	pub(crate) shadow_draws: mochi_rendering::DrawStats,
	pub(crate) gpu: mochi_rendering::GpuPassTimings,
	pub(crate) vram: Option<rhi::AllocatorStatisticsHelper>,
}

impl FrameBudget {
	pub(crate) fn flush_and_log(&mut self, fps: u32) {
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

#[derive(Clone, Debug)]
pub struct EngineOptions {
	pub app_name: String,
	pub enable_audio: bool,
}

impl Default for EngineOptions {
	fn default() -> Self {
		Self {
			app_name: "Mochi Engine".to_string(),
			enable_audio: true,
		}
	}
}

#[derive(Clone, Copy, Debug)]
pub struct StepOptions {
	pub physics: bool,
	pub scripts: bool,
	pub animations: bool,
	pub particles: bool,
	pub audio: bool,
}

impl Default for StepOptions {
	fn default() -> Self {
		Self::all()
	}
}

impl StepOptions {
	pub fn all() -> Self {
		Self {
			physics: true,
			scripts: true,
			animations: true,
			particles: true,
			audio: true,
		}
	}

	pub fn editor_preview() -> Self {
		Self {
			physics: false,
			scripts: false,
			animations: false,
			particles: true,
			audio: false,
		}
	}
}

#[derive(Default, Debug, Clone, Copy)]
pub struct StepOutcome {
	pub exit_requested: bool,
	pub cursor_captured: Option<bool>,
	pub aa_mode: Option<mochi_rendering::AntiAliasingMode>,
	pub msaa: Option<rhi::MsaaSamples>,
	pub frame_gen: Option<bool>,
}


// Fields are ordered so child GPU resources and subsystems drop BEFORE `uploader`, `alloca`, and `device`.
pub struct Engine {
	pub scene: Scene,
	pub rendering: RenderingSystem,
	pub assets: AssetManager,
	pub audio: Option<AudioSystem>,
	audio_sync: AudioSync,
	pub script: ScriptSystem,
	pub physics: PhysicsWorld,
	pub input: Input,
	pub config: ProjectConfig,

	pub uploader: Arc<dyn rhi::Uploader>,
	pub alloca: Arc<dyn rhi::Allocator>,
	pub device: Arc<dyn rhi::Device>,

	start_time: Instant,
	frame_count: u64,
	hitstop_remaining: f32,
	fixed_accumulator: f32,
	pub(crate) budget: FrameBudget,
	pub(crate) profile_enabled: bool,
	idle_cb: Option<Box<dyn FnMut(f32)>>,
	setup_cb: Option<SetupSceneFn>,
	pipeline_initialized: bool,
}

impl Drop for Engine {
	fn drop(&mut self) {
		self.device.wait_idle();
	}
}

impl Engine {
	pub fn try_new(config: ProjectConfig, opts: EngineOptions) -> Result<Self, String> {
		let assets = AssetManager::from_dir(config.root_dir.join("target"));
		Self::try_from_config_with_assets(config, assets, opts)
	}

	pub fn new(config: ProjectConfig) -> Self {
		Self::try_new(config, EngineOptions::default()).unwrap_or_else(|e| mochi_panic!("{e}"))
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
		Self::try_from_config_with_assets(config, assets, EngineOptions::default())
	}

	fn try_from_config_with_assets(config: ProjectConfig, assets: AssetManager, opts: EngineOptions) -> Result<Self, String> {
		let rhi = backends::select_rhi_builder(config.rhi.as_deref());
		mochi_log!("RHI backend selected: {}", rhi.id);

		let phi = backends::select_phi_builder(config.phi.as_deref());
		mochi_log!("PHI backend selected: {}", phi.id);

		// RHI
		let device: Arc<dyn Device> = rhi
			.builder
			.build(
				&opts.app_name,
				0,
				1,
				0,
				DeviceOptions {
					validation: config.rendering.validation,
				},
			)
			.map_err(|e| format!("RHI: failed to initialize device: {e}"))?
			.into();

		let alloca: Arc<dyn Allocator> = device
			.create_allocator()
			.map_err(|e| format!("RHI: failed to initialize allocator: {e}"))?
			.into();

		let pipemng: Arc<dyn PipelineManager> = device
			.create_pipeline_manager()
			.map_err(|e| format!("RHI: failed to initialize pipeline manager: {e}"))?
			.into();

		let cmdmng: Arc<dyn CommandManager> = device
			.create_command_manager()
			.map_err(|e| format!("RHI: failed to initialize command manager: {e}"))?
			.into();

		let uploader: Arc<dyn Uploader> = device
			.create_uploader(alloca.clone(), cmdmng.clone())
			.map_err(|e| format!("RHI: failed to initialize upload manager: {e}"))?
			.into();

		device.init_descriptor_heap(alloca.as_ref());

		// PHI
		let physics = PhysicsWorld::new(phi.builder.as_ref(), PhysicsConfig::default())
			.map_err(|err| format!("PHI: failed to initialize: {err}"))?;

		// AHI
		let audio = if opts.enable_audio {
			let ahi = backends::select_ahi_builder(config.ahi.as_deref());
			mochi_log!("AHI backend selected: {}", ahi.id);
			Some(
				AudioSystem::new(ahi.builder.as_ref(), "Mochi Audio", 0, 1, 0, config.audio.clone())
					.map_err(|err| format!("AHI: failed to initialize: {err}"))?,
			)
		} else {
			None
		};

		// SYS
		let gpu = rhi::GpuContext::from_parts(
			device.clone(),
			alloca.clone(),
			pipemng.clone(),
			cmdmng.clone(),
			uploader.clone(),
		);
		let rendering = RenderingSystem::new(gpu)?;
		let script = ScriptSystem::new();
		let input = Input::new();
		let profile_enabled = std::env::var("MOCHI_PROFILE")
			.map(|v| matches!(v.as_str(), "1" | "true" | "TRUE" | "yes" | "on"))
			.unwrap_or(false);

		Ok(Self {
			scene: Scene::new(),
			rendering,
			assets,
			audio,
			audio_sync: AudioSync::default(),
			script,
			physics,
			input,
			config,
			uploader,
			alloca,
			device,
			start_time: Instant::now(),
			frame_count: 0,
			hitstop_remaining: 0.0,
			fixed_accumulator: 0.0,
			budget: FrameBudget::default(),
			profile_enabled,
			idle_cb: None,
			setup_cb: None,
			pipeline_initialized: false,
		})
	}

	pub fn set_idle<F: FnMut(f32) + 'static>(&mut self, cb: F) {
		self.idle_cb = Some(Box::new(cb));
	}

	pub fn setup_scene(&mut self, f: impl FnOnce(&mut Scene, &dyn rhi::Allocator, &dyn rhi::Uploader, &mut RenderingSystem) + 'static) {
		self.setup_cb = Some(Box::new(f));
	}

	pub fn init_pipeline(&mut self, color_format: rhi::Format, depth_format: rhi::Format, msaa: rhi::MsaaSamples) {
		self.rendering.init_pipeline(color_format, depth_format, msaa);
		self.pipeline_initialized = true;
	}

	pub fn load_start_scene(&mut self) {
		if let Some(cb) = self.setup_cb.take() {
			cb(&mut self.scene, self.alloca.as_ref(), self.uploader.as_ref(), &mut self.rendering);
		}
		let start_scene_rel = self
			.config
			.scene
			.start_scene
			.strip_suffix(".ron")
			.unwrap_or(&self.config.scene.start_scene)
			.to_string();
		if start_scene_rel.is_empty() {
			self.register_scene_physics();
		} else {
			match self.assets.load_scene(
				&start_scene_rel,
				self.device.as_ref(),
				self.alloca.as_ref(),
				self.uploader.as_ref(),
				&mut self.rendering,
				&mut self.scene,
			) {
				Ok(scene_data) => {
					mochi_log!("Loaded compiled scene '{}' from '{}'", scene_data.name, start_scene_rel);
					self.physics.set_gravity(mochi_math::Vec3::new(
						scene_data.settings.gravity[0],
						scene_data.settings.gravity[1],
						scene_data.settings.gravity[2],
					));
					self.register_scene_physics();
				}
				Err(err) => {
					mochi_error!("Could not load scene '{start_scene_rel}': {err}");
				}
			}
		}
	}

	pub fn register_scene_physics(&mut self) {
		let mut body_count = 0usize;
		for (_entity, (transform, rb)) in self
			.scene
			.world_mut()
			.query_mut::<(&mochi_ecs::LocalTransform, &mut mochi_physics::RigidBodyComponent)>()
		{
			if rb.handle.is_valid() {
				continue;
			}
			rb.def.position = transform.0.translation;
			rb.def.rotation = transform.0.rotation;
			if let Ok(handle) = self.physics.create_body(&rb.def) {
				rb.handle = handle;
				body_count += 1;
			}
		}

		let mut collider_count = 0usize;
		for (_entity, (rb, col)) in self
			.scene
			.world_mut()
			.query_mut::<(&mochi_physics::RigidBodyComponent, &mut mochi_physics::ColliderComponent)>()
		{
			if rb.handle.is_valid()
				&& !col.handle.is_valid()
				&& let Ok(col_handle) = self.physics.add_collider(rb.handle, &col.def)
			{
				col.handle = col_handle;
				collider_count += 1;
			}
		}

		let mut name_to_body = std::collections::HashMap::new();
		for (_entity, (name, rb)) in self
			.scene
			.world()
			.query::<(&mochi_ecs::Name, &mochi_physics::RigidBodyComponent)>()
			.iter()
		{
			if rb.handle.is_valid() {
				name_to_body.insert(name.0.clone(), rb.handle);
			}
		}

		let mut joint_counts = [0usize; 4];
		for (_entity, (rb, joints)) in self
			.scene
			.world_mut()
			.query_mut::<(&mochi_physics::RigidBodyComponent, &mut mochi_physics::JointsComponent)>()
		{
			if !rb.handle.is_valid() {
				continue;
			}
			for joint in &mut joints.joints {
				if joint.handle.is_valid() {
					continue;
				}
				let Some(&body_b) = name_to_body.get(&joint.target_entity_name) else {
					mochi_warn!(
						"Target entity '{}' for joint not found or has no rigid body",
						joint.target_entity_name
					);
					continue;
				};
				let (body_a, anchor_a, anchor_b) = (rb.handle, joint.local_anchor_a, joint.local_anchor_b);
				let (slot, result) = match joint.kind {
					mochi_physics::JointKind::Spring {
						rest_length,
						stiffness,
						damping,
					} => (
						0,
						self.physics.add_spring_joint(&mochi_phi::SpringJointDef {
							body_a,
							body_b,
							local_anchor_a: anchor_a,
							local_anchor_b: anchor_b,
							rest_length,
							stiffness,
							damping,
						}),
					),
					mochi_physics::JointKind::Distance {
						target_distance,
						stiffness,
						damping,
					} => (
						1,
						self.physics.add_distance_joint(&mochi_phi::DistanceJointDef {
							body_a,
							body_b,
							local_anchor_a: anchor_a,
							local_anchor_b: anchor_b,
							target_distance,
							stiffness,
							damping,
						}),
					),
					mochi_physics::JointKind::Fixed => (
						2,
						self.physics.add_fixed_joint(&mochi_phi::FixedJointDef {
							body_a,
							body_b,
							local_anchor_a: anchor_a,
							local_anchor_b: anchor_b,
						}),
					),
					mochi_physics::JointKind::Revolute {
						local_axis_a,
						local_axis_b,
						enable_limits,
						lower_angle_rad,
						upper_angle_rad,
					} => (
						3,
						self.physics.add_revolute_joint(&mochi_phi::RevoluteJointDef {
							body_a,
							body_b,
							local_anchor_a: anchor_a,
							local_anchor_b: anchor_b,
							local_axis_a: local_axis_a.into(),
							local_axis_b: local_axis_b.into(),
							enable_limits,
							lower_angle_rad,
							upper_angle_rad,
						}),
					),
				};
				match result {
					Ok(handle) => {
						joint.handle = handle;
						joint_counts[slot] += 1;
					}
					Err(e) => mochi_warn!("Failed to add {:?} joint to '{}': {e:?}", joint.kind, joint.target_entity_name),
				}
			}
		}

		let joint_count: usize = joint_counts.iter().sum();
		if body_count > 0 || collider_count > 0 || joint_count > 0 {
			let [spring, distance, fixed, revolute] = joint_counts;
			mochi_log!(
				"PHI: registered {body_count} bodies, {collider_count} colliders, {joint_count} joints \
				 ({spring} spring, {distance} distance, {fixed} fixed, {revolute} revolute)"
			);
		}
	}

	pub fn clear_physics_bodies(&mut self) {
		let handles: Vec<_> = self
			.scene
			.world()
			.query::<&mochi_physics::RigidBodyComponent>()
			.iter()
			.filter_map(|(_, rb)| rb.handle.is_valid().then_some(rb.handle))
			.collect();
		for h in handles {
			let _ = self.physics.destroy_body(h);
		}
		self.reset_physics_handles();
	}

	pub fn reset_physics_handles(&mut self) {
		for (_entity, rb) in self.scene.world_mut().query_mut::<&mut mochi_physics::RigidBodyComponent>() {
			rb.handle = mochi_phi::BodyHandle::INVALID;
		}
		for (_entity, col) in self.scene.world_mut().query_mut::<&mut mochi_physics::ColliderComponent>() {
			col.handle = mochi_phi::ColliderHandle::INVALID;
		}
		for (_entity, joints) in self.scene.world_mut().query_mut::<&mut mochi_physics::JointsComponent>() {
			for joint in &mut joints.joints {
				joint.handle = mochi_phi::JointHandle::INVALID;
			}
		}
	}

	pub fn elapsed_time(&self) -> f32 {
		self.start_time.elapsed().as_secs_f32()
	}

	pub fn frame_count(&self) -> u64 {
		self.frame_count
	}

	pub fn shutdown(&mut self) {
		mochi_log!("Cleaning up Engine resources");
		self.device.wait_idle();
		let time = self.elapsed_time();
		self.script.shutdown_scene(&mut self.scene, &mut self.physics, &self.input, time);
		if let Some(audio) = &mut self.audio {
			self.audio_sync.stop_scene_voices(audio);
			audio.stop_all();
			audio.update();
		}
		self.scene = Scene::new();
		mochi_log!("Cleanup completed cleanly");
	}

	pub fn step_simulation(&mut self, dt: f32, opts: StepOptions) -> StepOutcome {
		let time = self.elapsed_time();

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

		if opts.physics || opts.scripts {
			let fixed_dt = self.physics.config().fixed_timestep;
			let max_substeps = self.physics.config().max_substeps;
			if sim_dt > 0.0 && fixed_dt > 0.0 {
				self.fixed_accumulator += sim_dt;
				let mut steps = 0u32;
				while self.fixed_accumulator >= fixed_dt && steps < max_substeps {
					if opts.scripts {
						let t_script = Instant::now();
						let assets = &self.assets;
						self
							.script
							.fixed_update(&mut self.scene, &mut self.physics, &self.input, fixed_dt, time, |rel| {
								assets.read_bytes(rel).ok()
							});
						self.budget.script_ns += t_script.elapsed().as_nanos() as u64;
					}

					if opts.physics {
						let t_phys = Instant::now();
						self.physics.step_direct(fixed_dt);
						self.budget.phys_step_ns += t_phys.elapsed().as_nanos() as u64;
					}

					if opts.scripts && opts.physics {
						let t_ev = Instant::now();
						self
							.script
							.dispatch_physics_events(&mut self.scene, &mut self.physics, &self.input, time);
						self.budget.script_ns += t_ev.elapsed().as_nanos() as u64;
					}

					self.fixed_accumulator -= fixed_dt;
					steps += 1;
				}
				if steps >= max_substeps {
					self.fixed_accumulator = 0.0;
				}
			}
		}

		if opts.physics {
			let t_sync = Instant::now();
			let mut synced_bodies = 0u32;
			for (_entity, (transform, rb)) in self
				.scene
				.world_mut()
				.query_mut::<(&mut mochi_ecs::LocalTransform, &mochi_physics::RigidBodyComponent)>()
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
		}

		if opts.scripts {
			let t_script = Instant::now();
			let assets = &self.assets;
			self
				.script
				.update(&mut self.scene, &mut self.physics, &self.input, dt, time, |rel| {
					assets.read_bytes(rel).ok()
				});
			self.budget.script_ns += t_script.elapsed().as_nanos() as u64;

			// Built-in Android dual-zone touch camera controls when no camera script is driving it:
			// Left half = move (forward/backward/strafe), Right half = look (yaw/pitch)
			#[cfg(target_os = "android")]
			if let Some((cam_entity, _, _)) = mochi_rendering::active_camera(self.scene.world())
				&& !self.script.has_active_loaded_script(&self.scene, cam_entity)
			{
				let (move_right, move_forward) = self.input.touch_move_axis();
				let (look_dx, look_dy) = self.input.touch_look_delta();
				if (move_right.abs() > 1e-4 || move_forward.abs() > 1e-4 || look_dx.abs() > 1e-4 || look_dy.abs() > 1e-4)
					&& let Ok(mut tf) = self.scene.world_mut().get::<&mut mochi_ecs::LocalTransform>(cam_entity)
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
		}

		if opts.physics {
			mochi_nav::update_navigation(&mut self.scene, sim_dt, Some(&mut self.physics));
		}
		if opts.animations {
			mochi_script::update_tweens(&mut self.scene, sim_dt);
			mochi_animation::update_animations(self.scene.world_mut(), sim_dt);
		}
		if opts.particles {
			mochi_rendering::update_particles(self.scene.world_mut(), sim_dt);
		}

		if opts.audio
			&& let Some(audio) = &mut self.audio
		{
			if mochi_script::api::take_requested_music_stop() {
				self.audio_sync.stop_music(audio);
			}
			let requests = mochi_script::api::take_requested_sounds();
			self.audio_sync
				.play_requested_sounds(audio, &self.assets, &self.config, requests);
		}

		let cursor_captured = mochi_script::api::take_requested_cursor_capture();
		let exit_requested = mochi_script::api::take_requested_exit();
		if exit_requested {
			mochi_log!("Exit requested by script, shutting down");
			return StepOutcome {
				exit_requested: true,
				cursor_captured,
				..Default::default()
			};
		}

		let aa_mode = mochi_script::api::take_requested_aa_mode();
		let msaa = if aa_mode.is_none() {
			mochi_script::api::take_requested_msaa()
		} else {
			None
		};
		let frame_gen = mochi_script::api::take_requested_frame_gen();

		for req_pp in mochi_script::api::take_requested_post_process() {
			match req_pp {
				mochi_script::api::PostProcessRequest::Tonemapper(t) => mochi_rendering::environment_mut::<mochi_rendering::PostProcessSettings>(self.scene.world_mut()).tonemapper = t,
				mochi_script::api::PostProcessRequest::Exposure(e) => mochi_rendering::environment_mut::<mochi_rendering::PostProcessSettings>(self.scene.world_mut()).exposure = e,
				mochi_script::api::PostProcessRequest::Bloom {
					enabled,
					threshold,
					intensity,
				} => {
					let pp = mochi_rendering::environment_mut::<mochi_rendering::PostProcessSettings>(self.scene.world_mut());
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
					let pp = mochi_rendering::environment_mut::<mochi_rendering::PostProcessSettings>(self.scene.world_mut());
					pp.contrast = contrast;
					pp.saturation = saturation;
					pp.temperature = temperature;
					pp.tint = tint;
				}
				mochi_script::api::PostProcessRequest::Vignette { intensity, smoothness } => {
					let pp = mochi_rendering::environment_mut::<mochi_rendering::PostProcessSettings>(self.scene.world_mut());
					pp.vignette_intensity = intensity;
					pp.vignette_smoothness = smoothness;
				}
				mochi_script::api::PostProcessRequest::SkyMode(mode) => mochi_rendering::environment_mut::<mochi_rendering::SkySettings>(self.scene.world_mut()).mode = mode,
				mochi_script::api::PostProcessRequest::IblIntensity(i) => mochi_rendering::environment_mut::<mochi_rendering::SkySettings>(self.scene.world_mut()).ibl_intensity = i,
				mochi_script::api::PostProcessRequest::SkyRotation(deg) => mochi_rendering::environment_mut::<mochi_rendering::SkySettings>(self.scene.world_mut()).rotation_deg = deg,
				mochi_script::api::PostProcessRequest::SunAngles {
					elevation_deg,
					azimuth_deg,
				} => {
					let sky = mochi_rendering::environment_mut::<mochi_rendering::SkySettings>(self.scene.world_mut());
					sky.sync_with_directional_light = false;
					sky.sun_elevation_deg = elevation_deg;
					sky.sun_azimuth_deg = azimuth_deg;
				}
				mochi_script::api::PostProcessRequest::Ssao {
					enabled,
					radius,
					intensity,
				} => {
					let pp = mochi_rendering::environment_mut::<mochi_rendering::PostProcessSettings>(self.scene.world_mut());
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
					let fog = mochi_rendering::environment_mut::<mochi_rendering::FogSettings>(self.scene.world_mut());
					fog.enabled = enabled;
					fog.density = density;
					fog.height_falloff = height_falloff;
					fog.base_height = base_height;
				}
				mochi_script::api::PostProcessRequest::FogColor(color) => {
					mochi_rendering::environment_mut::<mochi_rendering::FogSettings>(self.scene.world_mut()).color = color;
				}
				mochi_script::api::PostProcessRequest::AutoExposure { enabled, min_ev, max_ev } => {
					let pp = mochi_rendering::environment_mut::<mochi_rendering::PostProcessSettings>(self.scene.world_mut());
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
							self.register_scene_physics();
						}
						Err(err) => {
							mochi_error!("Could not spawn prefab '{path}': {err}");
						}
					}
				}
				mochi_script::api::SceneRequest::LoadScene(path) => {
					let scene_rel = path.strip_suffix(".ron").unwrap_or(&path).to_string();
					self.device.wait_idle();
					self.script.shutdown_scene(&mut self.scene, &mut self.physics, &self.input, time);
					self.clear_physics_bodies();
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
							self.register_scene_physics();
						}
						Err(err) => {
							mochi_error!("Could not load scene '{scene_rel}': {err}");
						}
					}
				}
			}
		}

		if opts.audio
			&& let Some(audio) = &mut self.audio
		{
			let t_audio = Instant::now();
			self.audio_sync
				.apply_bus_requests(audio, mochi_script::api::take_requested_bus_changes());
			self.audio_sync
				.update(audio, &mut self.scene, &self.assets, &self.config, dt);
			audio.update();
			self.budget.audio_ns += t_audio.elapsed().as_nanos() as u64;
		}

		StepOutcome {
			exit_requested: false,
			cursor_captured,
			aa_mode,
			msaa,
			frame_gen,
		}
	}

	pub fn render_to_display(&mut self, display: &mut Display, time: f32, dt: f32, is_fg_present: bool) {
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
	}

	pub fn render_to_target(
		&mut self,
		target: &dyn rhi::RenderTarget,
		width: u32,
		height: u32,
		camera_override: Option<(&mochi_ecs::LocalTransform, &mochi_rendering::Camera)>,
		time: f32,
		dt: f32,
	) -> bool {
		let pending_hud = mochi_script::api::take_pending_hud();
		if !pending_hud.is_empty() {
			self.rendering.hud_draw_mut().quads.extend(pending_hud.quads);
		}
		self.scene.propagate_transforms();

		let active = if camera_override.is_none() {
			mochi_rendering::active_camera(self.scene.world()).map(|(_, tf, cam)| (tf, cam))
		} else {
			None
		};
		let Some((cam_tf, cam)) = camera_override.or_else(|| active.as_ref().map(|(tf, cam)| (tf, cam))) else {
			return false;
		};

		let t_render = Instant::now();
		self.rendering.render_to_target(target, width, height, &self.scene, cam_tf, cam, time, dt);
		self.budget.render_ns += t_render.elapsed().as_nanos() as u64;
		(self.budget.forward_draws, self.budget.shadow_draws) = self.rendering.draw_stats();
		self.budget.gpu = self.rendering.gpu_timings();
		self.frame_count += 1;
		true
	}

	pub fn run(self) -> Result<(), Box<dyn std::error::Error>> {
		runner::run_windowed(self)
	}

	#[cfg(target_os = "android")]
	pub fn run_android(self, android_app: winit::platform::android::activity::AndroidApp) -> Result<(), Box<dyn std::error::Error>> {
		runner::run_android(self, android_app)
	}
}
