// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın



use std::hash::{Hash, Hasher};
use std::time::Instant;

use mochi_asset::AssetManager;
use mochi_audio::AudioSystem;
use mochi_ecs::{Scene, Schedule, Stage, World, environment_mut};
use mochi_except::*;
use mochi_input::Input;
use mochi_math::Vec3;
use mochi_physics::{ColliderShape, Physics, TilemapCollider, TilemapColliderShapes};
use mochi_rendering::{
	AmbientLight, AmbientOcclusionSettings, ExposureSettings, FogSettings, GiMode, GlobalIlluminationSettings, PostParamValue, PostProcessSettings, RenderingSystem,
	SkySettings, Sprite, TilemapState,
};
use mochi_rhi as rhi;
use mochi_script::api::{PostProcessRequest, SceneRequest, SoundPlayRequest};
use mochi_script::{EngineCommand, ScriptSystem};

use crate::audio::AudioSync;
use mochi_project::ProjectConfig;
use crate::engine::{FrameBudget, StepOptions, StepOutcome};


/// What a system works on: the engine's parts, borrowed for one frame.
pub struct Frame<'a> {
	pub scene: &'a mut Scene,
	pub physics: &'a mut Physics,
	pub script: &'a mut ScriptSystem,
	pub assets: &'a mut AssetManager,
	pub rendering: &'a mut RenderingSystem,
	pub audio: Option<&'a mut AudioSystem>,
	pub input: &'a mut Input,
	pub config: &'a ProjectConfig,
	pub device: &'a dyn rhi::Device,
	pub alloc: &'a dyn rhi::Allocator,
	pub uploader: &'a dyn rhi::Uploader,
	/// Which kinds of systems run this frame; each system checks its own kind.
	pub options: StepOptions,
	/// Seconds since the engine started.
	pub time: f32,
	/// Real seconds since the last frame.
	pub dt: f32,
	/// Simulated seconds of this frame: `dt` times the time scale, zero during hit-stop.
	pub sim_dt: f32,
	/// Seconds of one fixed step, for `Stage::FixedUpdate` systems.
	pub fixed_dt: f32,
	/// What the host (window or editor) has to do after the frame.
	pub outcome: StepOutcome,
	pub(crate) audio_sync: &'a mut AudioSync,
	pub(crate) budget: &'a mut FrameBudget,
	pub(crate) hitstop_remaining: &'a mut f32,
}

/// A system of the engine's [`Schedule`].
pub type System = dyn for<'a> FnMut(&mut Frame<'a>) + Send;


/// The engine's systems, in the order they run.
pub(crate) fn default_schedule() -> Schedule<System> {
	let mut schedule: Schedule<System> = Schedule::new();
	schedule
		.add(Stage::FixedUpdate, "scripts.fixed_update", Box::new(scripts_fixed_update))
		.add(Stage::FixedUpdate, "physics.step", Box::new(physics_step))
		.add(Stage::FixedUpdate, "scripts.physics_events", Box::new(scripts_physics_events))
		.add(Stage::Update, "physics.write_back", Box::new(physics_write_back))
		.add(Stage::Update, "scripts.update", Box::new(scripts_update));
	#[cfg(target_os = "android")]
	schedule.add(Stage::Update, "input.touch_camera", Box::new(touch_camera));
	schedule
		.add(Stage::Update, "navigation", Box::new(navigation))
		.add(Stage::Update, "timelines", Box::new(timelines))
		.add(Stage::Update, "tweens", Box::new(tweens))
		.add(Stage::Update, "animation", Box::new(animation))
		.add(Stage::Update, "particles", Box::new(particles))
		.add(Stage::PostUpdate, "engine.commands", Box::new(apply_commands))
		.add(Stage::PostUpdate, "audio", Box::new(audio));
	schedule
}


fn read_asset(assets: &AssetManager) -> impl Fn(&str) -> Option<Vec<u8>> + '_ {
	|rel| assets.read_bytes(rel).ok()
}

fn scripts_fixed_update(f: &mut Frame) {
	if f.options.scripts {
		let t = Instant::now();
		f.script.fixed_update(f.scene, f.physics, f.input, f.fixed_dt, f.time, read_asset(f.assets));
		f.budget.script_ns += t.elapsed().as_nanos() as u64;
	}
}

fn physics_step(f: &mut Frame) {
	if f.options.physics {
		let t = Instant::now();
		tilemap_shapes(f.scene.world_mut());
		f.physics.sync(f.scene.world());
		f.physics.step_direct(f.fixed_dt);
		f.budget.phys_step_ns += t.elapsed().as_nanos() as u64;
	}
}

/// Gives the colliders of tilemaps their shapes, again after a tile changed.
fn tilemap_shapes(world: &mut World) {
	let mut changed = Vec::new();
	for (entity, (state, sprite, collider, shapes)) in world.query_mut::<(&TilemapState, &Sprite, &TilemapCollider, Option<&TilemapColliderShapes>)>() {
		let mut hasher = std::hash::DefaultHasher::new();
		([sprite.size, sprite.pivot].map(|v| v.map(f32::to_bits)), collider.depth.to_bits(), state.version()).hash(&mut hasher);
		let version = hasher.finish();
		if shapes.is_some_and(|s| s.version == version) {
			continue;
		}
		let half_depth = collider.depth * 0.5;
		let [shapes, one_way] = [false, true].map(|one_way| {
			let solid = state.shapes(sprite, one_way);
			let boxes = solid.boxes.iter().map(|([x, y], [w, h])| (Vec3::new(*x, *y, 0.0), ColliderShape::box_shape(*w, *h, half_depth)));
			let polygons = solid.polygons.iter().map(|corners| {
				let vertices = corners.iter().flat_map(|[x, y]| [-half_depth, half_depth].map(|z| Vec3::new(*x, *y, z))).collect();
				(Vec3::ZERO, ColliderShape::ConvexHull { vertices })
			});
			boxes.chain(polygons).collect()
		});
		changed.push((entity, TilemapColliderShapes { version, shapes, one_way }));
	}
	for (entity, shapes) in changed {
		let _ = world.insert_one(entity, shapes);
	}
}

fn scripts_physics_events(f: &mut Frame) {
	if f.options.scripts && f.options.physics {
		let t = Instant::now();
		f.script.dispatch_physics_events(f.scene, f.physics, f.input, f.time);
		f.budget.script_ns += t.elapsed().as_nanos() as u64;
	}
}

fn physics_write_back(f: &mut Frame) {
	if f.options.physics {
		let t = Instant::now();
		f.budget.phys_synced_bodies = f.physics.write_back(f.scene.world_mut()) as u32;
		f.budget.phys_sync_ns += t.elapsed().as_nanos() as u64;
	}
}

fn scripts_update(f: &mut Frame) {
	if f.options.scripts {
		let t = Instant::now();
		f.script.update(f.scene, f.physics, f.input, f.dt, f.time, read_asset(f.assets));
		f.budget.script_ns += t.elapsed().as_nanos() as u64;
	}
}

/// Dual-zone touch camera when no script drives the camera: the left half moves, the right half looks.
#[cfg(target_os = "android")]
fn touch_camera(f: &mut Frame) {
	use mochi_math::{Quat, Rad, Vec3};

	if !f.options.scripts {
		return;
	}
	let Some((cam_entity, _, _)) = mochi_rendering::active_camera(f.scene.world()) else {
		return;
	};
	if f.script.has_active_loaded_script(f.scene, cam_entity) {
		return;
	}
	let (move_right, move_forward) = f.input.touch_move_axis();
	let (look_dx, look_dy) = f.input.touch_look_delta();
	let looking = look_dx.abs() > 1e-4 || look_dy.abs() > 1e-4;
	let moving = move_right.abs() > 1e-4 || move_forward.abs() > 1e-4;
	if !(looking || moving) {
		return;
	}
	let Ok(mut tf) = f.scene.world_mut().get::<&mut mochi_ecs::LocalTransform>(cam_entity) else {
		return;
	};
	if looking {
		let sensitivity = 0.0045_f32;
		let yaw = Quat::from_axis_angle(Vec3::new(0.0, 1.0, 0.0), Rad::new(-look_dx * sensitivity));
		let r1 = (yaw * tf.rotation).normalize();
		let local_right = r1 * Vec3::new(1.0, 0.0, 0.0);
		let pitch = Quat::from_axis_angle(local_right, Rad::new(-look_dy * sensitivity));
		let candidate = (pitch * r1).normalize();
		// Stops the view from flipping past straight up or down.
		let cand_up = candidate * Vec3::new(0.0, 1.0, 0.0);
		tf.rotation = if cand_up.y > 0.05 { candidate } else { r1 };
	}
	if moving {
		let speed = 6.0_f32 * f.dt;
		let forward = tf.rotation * Vec3::new(0.0, 0.0, -1.0);
		let right = tf.rotation * Vec3::new(1.0, 0.0, 0.0);
		tf.translation += forward * (move_forward * speed) + right * (move_right * speed);
	}
}

fn navigation(f: &mut Frame) {
	if f.options.physics {
		mochi_nav::update_navigation(f.scene, f.sim_dt, Some(f.physics));
	}
}

fn timelines(f: &mut Frame) {
	if !f.options.animations {
		return;
	}
	f.assets.resolve_timelines(f.scene);
	for (entity, sound) in mochi_animation::update_timelines(f.scene.world_mut(), f.assets.registry(), f.sim_dt) {
		let position = sound.spatial.then(|| mochi_ecs::world_pose(f.scene.world(), entity).translation);
		let request = SoundPlayRequest { path: sound.path, volume: sound.volume.clamp(0.0, 4.0), position, bus: None, stream: false, looping: false };
		f.script.link_mut().commands.push(EngineCommand::PlaySound(request));
	}
}

fn tweens(f: &mut Frame) {
	if f.options.animations {
		mochi_script::update_tweens(f.scene, f.sim_dt);
	}
}

fn animation(f: &mut Frame) {
	if f.options.animations {
		mochi_animation::update_animations(f.scene.world_mut(), f.sim_dt);
		mochi_rendering::update_sprite_animators(f.scene.world_mut(), f.sim_dt);
	}
}

fn particles(f: &mut Frame) {
	if f.options.particles {
		mochi_rendering::update_particles(f.scene.world_mut(), f.sim_dt);
	}
}

fn audio(f: &mut Frame) {
	if let Some(audio) = f.audio.as_deref_mut()
		&& f.options.audio
	{
		let t = Instant::now();
		f.audio_sync.update(audio, f.scene, f.assets, f.config, f.dt);
		audio.update();
		f.budget.audio_ns += t.elapsed().as_nanos() as u64;
	}
}


/// Carries out what the scripts asked for this frame, in the order they asked.
fn apply_commands(f: &mut Frame) {
	let mut bus_requests = Vec::new();
	for command in f.script.link_mut().take_commands() {
		match command {
			EngineCommand::PostProcess(request) => apply_post_process(f.scene, request),
			EngineCommand::Scene(request) => apply_scene_request(f, request),
			EngineCommand::PlaySound(request) => {
				if let Some(audio) = f.audio.as_deref_mut().filter(|_| f.options.audio) {
					f.audio_sync.play_requested_sounds(audio, f.assets, f.config, vec![request]);
				}
			}
			EngineCommand::StopMusic => {
				if let Some(audio) = f.audio.as_deref_mut().filter(|_| f.options.audio) {
					f.audio_sync.stop_music(audio);
				}
			}
			EngineCommand::AudioBus(request) => bus_requests.push(request),
			EngineCommand::Hitstop(seconds) => *f.hitstop_remaining = f.hitstop_remaining.max(seconds),
			EngineCommand::CaptureCursor(captured) => f.outcome.cursor_captured = Some(captured),
			EngineCommand::BindAction(name, binding) => f.input.bind_action(&name, binding),
			EngineCommand::ClearAction(name) => f.input.clear_action(&name),
			EngineCommand::AntiAliasing(mode) => f.outcome.aa_mode = Some(mode),
			EngineCommand::Msaa(samples) => f.outcome.msaa = Some(samples),
			EngineCommand::FrameGeneration(enabled) => f.outcome.frame_gen = Some(enabled),
			EngineCommand::Exit => {
				if !f.outcome.exit_requested {
					mochi_log!("Exit requested by script, shutting down");
				}
				f.outcome.exit_requested = true;
			}
		}
	}
	if f.outcome.aa_mode.is_some() {
		f.outcome.msaa = None;
	}
	if let Some(audio) = f.audio.as_deref_mut().filter(|_| f.options.audio)
		&& let Some(volumes) = f.audio_sync.apply_bus_requests(audio, bus_requests)
	{
		f.script.link_mut().status.bus_volumes = volumes;
	}
}

fn apply_post_process(scene: &mut Scene, request: PostProcessRequest) {
	let world = scene.world_mut();
	match request {
		PostProcessRequest::EffectEnabled { effect, enabled } => match environment_mut::<PostProcessSettings>(world).effect_mut(&effect) {
			Some(slot) => slot.enabled = enabled,
			None => mochi_warn!("The scene has no post effect '{effect}'"),
		},
		PostProcessRequest::EffectParam { effect, name, value } => match environment_mut::<PostProcessSettings>(world).effect_mut(&effect) {
			Some(slot) if slot.param(&name).is_some() || slot.loaded.is_none() => match slot.params.iter_mut().find(|p| p.name == name) {
				Some(p) => p.value = value,
				None => slot.params.push(PostParamValue { name, value }),
			},
			Some(_) => mochi_warn!("Post effect '{effect}' has no parameter '{name}'"),
			None => mochi_warn!("The scene has no post effect '{effect}'"),
		},
		PostProcessRequest::Exposure(e) => environment_mut::<ExposureSettings>(world).exposure = e,
		PostProcessRequest::SkyMode(mode) => environment_mut::<SkySettings>(world).mode = mode,
		PostProcessRequest::IblIntensity(i) => environment_mut::<SkySettings>(world).ibl_intensity = i,
		PostProcessRequest::SkyRotation(deg) => environment_mut::<SkySettings>(world).rotation_deg = deg,
		PostProcessRequest::SunAngles { elevation_deg, azimuth_deg } => {
			let sky = environment_mut::<SkySettings>(world);
			sky.sync_with_directional_light = false;
			(sky.sun_elevation_deg, sky.sun_azimuth_deg) = (elevation_deg, azimuth_deg);
		}
		PostProcessRequest::Ssao { enabled, radius, intensity } => {
			let ao = environment_mut::<AmbientOcclusionSettings>(world);
			(ao.enabled, ao.radius, ao.intensity) = (enabled, radius, intensity);
		}
		PostProcessRequest::GlobalIllumination { mode, intensity, radius } => {
			let gi = environment_mut::<GlobalIlluminationSettings>(world);
			(gi.mode, gi.intensity, gi.radius) = (GiMode::from_i32(mode), intensity, radius);
		}
		PostProcessRequest::Fog { enabled, density, height_falloff, base_height } => {
			let fog = environment_mut::<FogSettings>(world);
			(fog.enabled, fog.density, fog.height_falloff, fog.base_height) = (enabled, density, height_falloff, base_height);
		}
		PostProcessRequest::VolumetricFog { enabled, distance, anisotropy, light_scattering } => {
			let fog = environment_mut::<FogSettings>(world);
			(fog.volumetric, fog.volume_distance, fog.anisotropy, fog.light_scattering) = (enabled, distance, anisotropy, light_scattering);
		}
		PostProcessRequest::FogColor(color) => environment_mut::<FogSettings>(world).color = color,
		PostProcessRequest::AmbientLight([r, g, b]) => environment_mut::<AmbientLight>(world).0 = [r, g, b, 1.0],
		PostProcessRequest::AutoExposure { enabled, min_ev, max_ev } => {
			let exposure = environment_mut::<ExposureSettings>(world);
			(exposure.auto, exposure.min_ev, exposure.max_ev) = (enabled, min_ev, max_ev);
		}
	}
}

fn apply_scene_request(f: &mut Frame, request: SceneRequest) {
	match request {
		SceneRequest::SpawnPrefab { path, position, rotation } => {
			let position = mochi_math::Vec3::new(position[0], position[1], position[2]);
			let rotation = mochi_math::Quat::new(rotation[0], rotation[1], rotation[2], rotation[3]);
			match f.assets.instantiate_prefab(&path, position, rotation, f.device, f.alloc, f.uploader, f.rendering, f.scene) {
				Ok(_) => f.physics.sync(f.scene.world()),
				Err(err) => mochi_error!("Could not spawn prefab '{path}': {err}"),
			}
		}
		SceneRequest::LoadScene(path) => {
			let scene_rel = path.strip_suffix(".ron").unwrap_or(&path).to_string();
			f.device.wait_idle();
			f.script.shutdown_scene(f.scene, f.physics, f.input, f.time);
			f.physics.clear();
			*f.scene = Scene::new();
			match f.assets.load_scene(&scene_rel, f.device, f.alloc, f.uploader, f.rendering, f.scene) {
				Ok(_) => {
					mochi_log!("Loaded scene '{scene_rel}'");
					crate::engine::apply_scene_physics(f.physics, f.scene);
				}
				Err(err) => mochi_error!("Could not load scene '{scene_rel}': {err}"),
			}
		}
	}
}


#[cfg(test)]
mod tests {
	use std::sync::Arc;

	use mochi_files::msprite::{SpriteGrid, SpriteSheet, SpriteTile, TileShape};
	use mochi_files::mtilemap::TilemapSource;
	use mochi_rendering::LoadedSpriteSheet;

	use super::*;

	#[test]
	fn colliders_follow_the_tiles() {
		let tile = |shape| SpriteTile { shape, ..Default::default() };
		let slope = TileShape::Polygon(vec![[0.0, 8.0], [8.0, 0.0], [8.0, 8.0]]);
		let sheet = SpriteSheet {
			texture: "a.png".into(),
			grid: SpriteGrid { cell: [8, 8], ..Default::default() },
			tiles: [(0, tile(TileShape::Full)), (1, SpriteTile { one_way: true, ..tile(slope) })].into(),
			..Default::default()
		};
		let map = TilemapSource { sheet: String::new(), rows: vec!["1 0 0".into()] }.parse().unwrap();
		let state = TilemapState::new(String::new(), Some((map, Arc::new(LoadedSpriteSheet::new(sheet, 16, 8).unwrap()))));
		let mut world = World::new();
		let entity = world.spawn((state, Sprite::default(), TilemapCollider::default()));

		tilemap_shapes(&mut world);
		let first = TilemapColliderShapes::clone(&world.get::<&TilemapColliderShapes>(entity).unwrap());
		assert_eq!(first.shapes[0], (Vec3::new(0.5, 0.0, 0.0), ColliderShape::box_shape(1.0, 0.5, 1.0)));
		assert!(matches!(&first.one_way[0].1, ColliderShape::ConvexHull { vertices } if vertices.len() == 6));
		tilemap_shapes(&mut world);
		assert_eq!(*world.get::<&TilemapColliderShapes>(entity).unwrap(), first);
		assert!(world.get::<&mut TilemapState>(entity).unwrap().set_tile(2, 0, None));
		tilemap_shapes(&mut world);
		let shapes = world.get::<&TilemapColliderShapes>(entity).unwrap();
		assert_eq!(shapes.shapes[0], (Vec3::ZERO, ColliderShape::box_shape(0.5, 0.5, 1.0)));
	}
}
