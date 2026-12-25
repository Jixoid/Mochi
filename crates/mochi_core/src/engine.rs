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
use mochi_physics::Physics;
use mochi_rendering::{HudFonts, RenderingSystem};
use mochi_rhi::{self as rhi, Allocator, CommandManager, Device, DeviceOptions, PipelineManager, Uploader};
use mochi_ecs::{Scene, Schedule, Stage};
use mochi_script::ScriptSystem;

use crate::backends;
use mochi_project::ProjectConfig;
use crate::audio::AudioSync;
use crate::pso_cache::PsoCache;
use crate::runner;
use crate::systems::{Frame, System};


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
		let passes: Vec<String> = self.gpu.passes.iter().map(|p| format!("{}={:.2}", p.name, p.ms)).collect();
		eprintln!("  GPU {:.2}ms | {}", self.gpu.total_ms, passes.join(" | "));
		*self = Self::default();
	}
}


type SetupSceneFn = Box<dyn FnOnce(&mut Scene, &dyn rhi::Allocator, &dyn rhi::Uploader, &mut RenderingSystem)>;

/// The per-user folder name of Studio, `mochi debug` and other Mochi tools.
const TOOLS_APP: &str = "Mochi";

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
	pub physics: Physics,
	schedule: Schedule<System>,
	pub input: Input,
	pub config: ProjectConfig,

	pub uploader: Arc<dyn rhi::Uploader>,
	pub alloca: Arc<dyn rhi::Allocator>,
	pub device: Arc<dyn rhi::Device>,

	start_time: Instant,
	frame_count: u64,
	clock: Option<f32>,
	hitstop_remaining: f32,
	fixed_accumulator: f32,
	pub(crate) budget: FrameBudget,
	pub(crate) profile_enabled: bool,
	idle_cb: Option<Box<dyn FnMut(f32)>>,
	setup_cb: Option<SetupSceneFn>,
	pipeline_initialized: bool,
	/// Runs a packed game, not a project of the tools.
	pub(crate) packed: bool,
	pso_cache: Option<PsoCache>,
}

impl Drop for Engine {
	fn drop(&mut self) {
		self.device.wait_idle();
		if let Some(cache) = &mut self.pso_cache {
			cache.save(self.device.as_ref());
		}
	}
}

impl Engine {
	pub fn try_new(config: ProjectConfig, opts: EngineOptions) -> Result<Self, String> {
		let assets = AssetManager::from_dir(config.root_dir.join("target"));
		Self::try_from_config_with_assets(config, assets, opts, TOOLS_APP)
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
		let game = config.name.clone();
		Self::try_from_config_with_assets(config, assets, EngineOptions::default(), &game)
	}

	/// `user_app` names the per-user folders of this run: the Mochi tools share one, a packed game uses its own.
	fn try_from_config_with_assets(config: ProjectConfig, mut assets: AssetManager, opts: EngineOptions, user_app: &str) -> Result<Self, String> {
		assets.set_default_surface_shader(config.rendering.default_surface_shader.clone());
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
		crate::engine_shaders::ensure_engine_shaders(&assets, device.shader_format())?;
		let pso_cache = PsoCache::open(device.as_ref(), user_app);

		// PHI
		let physics = Physics::new(
			PhysicsWorld::new(phi.builder.as_ref(), PhysicsConfig::default()).map_err(|err| format!("PHI: failed to initialize: {err}"))?,
		);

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
		let mut script = ScriptSystem::new();
		let (files, project) = (assets.share_source(), config.root_dir.clone());
		script.link_mut().fonts = HudFonts::new(move |path| files.read(path).ok().or_else(|| std::fs::read(project.join(path)).ok()));
		let mut input = Input::new();
		input.set_actions(config.input.clone());
		let profile_enabled = cfg!(feature = "dev_hooks")
			&& std::env::var("MOCHI_PROFILE").is_ok_and(|v| matches!(v.as_str(), "1" | "true" | "TRUE" | "yes" | "on"));

		Ok(Self {
			scene: Scene::new(),
			rendering,
			assets,
			audio,
			audio_sync: AudioSync::default(),
			script,
			physics,
			schedule: crate::systems::default_schedule(),
			input,
			config,
			uploader,
			alloca,
			device,
			start_time: Instant::now(),
			frame_count: 0,
			clock: None,
			hitstop_remaining: 0.0,
			fixed_accumulator: 0.0,
			budget: FrameBudget::default(),
			profile_enabled,
			idle_cb: None,
			setup_cb: None,
			pipeline_initialized: false,
			packed: user_app != TOOLS_APP,
			pso_cache,
		})
	}

	/// Makes this engine run a game of its own, such as Play in an editor: new scripts, input, clock and sound, for the
	/// scene that is loaded. [`Engine::end_game`] stops it.
	pub fn begin_game(&mut self, config: ProjectConfig) {
		self.end_game();
		let ahi = backends::select_ahi_builder(config.ahi.as_deref());
		let audio = AudioSystem::new(ahi.builder.as_ref(), "Mochi Audio", 0, 1, 0, config.audio.clone());
		self.audio = audio.inspect_err(|e| mochi_warn!("The game has no sound: {e}")).ok();
		let (files, project) = (self.assets.share_source(), config.root_dir.clone());
		self.script.link_mut().fonts = HudFonts::new(move |path| files.read(path).ok().or_else(|| std::fs::read(project.join(path)).ok()));
		self.input.set_actions(config.input.clone());
		self.config = config;
		self.start_time = Instant::now();
		self.apply_scene_physics();
	}

	/// Ends the scripts and sounds of the game. What it changed in the scene stays.
	pub fn end_game(&mut self) {
		let time = self.elapsed_time();
		self.script.shutdown_scene(&mut self.scene, &mut self.physics, &self.input, time);
		self.script = ScriptSystem::new();
		self.input = Input::new();
		self.audio = None;
		self.audio_sync = AudioSync::default();
		self.physics.clear();
		(self.hitstop_remaining, self.fixed_accumulator) = (0.0, 0.0);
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

	/// Takes the scene's gravity and creates its physics bodies.
	pub fn apply_scene_physics(&mut self) {
		apply_scene_physics(&mut self.physics, &self.scene);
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
			self.physics.sync(self.scene.world());
		} else {
			match self.assets.load_scene(
				&start_scene_rel,
				self.device.as_ref(),
				self.alloca.as_ref(),
				self.uploader.as_ref(),
				&mut self.rendering,
				&mut self.scene,
			) {
				Ok(_) => {
					mochi_log!("Loaded scene '{start_scene_rel}'");
					self.apply_scene_physics();
				}
				Err(err) => {
					mochi_error!("Could not load scene '{start_scene_rel}': {err}");
				}
			}
		}
	}

	pub fn elapsed_time(&self) -> f32 {
		self.clock.unwrap_or_else(|| self.start_time.elapsed().as_secs_f32())
	}

	/// Sets the time that scripts and shaders see from now on, in place of the real one.
	pub(crate) fn set_clock(&mut self, seconds: f32) {
		self.clock = Some(seconds);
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

	/// Runs one frame of the [`Schedule`]: `First`, `FixedUpdate` once per elapsed fixed step, `Update`, `PostUpdate`
	/// and `Last`.
	pub fn step_simulation(&mut self, dt: f32, opts: StepOptions) -> StepOutcome {
		let time = self.elapsed_time();

		if let Some(cb) = &mut self.idle_cb {
			cb(dt);
		}

		let hitstop_active = self.hitstop_remaining > 0.0;
		if hitstop_active {
			self.hitstop_remaining = (self.hitstop_remaining - dt).max(0.0);
		}
		let status = &mut self.script.link_mut().status;
		status.hitstop_active = hitstop_active;
		let sim_dt = if hitstop_active { 0.0 } else { dt.min(0.1) * status.time_scale };
		let fixed_dt = self.physics.config().fixed_timestep;
		let max_substeps = self.physics.config().max_substeps;

		let mut frame = Frame {
			scene: &mut self.scene,
			physics: &mut self.physics,
			script: &mut self.script,
			assets: &mut self.assets,
			rendering: &mut self.rendering,
			audio: self.audio.as_mut(),
			input: &mut self.input,
			config: &self.config,
			device: self.device.as_ref(),
			alloc: self.alloca.as_ref(),
			uploader: self.uploader.as_ref(),
			options: opts,
			time,
			dt,
			sim_dt,
			fixed_dt,
			outcome: StepOutcome::default(),
			audio_sync: &mut self.audio_sync,
			budget: &mut self.budget,
			hitstop_remaining: &mut self.hitstop_remaining,
		};
		let schedule = &mut self.schedule;
		let mut run = |stage: Stage, frame: &mut Frame| schedule.run(stage, |_, system| system(frame));

		run(Stage::First, &mut frame);
		if sim_dt > 0.0 && fixed_dt > 0.0 {
			self.fixed_accumulator += sim_dt;
			let mut steps = 0u32;
			while self.fixed_accumulator >= fixed_dt && steps < max_substeps {
				run(Stage::FixedUpdate, &mut frame);
				self.fixed_accumulator -= fixed_dt;
				steps += 1;
			}
			if steps >= max_substeps {
				self.fixed_accumulator = 0.0;
			}
		}
		run(Stage::Update, &mut frame);
		run(Stage::PostUpdate, &mut frame);
		run(Stage::Last, &mut frame);
		frame.outcome
	}

	/// The systems [`Engine::step_simulation`] runs. Add game or editor systems here, before or after the engine's
	/// (named `physics.step`, `scripts.update`, `animation`, `engine.commands`, ...).
	pub fn schedule_mut(&mut self) -> &mut Schedule<System> {
		&mut self.schedule
	}

	pub fn schedule(&self) -> &Schedule<System> {
		&self.schedule
	}

	/// Moves the scripts' HUD into the renderer, with the textures of its images.
	fn take_hud(&mut self) {
		let pending = self.script.link_mut().take_hud();
		if pending.is_empty() {
			return;
		}
		let gpu = Arc::clone(self.rendering.gpu());
		let mut hud = std::mem::take(self.rendering.hud_draw_mut());
		hud.append(pending, |path| self.assets.hud_texture(path, &gpu, &mut self.rendering));
		*self.rendering.hud_draw_mut() = hud;
	}

	/// Moves the scripts' HUD into the renderer, loads the images of new sprites and brings world transforms up to date.
	pub(crate) fn prepare_render(&mut self) {
		self.take_hud();
		self.assets.resolve_sprites(
			self.device.as_ref(),
			self.alloca.as_ref(),
			self.uploader.as_ref(),
			&mut self.rendering,
			&mut self.scene,
		);
		self.scene.propagate_transforms();
	}

	pub fn render_to_display(&mut self, display: &mut Display, time: f32, dt: f32, is_fg_present: bool) {
		self.prepare_render();
		let t_render = Instant::now();
		self.rendering.render(display, &self.scene, time, dt);
		self.budget.render_ns += t_render.elapsed().as_nanos() as u64;
		let waits = self.rendering.cpu_wait_times();
		self.budget.acquire_ns += waits.acquire_ns;
		self.budget.present_ns += waits.present_ns;
		(self.budget.forward_draws, self.budget.shadow_draws) = self.rendering.draw_stats();
		self.budget.gpu = self.rendering.gpu_timings();

		if !is_fg_present {
			self.count_frame();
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
		self.prepare_render();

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
		self.count_frame();
		true
	}

	pub(crate) fn count_frame(&mut self) {
		self.frame_count += 1;
		self.save_pso_cache_now_and_then();
	}

	/// Pipelines are mostly created in the first frames; saving every few hundred frames keeps them if the process dies.
	fn save_pso_cache_now_and_then(&mut self) {
		if self.frame_count % 600 == 60
			&& let Some(cache) = &mut self.pso_cache
		{
			cache.save(self.device.as_ref());
		}
	}

	pub fn run(self) -> Result<(), Box<dyn std::error::Error>> {
		runner::run_windowed(self)
	}

	#[cfg(target_os = "android")]
	pub fn run_android(self, android_app: winit::platform::android::activity::AndroidApp) -> Result<(), Box<dyn std::error::Error>> {
		runner::run_android(self, android_app)
	}
}

pub(crate) fn apply_scene_physics(physics: &mut Physics, scene: &Scene) {
	let settings = mochi_ecs::environment::<mochi_physics::PhysicsSettings>(scene.world());
	physics.set_gravity(settings.gravity);
	physics.sync(scene.world());
}
