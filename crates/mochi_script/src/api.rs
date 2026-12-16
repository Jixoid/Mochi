// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın

#![allow(clippy::not_unsafe_ptr_arg_deref)]


use std::cell::RefCell;
use std::ffi::CStr;
use std::ptr::NonNull;
use std::sync::Mutex;
use mochi_except::mochi_warn;
use mochi_input::Input;
use mochi_phi::{BodyHandle, PhysicsWorld, Ray};
use mochi_scene::{
	AnimationPlayerComponent, AnimatorComponent, AudioSourceComponent, NavAgentComponent, CameraComponent, CharacterControllerComponent, Children, ColliderComponent, IkComponent,
	LookAtIkConstraint, MeshRendererComponent, TwoBoneIkConstraint,
	NameComponent, Parent, ParticleEmitterComponent, PointLightComponent, RigidBodyComponent, ScriptVarsComponent, SkeletonComponent,
	SpotLightComponent, SubmeshPart, TagComponent, TransformComponent,
};
use mochi_rhi::MsaaSamples;
use mochi_rendering::AntiAliasingMode;
use crate::ScriptComponent;


#[repr(C)]
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct CVec3 {
	pub x: f32,
	pub y: f32,
	pub z: f32,
}

#[repr(C)]
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct CRaycastHit {
	pub entity: u64,
	pub point: CVec3,
	pub normal: CVec3,
	pub distance: f32,
}

pub struct ScriptContext {
	pub world: NonNull<hecs::World>,
	/// `None` when the context was built from a bare world (tween calls are then no-ops).
	pub tweens: Option<NonNull<mochi_scene::TweenSystem>>,
	/// The scene's navmesh, if it has one.
	pub navmesh: Option<NonNull<mochi_nav::NavMesh>>,
	pub physics: NonNull<PhysicsWorld>,
	pub input: NonNull<Input>,
	pub time: f32,
}

thread_local! {
	static CURRENT_CONTEXT: RefCell<Option<ScriptContext>> = const { RefCell::new(None) };
}

pub struct ContextGuard;

impl ContextGuard {
	pub fn new(world: &mut hecs::World, physics: &mut PhysicsWorld, input: &Input, time: f32) -> Self {
		CURRENT_CONTEXT.with(|ctx| {
			*ctx.borrow_mut() = Some(ScriptContext {
				world: NonNull::from(world),
				tweens: None,
				navmesh: None,
				physics: NonNull::from(physics),
				input: NonNull::from(input),
				time,
			});
		});
		Self
	}

	pub fn with_scene(scene: &mut mochi_scene::Scene, physics: &mut PhysicsWorld, input: &Input, time: f32) -> Self {
		let (world, tweens, navmesh) = scene.parts_mut();
		CURRENT_CONTEXT.with(|ctx| {
			*ctx.borrow_mut() = Some(ScriptContext {
				world: NonNull::from(world),
				tweens: Some(NonNull::from(tweens)),
				navmesh: navmesh.map(NonNull::from),
				physics: NonNull::from(physics),
				input: NonNull::from(input),
				time,
			});
		});
		Self
	}
}

impl Drop for ContextGuard {
	fn drop(&mut self) {
		CURRENT_CONTEXT.with(|ctx| {
			*ctx.borrow_mut() = None;
		});
	}
}


fn with_transform_mut<F: FnOnce(&mut TransformComponent)>(entity_id: u64, f: F) {
	let entity = match hecs::Entity::from_bits(entity_id) {
		Some(e) => e,
		None => return,
	};
	CURRENT_CONTEXT.with(|ctx| {
		if let Some(ctx) = ctx.borrow().as_ref() {
			let world = unsafe { &mut *ctx.world.as_ptr() };
			if let Ok(mut transform) = world.get::<&mut TransformComponent>(entity) {
				f(&mut transform);
			}
		}
	});
}

fn with_transform<F: FnOnce(&TransformComponent)>(entity_id: u64, f: F) {
	let entity = match hecs::Entity::from_bits(entity_id) {
		Some(e) => e,
		None => return,
	};
	CURRENT_CONTEXT.with(|ctx| {
		if let Some(ctx) = ctx.borrow().as_ref() {
			let world = unsafe { &*ctx.world.as_ptr() };
			if let Ok(transform) = world.get::<&TransformComponent>(entity) {
				f(&transform);
			}
		}
	});
}


#[unsafe(no_mangle)]
pub extern "C" fn mochi_get_position(entity_id: u64, out_pos: *mut CVec3) {
	if out_pos.is_null() {
		return;
	}
	with_transform(entity_id, |t| unsafe {
		(*out_pos).x = t.translation.x;
		(*out_pos).y = t.translation.y;
		(*out_pos).z = t.translation.z;
	});
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_set_position(entity_id: u64, in_pos: *const CVec3) {
	if in_pos.is_null() {
		return;
	}
	let pos = unsafe { *in_pos };
	with_transform_mut(entity_id, |t| {
		t.translation = mochi_math::Vec3::new(pos.x, pos.y, pos.z);
	});
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_rotate(entity_id: u64, dx: f32, dy: f32, dz: f32) {
	with_transform_mut(entity_id, |t| {
		let rx = mochi_math::Quat::from_axis_angle(mochi_math::Vec3::new(1.0, 0.0, 0.0), mochi_math::Rad::new(dx));
		let ry = mochi_math::Quat::from_axis_angle(mochi_math::Vec3::new(0.0, 1.0, 0.0), mochi_math::Rad::new(dy));
		let rz = mochi_math::Quat::from_axis_angle(mochi_math::Vec3::new(0.0, 0.0, 1.0), mochi_math::Rad::new(dz));
		let delta = (ry * rx * rz).normalize();
		t.rotation = (t.rotation * delta).normalize();
	});
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_move_relative(entity_id: u64, forward_delta: f32, right_delta: f32, up_delta: f32) {
	with_transform_mut(entity_id, |t| {
		let forward = t.rotation * mochi_math::Vec3::new(0.0, 0.0, -1.0);
		let right = t.rotation * mochi_math::Vec3::new(1.0, 0.0, 0.0);
		let up = mochi_math::Vec3::new(0.0, 1.0, 0.0);
		t.translation += forward * forward_delta + right * right_delta + up * up_delta;
	});
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_camera_look(entity_id: u64, pitch_delta: f32, yaw_delta: f32) {
	with_transform_mut(entity_id, |t| {
		let yaw_rot = mochi_math::Quat::from_axis_angle(mochi_math::Vec3::new(0.0, 1.0, 0.0), mochi_math::Rad::new(yaw_delta));
		let r1 = (yaw_rot * t.rotation).normalize();
		let local_right = r1 * mochi_math::Vec3::new(1.0, 0.0, 0.0);
		let pitch_rot = mochi_math::Quat::from_axis_angle(local_right, mochi_math::Rad::new(pitch_delta));
		t.rotation = (pitch_rot * r1).normalize();
	});
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_get_scale(entity_id: u64, out_scale: *mut CVec3) {
	if out_scale.is_null() {
		return;
	}
	with_transform(entity_id, |t| unsafe {
		(*out_scale).x = t.scale.x;
		(*out_scale).y = t.scale.y;
		(*out_scale).z = t.scale.z;
	});
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_set_scale(entity_id: u64, in_scale: *const CVec3) {
	if in_scale.is_null() {
		return;
	}
	let s = unsafe { *in_scale };
	with_transform_mut(entity_id, |t| {
		t.scale = mochi_math::Vec3::new(s.x, s.y, s.z);
	});
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_is_key_down(keycode: i32) -> bool {
	CURRENT_CONTEXT.with(|ctx| {
		if let Some(ctx) = ctx.borrow().as_ref() {
			let input = unsafe { ctx.input.as_ref() };
			input.is_key_down(keycode as u32)
		} else {
			false
		}
	})
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_is_key_just_pressed(keycode: i32) -> bool {
	CURRENT_CONTEXT.with(|ctx| {
		if let Some(ctx) = ctx.borrow().as_ref() {
			let input = unsafe { ctx.input.as_ref() };
			input.is_key_just_pressed(keycode as u32)
		} else {
			false
		}
	})
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_is_key_just_released(keycode: i32) -> bool {
	CURRENT_CONTEXT.with(|ctx| {
		if let Some(ctx) = ctx.borrow().as_ref() {
			let input = unsafe { ctx.input.as_ref() };
			input.is_key_just_released(keycode as u32)
		} else {
			false
		}
	})
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_is_mouse_button_down(button: i32) -> bool {
	CURRENT_CONTEXT.with(|ctx| {
		if let Some(ctx) = ctx.borrow().as_ref() {
			let input = unsafe { ctx.input.as_ref() };
			input.is_mouse_button_down(button as u8)
		} else {
			false
		}
	})
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_is_mouse_button_just_pressed(button: i32) -> bool {
	CURRENT_CONTEXT.with(|ctx| {
		if let Some(ctx) = ctx.borrow().as_ref() {
			let input = unsafe { ctx.input.as_ref() };
			input.is_mouse_button_just_pressed(button as u8)
		} else {
			false
		}
	})
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_is_mouse_button_just_released(button: i32) -> bool {
	CURRENT_CONTEXT.with(|ctx| {
		if let Some(ctx) = ctx.borrow().as_ref() {
			let input = unsafe { ctx.input.as_ref() };
			input.is_mouse_button_just_released(button as u8)
		} else {
			false
		}
	})
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_get_mouse_delta(out_dx: *mut f32, out_dy: *mut f32) {
	CURRENT_CONTEXT.with(|ctx| {
		if let Some(ctx) = ctx.borrow().as_ref() {
			let input = unsafe { ctx.input.as_ref() };
			let (dx, dy) = input.mouse_delta();
			if !out_dx.is_null() {
				unsafe {
					*out_dx = dx;
				}
			}
			if !out_dy.is_null() {
				unsafe {
					*out_dy = dy;
				}
			}
		}
	});
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_get_mouse_wheel() -> f32 {
	CURRENT_CONTEXT.with(|ctx| {
		if let Some(ctx) = ctx.borrow().as_ref() {
			let input = unsafe { ctx.input.as_ref() };
			input.mouse_wheel_delta()
		} else {
			0.0
		}
	})
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_get_time() -> f32 {
	CURRENT_CONTEXT.with(|ctx| ctx.borrow().as_ref().map(|c| c.time).unwrap_or(0.0))
}

static TIME_SCALE_BITS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1.0f32.to_bits());
static REQUESTED_HITSTOP_BITS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0.0f32.to_bits());
static HITSTOP_ACTIVE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn current_time_scale() -> f32 {
	f32::from_bits(TIME_SCALE_BITS.load(std::sync::atomic::Ordering::Relaxed))
}

pub fn take_requested_hitstop() -> f32 {
	f32::from_bits(REQUESTED_HITSTOP_BITS.swap(0.0f32.to_bits(), std::sync::atomic::Ordering::AcqRel))
}

pub fn set_hitstop_active(active: bool) {
	HITSTOP_ACTIVE.store(active, std::sync::atomic::Ordering::Relaxed);
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_set_time_scale(scale: f32) {
	let clamped = if scale.is_finite() { scale.clamp(0.0, 4.0) } else { 1.0 };
	TIME_SCALE_BITS.store(clamped.to_bits(), std::sync::atomic::Ordering::Relaxed);
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_get_time_scale() -> f32 {
	current_time_scale()
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_trigger_hitstop(seconds: f32) {
	if !seconds.is_finite() || seconds <= 0.0 {
		return;
	}
	let clamped = seconds.clamp(0.0, 2.0);
	let mut prev = f32::from_bits(REQUESTED_HITSTOP_BITS.load(std::sync::atomic::Ordering::Relaxed));
	while clamped > prev {
		match REQUESTED_HITSTOP_BITS.compare_exchange_weak(
			prev.to_bits(),
			clamped.to_bits(),
			std::sync::atomic::Ordering::AcqRel,
			std::sync::atomic::Ordering::Relaxed,
		) {
			Ok(_) => break,
			Err(actual) => prev = f32::from_bits(actual),
		}
	}
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_is_hitstop_active() -> bool {
	HITSTOP_ACTIVE.load(std::sync::atomic::Ordering::Relaxed)
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_get_forward(entity_id: u64, out_dir: *mut CVec3) {
	if out_dir.is_null() {
		return;
	}
	with_transform(entity_id, |t| {
		let f = t.rotation * mochi_math::Vec3::new(0.0, 0.0, -1.0);
		unsafe {
			*out_dir = CVec3 { x: f.x, y: f.y, z: f.z };
		}
	});
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_get_right(entity_id: u64, out_dir: *mut CVec3) {
	if out_dir.is_null() {
		return;
	}
	with_transform(entity_id, |t| {
		let r = t.rotation * mochi_math::Vec3::new(1.0, 0.0, 0.0);
		unsafe {
			*out_dir = CVec3 { x: r.x, y: r.y, z: r.z };
		}
	});
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_get_up(entity_id: u64, out_dir: *mut CVec3) {
	if out_dir.is_null() {
		return;
	}
	with_transform(entity_id, |t| {
		let u = t.rotation * mochi_math::Vec3::new(0.0, 1.0, 0.0);
		unsafe {
			*out_dir = CVec3 { x: u.x, y: u.y, z: u.z };
		}
	});
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_get_camera_fov(entity_id: u64) -> f32 {
	let Some(entity) = hecs::Entity::from_bits(entity_id) else {
		return 60.0;
	};
	CURRENT_CONTEXT.with(|ctx| {
		if let Some(ctx) = ctx.borrow().as_ref() {
			let world = unsafe { &*ctx.world.as_ptr() };
			if let Ok(cam) = world.get::<&CameraComponent>(entity) {
				return cam.fov_deg;
			}
		}
		60.0
	})
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_set_camera_fov(entity_id: u64, fov_deg: f32) {
	if !fov_deg.is_finite() {
		return;
	}
	let Some(entity) = hecs::Entity::from_bits(entity_id) else {
		return;
	};
	CURRENT_CONTEXT.with(|ctx| {
		if let Some(ctx) = ctx.borrow().as_ref() {
			let world = unsafe { &mut *ctx.world.as_ptr() };
			if let Ok(mut cam) = world.get::<&mut CameraComponent>(entity) {
				cam.fov_deg = fov_deg.clamp(20.0, 150.0);
			}
		}
	});
}

static REQUESTED_MSAA: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
static CURRENT_MSAA: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1);

pub fn take_requested_msaa() -> Option<MsaaSamples> {
	let val = REQUESTED_MSAA.swap(0, std::sync::atomic::Ordering::Relaxed);
	if val == 0 { None } else { Some(MsaaSamples::from_u32(val)) }
}

pub fn set_current_msaa(samples: MsaaSamples) {
	CURRENT_MSAA.store(samples.count(), std::sync::atomic::Ordering::Relaxed);
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_set_msaa(samples: i32) {
	REQUESTED_MSAA.store((samples.max(1)) as u32, std::sync::atomic::Ordering::Relaxed);
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_get_msaa() -> i32 {
	CURRENT_MSAA.load(std::sync::atomic::Ordering::Relaxed) as i32
}

static REQUESTED_AA_MODE: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(-1);
static CURRENT_AA_MODE: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);

pub fn take_requested_aa_mode() -> Option<AntiAliasingMode> {
	let val = REQUESTED_AA_MODE.swap(-1, std::sync::atomic::Ordering::Relaxed);
	if val < 0 { None } else { Some(AntiAliasingMode::from_i32(val)) }
}

pub fn set_current_aa_mode(mode: AntiAliasingMode) {
	CURRENT_AA_MODE.store(mode.to_i32(), std::sync::atomic::Ordering::Relaxed);
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_set_aa_mode(mode: i32) {
	REQUESTED_AA_MODE.store(mode, std::sync::atomic::Ordering::Relaxed);
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_get_aa_mode() -> i32 {
	CURRENT_AA_MODE.load(std::sync::atomic::Ordering::Relaxed)
}

static REQUESTED_FRAME_GEN: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(-1);
static CURRENT_FRAME_GEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn take_requested_frame_gen() -> Option<bool> {
	let val = REQUESTED_FRAME_GEN.swap(-1, std::sync::atomic::Ordering::Relaxed);
	if val < 0 { None } else { Some(val != 0) }
}

pub fn set_current_frame_gen(enabled: bool) {
	CURRENT_FRAME_GEN.store(enabled, std::sync::atomic::Ordering::Relaxed);
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_set_frame_generation(enabled: bool) {
	REQUESTED_FRAME_GEN.store(if enabled { 1 } else { 0 }, std::sync::atomic::Ordering::Relaxed);
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_is_frame_generation_enabled() -> bool {
	CURRENT_FRAME_GEN.load(std::sync::atomic::Ordering::Relaxed)
}

#[derive(Debug, Clone, Copy)]
pub enum PostProcessRequest {
	Tonemapper(mochi_scene::Tonemapper),
	Exposure(f32),
	Bloom {
		enabled: bool,
		threshold: f32,
		intensity: f32,
	},
	ColorGrading {
		contrast: f32,
		saturation: f32,
		temperature: f32,
		tint: f32,
	},
	Vignette {
		intensity: f32,
		smoothness: f32,
	},
	SkyMode(mochi_scene::SkyMode),
	IblIntensity(f32),
	SkyRotation(f32),
	SunAngles {
		elevation_deg: f32,
		azimuth_deg: f32,
	},
	Ssao {
		enabled: bool,
		radius: f32,
		intensity: f32,
	},
	Fog {
		enabled: bool,
		density: f32,
		height_falloff: f32,
		base_height: f32,
	},
	FogColor([f32; 3]),
	AutoExposure {
		enabled: bool,
		min_ev: f32,
		max_ev: f32,
	},
}

static REQUESTED_POST_PROCESS: std::sync::Mutex<Vec<PostProcessRequest>> = std::sync::Mutex::new(Vec::new());

pub fn take_requested_post_process() -> Vec<PostProcessRequest> {
	let mut guard = REQUESTED_POST_PROCESS.lock().unwrap();
	std::mem::take(&mut *guard)
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_set_tonemapper(mode: i32) {
	REQUESTED_POST_PROCESS
		.lock()
		.unwrap()
		.push(PostProcessRequest::Tonemapper(mochi_scene::Tonemapper::from_i32(mode)));
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_set_exposure(exposure: f32) {
	REQUESTED_POST_PROCESS
		.lock()
		.unwrap()
		.push(PostProcessRequest::Exposure(exposure.max(0.0)));
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_set_bloom(enabled: bool, threshold: f32, intensity: f32) {
	REQUESTED_POST_PROCESS.lock().unwrap().push(PostProcessRequest::Bloom {
		enabled,
		threshold: threshold.max(0.0),
		intensity: intensity.max(0.0),
	});
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_set_color_grading(contrast: f32, saturation: f32, temperature: f32, tint: f32) {
	REQUESTED_POST_PROCESS.lock().unwrap().push(PostProcessRequest::ColorGrading {
		contrast: contrast.max(0.0),
		saturation: saturation.max(0.0),
		temperature,
		tint,
	});
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_set_vignette(intensity: f32, smoothness: f32) {
	REQUESTED_POST_PROCESS.lock().unwrap().push(PostProcessRequest::Vignette {
		intensity: intensity.clamp(0.0, 1.0),
		smoothness: smoothness.clamp(0.01, 1.0),
	});
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_set_sky_mode(mode: i32) {
	REQUESTED_POST_PROCESS
		.lock()
		.unwrap()
		.push(PostProcessRequest::SkyMode(mochi_scene::SkyMode::from_i32(mode)));
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_set_ibl_intensity(intensity: f32) {
	REQUESTED_POST_PROCESS
		.lock()
		.unwrap()
		.push(PostProcessRequest::IblIntensity(intensity.max(0.0)));
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_set_sky_rotation(deg: f32) {
	REQUESTED_POST_PROCESS.lock().unwrap().push(PostProcessRequest::SkyRotation(deg));
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_set_sun_angles(elevation_deg: f32, azimuth_deg: f32) {
	REQUESTED_POST_PROCESS.lock().unwrap().push(PostProcessRequest::SunAngles {
		elevation_deg,
		azimuth_deg,
	});
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_set_ssao(enabled: bool, radius: f32, intensity: f32) {
	REQUESTED_POST_PROCESS.lock().unwrap().push(PostProcessRequest::Ssao {
		enabled,
		radius: radius.max(0.01),
		intensity: intensity.max(0.0),
	});
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_set_fog(enabled: bool, density: f32, height_falloff: f32, base_height: f32) {
	REQUESTED_POST_PROCESS.lock().unwrap().push(PostProcessRequest::Fog {
		enabled,
		density: density.max(0.0),
		height_falloff: height_falloff.max(0.0),
		base_height,
	});
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_set_fog_color(r: f32, g: f32, b: f32) {
	REQUESTED_POST_PROCESS
		.lock()
		.unwrap()
		.push(PostProcessRequest::FogColor([r.max(0.0), g.max(0.0), b.max(0.0)]));
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_set_auto_exposure(enabled: bool, min_ev: f32, max_ev: f32) {
	REQUESTED_POST_PROCESS.lock().unwrap().push(PostProcessRequest::AutoExposure {
		enabled,
		min_ev,
		max_ev: max_ev.max(min_ev),
	});
}

#[derive(Debug, Clone)]
pub enum SceneRequest {
	SpawnPrefab {
		path: String,
		position: [f32; 3],
		rotation: [f32; 4],
	},
	LoadScene(String),
}

static REQUESTED_SCENE_OPS: Mutex<Vec<SceneRequest>> = Mutex::new(Vec::new());

pub fn take_requested_scene_ops() -> Vec<SceneRequest> {
	let mut guard = REQUESTED_SCENE_OPS.lock().unwrap();
	std::mem::take(&mut *guard)
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_spawn_prefab(
	path_ptr: *const u8,
	path_len: usize,
	px: f32,
	py: f32,
	pz: f32,
	rx: f32,
	ry: f32,
	rz: f32,
	rw: f32,
) {
	if let Some(path) = decode_c_str(path_ptr, path_len) {
		REQUESTED_SCENE_OPS.lock().unwrap().push(SceneRequest::SpawnPrefab {
			path,
			position: [px, py, pz],
			rotation: [rx, ry, rz, rw],
		});
	}
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_load_scene(path_ptr: *const u8, path_len: usize) {
	if let Some(path) = decode_c_str(path_ptr, path_len) {
		REQUESTED_SCENE_OPS.lock().unwrap().push(SceneRequest::LoadScene(path));
	}
}

static REQUESTED_CURSOR_CAPTURE: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(-1);
static CURRENT_CURSOR_CAPTURE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn take_requested_cursor_capture() -> Option<bool> {
	let val = REQUESTED_CURSOR_CAPTURE.swap(-1, std::sync::atomic::Ordering::Relaxed);
	if val < 0 { None } else { Some(val != 0) }
}

pub fn set_current_cursor_captured(captured: bool) {
	CURRENT_CURSOR_CAPTURE.store(captured, std::sync::atomic::Ordering::Relaxed);
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_set_cursor_captured(captured: bool) {
	REQUESTED_CURSOR_CAPTURE.store(if captured { 1 } else { 0 }, std::sync::atomic::Ordering::Relaxed);
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_is_cursor_captured() -> bool {
	CURRENT_CURSOR_CAPTURE.load(std::sync::atomic::Ordering::Relaxed)
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_toggle_cursor_capture() {
	let current = CURRENT_CURSOR_CAPTURE.load(std::sync::atomic::Ordering::Relaxed);
	REQUESTED_CURSOR_CAPTURE.store(if !current { 1 } else { 0 }, std::sync::atomic::Ordering::Relaxed);
}

static REQUESTED_EXIT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn take_requested_exit() -> bool {
	REQUESTED_EXIT.swap(false, std::sync::atomic::Ordering::Relaxed)
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_quit() {
	REQUESTED_EXIT.store(true, std::sync::atomic::Ordering::Relaxed);
}

// Spot Light Component API

#[unsafe(no_mangle)]
pub extern "C" fn mochi_has_spot_light(entity_id: u64) -> bool {
	let entity = match hecs::Entity::from_bits(entity_id) {
		Some(e) => e,
		None => return false,
	};
	CURRENT_CONTEXT.with(|ctx| {
		if let Some(ctx) = ctx.borrow().as_ref() {
			let world = unsafe { &*ctx.world.as_ptr() };
			world.get::<&SpotLightComponent>(entity).is_ok()
		} else {
			false
		}
	})
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_get_spot_light_intensity(entity_id: u64) -> f32 {
	let entity = match hecs::Entity::from_bits(entity_id) {
		Some(e) => e,
		None => return 0.0,
	};
	CURRENT_CONTEXT.with(|ctx| {
		if let Some(ctx) = ctx.borrow().as_ref() {
			let world = unsafe { &*ctx.world.as_ptr() };
			if let Ok(light) = world.get::<&SpotLightComponent>(entity) {
				return light.intensity;
			}
		}
		0.0
	})
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_set_spot_light_intensity(entity_id: u64, intensity: f32) {
	let entity = match hecs::Entity::from_bits(entity_id) {
		Some(e) => e,
		None => return,
	};
	CURRENT_CONTEXT.with(|ctx| {
		if let Some(ctx) = ctx.borrow().as_ref() {
			let world = unsafe { &mut *ctx.world.as_ptr() };
			if let Ok(mut light) = world.get::<&mut SpotLightComponent>(entity) {
				light.intensity = intensity;
			}
		}
	});
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_get_spot_light_radius(entity_id: u64) -> f32 {
	let entity = match hecs::Entity::from_bits(entity_id) {
		Some(e) => e,
		None => return 0.0,
	};
	CURRENT_CONTEXT.with(|ctx| {
		if let Some(ctx) = ctx.borrow().as_ref() {
			let world = unsafe { &*ctx.world.as_ptr() };
			if let Ok(light) = world.get::<&SpotLightComponent>(entity) {
				return light.radius;
			}
		}
		0.0
	})
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_set_spot_light_radius(entity_id: u64, radius: f32) {
	let entity = match hecs::Entity::from_bits(entity_id) {
		Some(e) => e,
		None => return,
	};
	CURRENT_CONTEXT.with(|ctx| {
		if let Some(ctx) = ctx.borrow().as_ref() {
			let world = unsafe { &mut *ctx.world.as_ptr() };
			if let Ok(mut light) = world.get::<&mut SpotLightComponent>(entity) {
				light.radius = radius;
			}
		}
	});
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_get_spot_light_cone(entity_id: u64, out_inner_deg: *mut f32, out_outer_deg: *mut f32) {
	let entity = match hecs::Entity::from_bits(entity_id) {
		Some(e) => e,
		None => return,
	};
	CURRENT_CONTEXT.with(|ctx| {
		if let Some(ctx) = ctx.borrow().as_ref() {
			let world = unsafe { &*ctx.world.as_ptr() };
			if let Ok(light) = world.get::<&SpotLightComponent>(entity) {
				if !out_inner_deg.is_null() {
					unsafe { *out_inner_deg = light.inner_cone_angle_deg };
				}
				if !out_outer_deg.is_null() {
					unsafe { *out_outer_deg = light.outer_cone_angle_deg };
				}
			}
		}
	});
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_set_spot_light_cone(entity_id: u64, inner_deg: f32, outer_deg: f32) {
	let entity = match hecs::Entity::from_bits(entity_id) {
		Some(e) => e,
		None => return,
	};
	CURRENT_CONTEXT.with(|ctx| {
		if let Some(ctx) = ctx.borrow().as_ref() {
			let world = unsafe { &mut *ctx.world.as_ptr() };
			if let Ok(mut light) = world.get::<&mut SpotLightComponent>(entity) {
				light.inner_cone_angle_deg = inner_deg;
				light.outer_cone_angle_deg = outer_deg;
			}
		}
	});
}

// Point Light Component API

#[unsafe(no_mangle)]
pub extern "C" fn mochi_has_point_light(entity_id: u64) -> bool {
	let entity = match hecs::Entity::from_bits(entity_id) {
		Some(e) => e,
		None => return false,
	};
	CURRENT_CONTEXT.with(|ctx| {
		if let Some(ctx) = ctx.borrow().as_ref() {
			let world = unsafe { &*ctx.world.as_ptr() };
			world.get::<&PointLightComponent>(entity).is_ok()
		} else {
			false
		}
	})
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_get_point_light_intensity(entity_id: u64) -> f32 {
	let entity = match hecs::Entity::from_bits(entity_id) {
		Some(e) => e,
		None => return 0.0,
	};
	CURRENT_CONTEXT.with(|ctx| {
		if let Some(ctx) = ctx.borrow().as_ref() {
			let world = unsafe { &*ctx.world.as_ptr() };
			if let Ok(light) = world.get::<&PointLightComponent>(entity) {
				return light.intensity;
			}
		}
		0.0
	})
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_set_point_light_intensity(entity_id: u64, intensity: f32) {
	let entity = match hecs::Entity::from_bits(entity_id) {
		Some(e) => e,
		None => return,
	};
	CURRENT_CONTEXT.with(|ctx| {
		if let Some(ctx) = ctx.borrow().as_ref() {
			let world = unsafe { &mut *ctx.world.as_ptr() };
			if let Ok(mut light) = world.get::<&mut PointLightComponent>(entity) {
				light.intensity = intensity;
			}
		}
	});
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_get_point_light_radius(entity_id: u64) -> f32 {
	let entity = match hecs::Entity::from_bits(entity_id) {
		Some(e) => e,
		None => return 0.0,
	};
	CURRENT_CONTEXT.with(|ctx| {
		if let Some(ctx) = ctx.borrow().as_ref() {
			let world = unsafe { &*ctx.world.as_ptr() };
			if let Ok(light) = world.get::<&PointLightComponent>(entity) {
				return light.radius;
			}
		}
		0.0
	})
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_set_point_light_radius(entity_id: u64, radius: f32) {
	let entity = match hecs::Entity::from_bits(entity_id) {
		Some(e) => e,
		None => return,
	};
	CURRENT_CONTEXT.with(|ctx| {
		if let Some(ctx) = ctx.borrow().as_ref() {
			let world = unsafe { &mut *ctx.world.as_ptr() };
			if let Ok(mut light) = world.get::<&mut PointLightComponent>(entity) {
				light.radius = radius;
			}
		}
	});
}


// Particle Emitter Component API

/// Runs `f` on the entity's `ParticleEmitterComponent`, returning `default` when the entity,
/// the component or the script context is missing.
fn with_particle_emitter<R>(entity_id: u64, default: R, f: impl FnOnce(&mut ParticleEmitterComponent) -> R) -> R {
	let Some(entity) = hecs::Entity::from_bits(entity_id) else {
		return default;
	};
	CURRENT_CONTEXT.with(|ctx| {
		if let Some(ctx) = ctx.borrow().as_ref() {
			let world = unsafe { &mut *ctx.world.as_ptr() };
			if let Ok(mut emitter) = world.get::<&mut ParticleEmitterComponent>(entity) {
				return f(&mut emitter);
			}
		}
		default
	})
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_has_particle_emitter(entity_id: u64) -> bool {
	with_particle_emitter(entity_id, false, |_| true)
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_particle_play(entity_id: u64) {
	with_particle_emitter(entity_id, (), |e| e.play());
}

/// Stops emission; with `clear`, live particles are removed immediately.
#[unsafe(no_mangle)]
pub extern "C" fn mochi_particle_stop(entity_id: u64, clear: bool) {
	with_particle_emitter(entity_id, (), |e| e.stop(clear));
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_particle_restart(entity_id: u64) {
	with_particle_emitter(entity_id, (), |e| e.restart());
}

/// Emits `count` particles on the next update, even when the emitter is stopped.
#[unsafe(no_mangle)]
pub extern "C" fn mochi_particle_burst(entity_id: u64, count: u32) {
	with_particle_emitter(entity_id, (), |e| e.burst(count));
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_particle_is_playing(entity_id: u64) -> bool {
	with_particle_emitter(entity_id, false, |e| e.is_playing())
}

/// Number of live particles.
#[unsafe(no_mangle)]
pub extern "C" fn mochi_particle_count(entity_id: u64) -> u32 {
	with_particle_emitter(entity_id, 0, |e| e.particles().len() as u32)
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_particle_set_rate(entity_id: u64, rate: f32) {
	with_particle_emitter(entity_id, (), |e| e.settings.spawn_rate = rate.max(0.0));
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_particle_set_start_color(entity_id: u64, r: f32, g: f32, b: f32, a: f32) {
	with_particle_emitter(entity_id, (), |e| e.settings.start_color = [r, g, b, a]);
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_particle_set_end_color(entity_id: u64, r: f32, g: f32, b: f32, a: f32) {
	with_particle_emitter(entity_id, (), |e| e.settings.end_color = [r, g, b, a]);
}

/// HDR multiplier applied to particle RGB (values > 1 feed Bloom).
#[unsafe(no_mangle)]
pub extern "C" fn mochi_particle_set_intensity(entity_id: u64, intensity: f32) {
	with_particle_emitter(entity_id, (), |e| e.settings.intensity = intensity.max(0.0));
}


// Physics C-ABI

#[unsafe(no_mangle)]
pub extern "C" fn mochi_raycast(
	origin: *const CVec3,
	direction: *const CVec3,
	max_distance: f32,
	mask: u32,
	out_hit: *mut CRaycastHit,
) -> bool {
	if origin.is_null() || direction.is_null() || out_hit.is_null() {
		return false;
	}
	let o = unsafe { *origin };
	let d = unsafe { *direction };
	let ray = Ray::new(
		mochi_math::Vec3::new(o.x, o.y, o.z),
		mochi_math::Vec3::new(d.x, d.y, d.z),
		max_distance,
	)
	.with_mask(mask);

	CURRENT_CONTEXT.with(|ctx| {
		let borrow = ctx.borrow();
		let Some(ctx) = borrow.as_ref() else {
			return false;
		};
		let physics = unsafe { &*ctx.physics.as_ptr() };
		let Some(hit) = physics.raycast(&ray) else {
			return false;
		};

		let world = unsafe { &*ctx.world.as_ptr() };
		let mut hit_entity_bits = 0u64;
		for (entity, rb) in world.query::<&RigidBodyComponent>().iter() {
			if rb.handle == hit.body {
				hit_entity_bits = entity.to_bits().get();
				break;
			}
		}

		unsafe {
			*out_hit = CRaycastHit {
				entity: hit_entity_bits,
				point: CVec3 {
					x: hit.point.x,
					y: hit.point.y,
					z: hit.point.z,
				},
				normal: CVec3 {
					x: hit.normal.x,
					y: hit.normal.y,
					z: hit.normal.z,
				},
				distance: hit.distance,
			};
		}
		true
	})
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_apply_impulse(entity_id: u64, impulse: *const CVec3) {
	if impulse.is_null() {
		return;
	}
	let Some(entity) = hecs::Entity::from_bits(entity_id) else {
		return;
	};
	let imp = unsafe { *impulse };
	CURRENT_CONTEXT.with(|ctx| {
		if let Some(ctx) = ctx.borrow().as_ref() {
			let world = unsafe { &*ctx.world.as_ptr() };
			if let Ok(rb) = world.get::<&RigidBodyComponent>(entity)
				&& rb.handle.is_valid()
			{
				let physics = unsafe { &mut *ctx.physics.as_ptr() };
				let _ = physics.apply_impulse(rb.handle, mochi_math::Vec3::new(imp.x, imp.y, imp.z));
			}
		}
	});
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_apply_force(entity_id: u64, force: *const CVec3) {
	if force.is_null() {
		return;
	}
	let Some(entity) = hecs::Entity::from_bits(entity_id) else {
		return;
	};
	let f = unsafe { *force };
	CURRENT_CONTEXT.with(|ctx| {
		if let Some(ctx) = ctx.borrow().as_ref() {
			let world = unsafe { &*ctx.world.as_ptr() };
			if let Ok(rb) = world.get::<&RigidBodyComponent>(entity)
				&& rb.handle.is_valid()
			{
				let physics = unsafe { &mut *ctx.physics.as_ptr() };
				let _ = physics.apply_force(rb.handle, mochi_math::Vec3::new(f.x, f.y, f.z));
			}
		}
	});
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_set_velocity(entity_id: u64, linear: *const CVec3) {
	if linear.is_null() {
		return;
	}
	let Some(entity) = hecs::Entity::from_bits(entity_id) else {
		return;
	};
	let v = unsafe { *linear };
	CURRENT_CONTEXT.with(|ctx| {
		if let Some(ctx) = ctx.borrow().as_ref() {
			let world = unsafe { &*ctx.world.as_ptr() };
			if let Ok(rb) = world.get::<&RigidBodyComponent>(entity)
				&& rb.handle.is_valid()
			{
				let physics = unsafe { &mut *ctx.physics.as_ptr() };
				let angular = physics.body_velocity(rb.handle).map(|(_, a)| a).unwrap_or(mochi_math::Vec3::ZERO);
				let _ = physics.set_body_velocity(rb.handle, mochi_math::Vec3::new(v.x, v.y, v.z), angular);
			}
		}
	});
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_get_velocity(entity_id: u64, out_linear: *mut CVec3) {
	if out_linear.is_null() {
		return;
	}
	let Some(entity) = hecs::Entity::from_bits(entity_id) else {
		return;
	};
	CURRENT_CONTEXT.with(|ctx| {
		if let Some(ctx) = ctx.borrow().as_ref() {
			let world = unsafe { &*ctx.world.as_ptr() };
			if let Ok(rb) = world.get::<&RigidBodyComponent>(entity)
				&& rb.handle.is_valid()
			{
				let physics = unsafe { &*ctx.physics.as_ptr() };
				if let Ok((lin, _)) = physics.body_velocity(rb.handle) {
					unsafe {
						*out_linear = CVec3 {
							x: lin.x,
							y: lin.y,
							z: lin.z,
						};
					}
				}
			}
		}
	});
}


fn find_entity_for_body(world: &hecs::World, body: BodyHandle) -> u64 {
	if !body.is_valid() {
		return 0;
	}
	for (entity, rb) in world.query::<&RigidBodyComponent>().iter() {
		if rb.handle == body {
			return entity.to_bits().get();
		}
	}
	0
}

fn body_handle_for_entity(world: &hecs::World, entity_id: u64) -> Option<BodyHandle> {
	if entity_id == 0 {
		return None;
	}
	let entity = hecs::Entity::from_bits(entity_id)?;
	let rb = world.get::<&RigidBodyComponent>(entity).ok()?;
	rb.handle.is_valid().then_some(rb.handle)
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_raycast_ignore(
	origin: *const CVec3,
	direction: *const CVec3,
	max_distance: f32,
	mask: u32,
	ignore_entity_id: u64,
	out_hit: *mut CRaycastHit,
) -> bool {
	if origin.is_null() || direction.is_null() || out_hit.is_null() {
		return false;
	}
	let o = unsafe { *origin };
	let d = unsafe { *direction };
	let ray = Ray::new(
		mochi_math::Vec3::new(o.x, o.y, o.z),
		mochi_math::Vec3::new(d.x, d.y, d.z),
		max_distance,
	)
	.with_mask(mask);

	CURRENT_CONTEXT.with(|ctx| {
		let borrow = ctx.borrow();
		let Some(ctx) = borrow.as_ref() else {
			return false;
		};
		let world = unsafe { &*ctx.world.as_ptr() };
		let ignore_body = body_handle_for_entity(world, ignore_entity_id);
		let physics = unsafe { &*ctx.physics.as_ptr() };
		let Some(hit) = physics.raycast_filtered(&ray, ignore_body) else {
			return false;
		};
		let hit_entity_bits = find_entity_for_body(world, hit.body);
		unsafe {
			*out_hit = CRaycastHit {
				entity: hit_entity_bits,
				point: CVec3 {
					x: hit.point.x,
					y: hit.point.y,
					z: hit.point.z,
				},
				normal: CVec3 {
					x: hit.normal.x,
					y: hit.normal.y,
					z: hit.normal.z,
				},
				distance: hit.distance,
			};
		}
		true
	})
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_sweep_sphere(
	origin: *const CVec3,
	radius: f32,
	direction: *const CVec3,
	max_distance: f32,
	mask: u32,
	ignore_entity_id: u64,
	out_hit: *mut CRaycastHit,
) -> bool {
	if origin.is_null() || direction.is_null() || out_hit.is_null() {
		return false;
	}
	let o = unsafe { *origin };
	let d = unsafe { *direction };
	CURRENT_CONTEXT.with(|ctx| {
		let borrow = ctx.borrow();
		let Some(ctx) = borrow.as_ref() else {
			return false;
		};
		let world = unsafe { &*ctx.world.as_ptr() };
		let ignore_body = body_handle_for_entity(world, ignore_entity_id);
		let physics = unsafe { &*ctx.physics.as_ptr() };
		let Some(hit) = physics.sweep_sphere_filtered(
			mochi_math::Vec3::new(o.x, o.y, o.z),
			radius,
			mochi_math::Vec3::new(d.x, d.y, d.z),
			max_distance,
			mask,
			ignore_body,
		) else {
			return false;
		};
		let hit_entity_bits = find_entity_for_body(world, hit.body);
		unsafe {
			*out_hit = CRaycastHit {
				entity: hit_entity_bits,
				point: CVec3 {
					x: hit.point.x,
					y: hit.point.y,
					z: hit.point.z,
				},
				normal: CVec3 {
					x: hit.normal.x,
					y: hit.normal.y,
					z: hit.normal.z,
				},
				distance: hit.distance,
			};
		}
		true
	})
}

#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub extern "C" fn mochi_sweep_capsule(
	origin: *const CVec3,
	radius: f32,
	height: f32,
	direction: *const CVec3,
	max_distance: f32,
	mask: u32,
	ignore_entity_id: u64,
	out_hit: *mut CRaycastHit,
) -> bool {
	if origin.is_null() || direction.is_null() || out_hit.is_null() {
		return false;
	}
	let o = unsafe { *origin };
	let d = unsafe { *direction };
	CURRENT_CONTEXT.with(|ctx| {
		let borrow = ctx.borrow();
		let Some(ctx) = borrow.as_ref() else {
			return false;
		};
		let world = unsafe { &*ctx.world.as_ptr() };
		let ignore_body = body_handle_for_entity(world, ignore_entity_id);
		let physics = unsafe { &*ctx.physics.as_ptr() };
		let Some(hit) = physics.sweep_capsule_filtered(
			mochi_math::Vec3::new(o.x, o.y, o.z),
			radius,
			height,
			mochi_math::Quat::IDENTITY,
			mochi_math::Vec3::new(d.x, d.y, d.z),
			max_distance,
			mask,
			ignore_body,
		) else {
			return false;
		};
		let hit_entity_bits = find_entity_for_body(world, hit.body);
		unsafe {
			*out_hit = CRaycastHit {
				entity: hit_entity_bits,
				point: CVec3 {
					x: hit.point.x,
					y: hit.point.y,
					z: hit.point.z,
				},
				normal: CVec3 {
					x: hit.normal.x,
					y: hit.normal.y,
					z: hit.normal.z,
				},
				distance: hit.distance,
			};
		}
		true
	})
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_overlap_sphere(center: *const CVec3, radius: f32, mask: u32, out_entities: *mut u64, max_count: usize) -> usize {
	if center.is_null() || out_entities.is_null() || max_count == 0 {
		return 0;
	}
	let c = unsafe { *center };
	CURRENT_CONTEXT.with(|ctx| {
		let borrow = ctx.borrow();
		let Some(ctx) = borrow.as_ref() else {
			return 0;
		};
		let world = unsafe { &*ctx.world.as_ptr() };
		let physics = unsafe { &*ctx.physics.as_ptr() };
		let bodies = physics.overlap_sphere(mochi_math::Vec3::new(c.x, c.y, c.z), radius, mask);
		let mut count = 0usize;
		for body in bodies {
			if count >= max_count {
				break;
			}
			let entity_bits = find_entity_for_body(world, body);
			if entity_bits != 0 {
				unsafe {
					*out_entities.add(count) = entity_bits;
				}
				count += 1;
			}
		}
		count
	})
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_set_body_position(entity_id: u64, in_pos: *const CVec3) {
	if in_pos.is_null() {
		return;
	}
	let Some(entity) = hecs::Entity::from_bits(entity_id) else {
		return;
	};
	let pos = unsafe { *in_pos };
	let new_pos = mochi_math::Vec3::new(pos.x, pos.y, pos.z);
	CURRENT_CONTEXT.with(|ctx| {
		if let Some(ctx) = ctx.borrow().as_ref() {
			let world = unsafe { &mut *ctx.world.as_ptr() };
			let rot = if let Ok(mut tf) = world.get::<&mut TransformComponent>(entity) {
				tf.translation = new_pos;
				tf.rotation
			} else {
				mochi_math::Quat::IDENTITY
			};
			if let Ok(rb) = world.get::<&RigidBodyComponent>(entity)
				&& rb.handle.is_valid()
			{
				let physics = unsafe { &mut *ctx.physics.as_ptr() };
				let _ = physics.set_body_transform(rb.handle, new_pos, rot);
			}
		}
	});
}


// Entity lookup, lifecycle, visibility, point light color & sound C-ABI

#[derive(Clone, Debug)]
pub struct SoundPlayRequest {
	pub path: String,
	pub volume: f32,
	pub position: Option<mochi_math::Vec3<f32>>,
	/// `None` = the engine's default one-shot bus.
	pub bus: Option<String>,
	/// Decode incrementally (music); stoppable with `mochi_stop_music`.
	pub stream: bool,
	pub looping: bool,
}

static REQUESTED_SOUNDS: Mutex<Vec<SoundPlayRequest>> = Mutex::new(Vec::new());

pub fn take_requested_sounds() -> Vec<SoundPlayRequest> {
	match REQUESTED_SOUNDS.lock() {
		Ok(mut queue) => std::mem::take(&mut *queue),
		Err(_) => Vec::new(),
	}
}

fn decode_c_str(ptr: *const u8, len: usize) -> Option<String> {
	if ptr.is_null() {
		return None;
	}
	if len > 0 {
		let bytes = unsafe { std::slice::from_raw_parts(ptr, len) };
		std::str::from_utf8(bytes).ok().map(str::to_string)
	} else {
		let cstr = unsafe { CStr::from_ptr(ptr.cast()) };
		cstr.to_str().ok().map(str::to_string)
	}
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_find_entity_by_name(name_ptr: *const u8, name_len: usize) -> u64 {
	let Some(target) = decode_c_str(name_ptr, name_len) else {
		return 0;
	};
	CURRENT_CONTEXT.with(|ctx| {
		let borrow = ctx.borrow();
		let Some(ctx) = borrow.as_ref() else {
			return 0;
		};
		let world = unsafe { &*ctx.world.as_ptr() };
		for (entity, name) in world.query::<&NameComponent>().iter() {
			if name.0 == target {
				return entity.to_bits().get();
			}
		}
		0
	})
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_set_visible(entity_id: u64, visible: bool) {
	let Some(entity) = hecs::Entity::from_bits(entity_id) else {
		return;
	};
	CURRENT_CONTEXT.with(|ctx| {
		if let Some(ctx) = ctx.borrow().as_ref() {
			let world = unsafe { &mut *ctx.world.as_ptr() };
			if let Ok(mut mr) = world.get::<&mut MeshRendererComponent>(entity) {
				mr.is_visible = visible;
			}
		}
	});
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_set_point_light_color(entity_id: u64, r: f32, g: f32, b: f32) {
	let Some(entity) = hecs::Entity::from_bits(entity_id) else {
		return;
	};
	CURRENT_CONTEXT.with(|ctx| {
		if let Some(ctx) = ctx.borrow().as_ref() {
			let world = unsafe { &mut *ctx.world.as_ptr() };
			if let Ok(mut pl) = world.get::<&mut PointLightComponent>(entity) {
				pl.color = mochi_math::Vec3::new(r, g, b);
			}
		}
	});
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_clone_entity(source_entity_id: u64, in_pos: *const CVec3) -> u64 {
	let Some(src_entity) = hecs::Entity::from_bits(source_entity_id) else {
		return 0;
	};
	CURRENT_CONTEXT.with(|ctx| {
		let borrow = ctx.borrow();
		let Some(ctx) = borrow.as_ref() else {
			return 0;
		};
		let world = unsafe { &mut *ctx.world.as_ptr() };
		if !world.contains(src_entity) {
			return 0;
		}

		let mut tf = world.get::<&TransformComponent>(src_entity).map(|t| *t).unwrap_or_default();
		if !in_pos.is_null() {
			let p = unsafe { *in_pos };
			tf.translation = mochi_math::Vec3::new(p.x, p.y, p.z);
		}

		let mesh_comp = world.get::<&MeshRendererComponent>(src_entity).ok().map(|m| MeshRendererComponent {
			mesh: std::sync::Arc::clone(&m.mesh),
			material: std::sync::Arc::clone(&m.material),
			cast_shadows: m.cast_shadows,
			receive_shadows: m.receive_shadows,
			is_visible: true,
		});
		let point_light = world.get::<&PointLightComponent>(src_entity).ok().map(|p| *p);
		let spot_light = world.get::<&SpotLightComponent>(src_entity).ok().map(|s| *s);
		// Clones start with a fresh particle pool (same settings/texture), not a copy of the live particles.
		let emitter = world.get::<&ParticleEmitterComponent>(src_entity).ok().map(|e| {
			let mut fresh = ParticleEmitterComponent::new(e.settings.clone());
			fresh.texture_id = e.texture_id;
			fresh
		});
		// Clones start airborne; the first move re-probes the ground.
		let controller = world
			.get::<&CharacterControllerComponent>(src_entity)
			.ok()
			.map(|c| CharacterControllerComponent::new(c.height, c.radius, c.max_slope_deg, c.step_height, c.skin_width));
		let audio_source = world.get::<&AudioSourceComponent>(src_entity).ok().map(|a| a.fresh_copy());
		let nav_agent = world.get::<&NavAgentComponent>(src_entity).ok().map(|a| a.fresh_copy());
		let script_comp = world.get::<&ScriptComponent>(src_entity).ok().map(|s| (*s).clone());
		let tag_comp = world.get::<&TagComponent>(src_entity).ok().map(|t| (*t).clone());
		let vars_comp = world.get::<&ScriptVarsComponent>(src_entity).ok().map(|v| (*v).clone());
		let skel_joints = world.get::<&SkeletonComponent>(src_entity).ok().map(|s| s.joint_matrices.len());
		let anim_comp = world.get::<&AnimationPlayerComponent>(src_entity).ok().map(|a| (*a).clone());
		let animator = world.get::<&AnimatorComponent>(src_entity).ok().map(|a| (*a).clone());
		let rb_def = world.get::<&RigidBodyComponent>(src_entity).ok().map(|r| r.def.clone());
		let col_def = world.get::<&ColliderComponent>(src_entity).ok().map(|c| c.def.clone());

		let new_entity = world.spawn((tf,));
		if let Some(m) = mesh_comp {
			let _ = world.insert_one(new_entity, m);
		}
		if let Some(jc) = skel_joints {
			let mut skel = SkeletonComponent::new(jc);
			if let Some(mut anim) = anim_comp {
				anim.evaluate(0.0, &mut skel);
				let _ = world.insert_one(new_entity, anim);
			}
			if let Some(mut a) = animator {
				a.evaluate(0.0, &mut skel, None);
				let _ = world.insert_one(new_entity, a);
			}
			let _ = world.insert_one(new_entity, skel);
		}
		if let Some(pl) = point_light {
			let _ = world.insert_one(new_entity, pl);
		}
		if let Some(sl) = spot_light {
			let _ = world.insert_one(new_entity, sl);
		}
		if let Some(em) = emitter {
			let _ = world.insert_one(new_entity, em);
		}
		if let Some(cc) = controller {
			let _ = world.insert_one(new_entity, cc);
		}
		if let Some(a) = audio_source {
			let _ = world.insert_one(new_entity, a);
		}
		if let Some(a) = nav_agent {
			let _ = world.insert_one(new_entity, a);
		}
		if let Some(sc) = script_comp {
			let _ = world.insert_one(new_entity, sc);
		}
		if let Some(t) = tag_comp {
			let _ = world.insert_one(new_entity, t);
		}
		if let Some(v) = vars_comp {
			let _ = world.insert_one(new_entity, v);
		}
		if let Some(mut def) = rb_def {
			def.position = tf.translation;
			def.rotation = tf.rotation;
			let physics = unsafe { &mut *ctx.physics.as_ptr() };
			let mut rb = RigidBodyComponent::new(def.clone());
			if let Ok(handle) = physics.create_body(&def) {
				rb.handle = handle;
				if let Some(cdef) = col_def {
					let mut col = ColliderComponent::new(cdef.clone());
					if let Ok(col_handle) = physics.add_collider(handle, &cdef) {
						col.handle = col_handle;
					}
					let _ = world.insert_one(new_entity, col);
				}
			}
			let _ = world.insert_one(new_entity, rb);
		}

		// Clone direct visual/skinned children attached to the source template entity
		let child_entities: Vec<hecs::Entity> = world
			.query::<&Parent>()
			.iter()
			.filter_map(|(e, p)| if p.0 == src_entity { Some(e) } else { None })
			.collect();
		let mut new_children = Vec::with_capacity(child_entities.len());
		for child in child_entities {
			let c_tf = world.get::<&TransformComponent>(child).map(|t| *t).unwrap_or_default();
			let c_mesh = world.get::<&MeshRendererComponent>(child).ok().map(|m| MeshRendererComponent {
				mesh: std::sync::Arc::clone(&m.mesh),
				material: std::sync::Arc::clone(&m.material),
				cast_shadows: m.cast_shadows,
				receive_shadows: m.receive_shadows,
				is_visible: true,
			});
			let c_skel = world.get::<&SkeletonComponent>(child).ok().map(|s| s.joint_matrices.len());
			let c_anim = world.get::<&AnimationPlayerComponent>(child).ok().map(|a| (*a).clone());
			let c_animator = world.get::<&AnimatorComponent>(child).ok().map(|a| (*a).clone());
			let is_part = world.get::<&SubmeshPart>(child).is_ok();
			let new_child = world.spawn((c_tf, Parent(new_entity)));
			if is_part {
				let _ = world.insert_one(new_child, SubmeshPart);
			}
			if let Some(m) = c_mesh {
				let _ = world.insert_one(new_child, m);
			}
			if let Some(jc) = c_skel {
				let mut skel = SkeletonComponent::new(jc);
				if let Some(mut anim) = c_anim {
					anim.evaluate(0.0, &mut skel);
					let _ = world.insert_one(new_child, anim);
				}
				if let Some(mut a) = c_animator {
					a.evaluate(0.0, &mut skel, None);
					let _ = world.insert_one(new_child, a);
				}
				let _ = world.insert_one(new_child, skel);
			}
			new_children.push(new_child);
		}
		if !new_children.is_empty() {
			let _ = world.insert_one(new_entity, Children(new_children));
		}

		new_entity.to_bits().get()
	})
}

thread_local! {
	static PENDING_DESPAWNS: RefCell<Vec<hecs::Entity>> = const { RefCell::new(Vec::new()) };
}

/// Drains despawn requests queued by scripts. The script system executes them after the current callback
/// batch, so an instance is never freed while one of its callbacks is still running.
pub(crate) fn take_pending_despawns() -> Vec<hecs::Entity> {
	PENDING_DESPAWNS.with(|q| std::mem::take(&mut *q.borrow_mut()))
}

/// Queues `entity` (and its descendants) for removal at the end of the current script phase.
/// Returns `false` if the entity does not exist. `on_destroy` runs before removal.
#[unsafe(no_mangle)]
pub extern "C" fn mochi_despawn_entity(entity_id: u64) -> bool {
	let Some(entity) = hecs::Entity::from_bits(entity_id) else {
		return false;
	};
	let exists = CURRENT_CONTEXT.with(|ctx| {
		ctx.borrow().as_ref().is_some_and(|ctx| {
			let world = unsafe { &*ctx.world.as_ptr() };
			world.contains(entity)
		})
	});
	if exists {
		PENDING_DESPAWNS.with(|q| {
			let mut q = q.borrow_mut();
			if !q.contains(&entity) {
				q.push(entity);
			}
		});
	}
	exists
}

/// The entity, its direct children, and the submesh parts of those children: everything that animates as one model.
fn anim_targets(world: &hecs::World, entity: hecs::Entity) -> Vec<hecs::Entity> {
	// Children are found through `Parent`: cloned entities do not maintain a `Children` list.
	let children_of = |parent: hecs::Entity| -> Vec<hecs::Entity> {
		world.query::<&Parent>().iter().filter_map(|(e, p)| (p.0 == parent).then_some(e)).collect()
	};
	let mut targets = vec![entity];
	for child in children_of(entity) {
		targets.push(child);
		if world.get::<&SubmeshPart>(child).is_err() {
			targets.extend(children_of(child).into_iter().filter(|&g| world.get::<&SubmeshPart>(g).is_ok()));
		}
	}
	targets
}

fn with_anim_players(entity_id: u64, mut f: impl FnMut(&mut AnimationPlayerComponent) -> bool) -> bool {
	let Some(entity) = hecs::Entity::from_bits(entity_id) else {
		return false;
	};
	CURRENT_CONTEXT.with(|ctx| {
		let borrow = ctx.borrow();
		let Some(ctx) = borrow.as_ref() else {
			return false;
		};
		let world = unsafe { &mut *ctx.world.as_ptr() };
		let mut any = false;
		for target in anim_targets(world, entity) {
			if let Ok(mut anim) = world.get::<&mut AnimationPlayerComponent>(target) {
				any |= f(&mut anim);
			}
		}
		any
	})
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_play_anim(entity_id: u64, clip_ptr: *const u8, clip_len: usize, looping: bool, speed: f32) -> bool {
	let Some(clip) = decode_c_str(clip_ptr, clip_len) else {
		return false;
	};
	with_anim_players(entity_id, |anim| anim.play(&clip, looping, speed))
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_anim_cross_fade(
	entity_id: u64,
	clip_ptr: *const u8,
	clip_len: usize,
	duration: f32,
	looping: bool,
	speed: f32,
) -> bool {
	let Some(clip) = decode_c_str(clip_ptr, clip_len) else {
		return false;
	};
	let duration = if duration.is_finite() { duration.max(0.0) } else { 0.0 };
	with_anim_players(entity_id, |anim| anim.cross_fade(&clip, duration, looping, speed))
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_anim_add_event(
	entity_id: u64,
	clip_ptr: *const u8,
	clip_len: usize,
	time: f32,
	name_ptr: *const u8,
	name_len: usize,
) -> bool {
	let (Some(clip), Some(name)) = (decode_c_str(clip_ptr, clip_len), decode_c_str(name_ptr, name_len)) else {
		return false;
	};
	if !time.is_finite() {
		return false;
	}
	with_anim_players(entity_id, |anim| anim.add_event(&clip, time, name.clone()))
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_anim_event_fired(entity_id: u64, name_ptr: *const u8, name_len: usize) -> bool {
	let Some(name) = decode_c_str(name_ptr, name_len) else {
		return false;
	};
	with_anim_players(entity_id, |anim| anim.event_fired(&name)) || with_animators(entity_id, |a| a.event_fired(&name))
}

/// Runs `f` on the animators of `entity` and its direct children; true if any call returned true.
fn with_animators(entity_id: u64, mut f: impl FnMut(&mut AnimatorComponent) -> bool) -> bool {
	let Some(entity) = hecs::Entity::from_bits(entity_id) else {
		return false;
	};
	CURRENT_CONTEXT.with(|ctx| {
		let borrow = ctx.borrow();
		let Some(ctx) = borrow.as_ref() else {
			return false;
		};
		let world = unsafe { &mut *ctx.world.as_ptr() };
		let mut any = false;
		for target in anim_targets(world, entity) {
			if let Ok(mut a) = world.get::<&mut AnimatorComponent>(target) {
				any |= f(&mut a);
			}
		}
		any
	})
}

/// Sets a Float parameter on the entity's animators (and its children's). False if none has it.
#[unsafe(no_mangle)]
pub extern "C" fn mochi_anim_set_float(entity_id: u64, name_ptr: *const u8, name_len: usize, value: f32) -> bool {
	let Some(name) = decode_c_str(name_ptr, name_len) else {
		return false;
	};
	with_animators(entity_id, |a| a.set_float(&name, value))
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_anim_set_int(entity_id: u64, name_ptr: *const u8, name_len: usize, value: i32) -> bool {
	let Some(name) = decode_c_str(name_ptr, name_len) else {
		return false;
	};
	with_animators(entity_id, |a| a.set_int(&name, value))
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_anim_set_bool(entity_id: u64, name_ptr: *const u8, name_len: usize, value: bool) -> bool {
	let Some(name) = decode_c_str(name_ptr, name_len) else {
		return false;
	};
	with_animators(entity_id, |a| a.set_bool(&name, value))
}

/// Arms a Trigger parameter; it stays armed until a transition uses it.
#[unsafe(no_mangle)]
pub extern "C" fn mochi_anim_trigger(entity_id: u64, name_ptr: *const u8, name_len: usize) -> bool {
	let Some(name) = decode_c_str(name_ptr, name_len) else {
		return false;
	};
	with_animators(entity_id, |a| a.set_trigger(&name))
}

/// Any parameter as a number (bools/triggers as 0 or 1), or `fallback`.
#[unsafe(no_mangle)]
pub extern "C" fn mochi_anim_get_param(entity_id: u64, name_ptr: *const u8, name_len: usize, fallback: f32) -> f32 {
	let Some(name) = decode_c_str(name_ptr, name_len) else {
		return fallback;
	};
	let mut out = None;
	with_animators(entity_id, |a| {
		if out.is_none() {
			out = a.param(&name);
		}
		out.is_some()
	});
	out.unwrap_or(fallback)
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_anim_in_state(entity_id: u64, layer: u32, state_ptr: *const u8, state_len: usize) -> bool {
	let Some(state) = decode_c_str(state_ptr, state_len) else {
		return false;
	};
	with_animators(entity_id, |a| a.is_in_state(layer as usize, &state))
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_anim_is_transitioning(entity_id: u64, layer: u32) -> bool {
	with_animators(entity_id, |a| a.is_transitioning(layer as usize))
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_anim_set_layer_weight(entity_id: u64, layer: u32, weight: f32) -> bool {
	with_animators(entity_id, |a| a.set_layer_weight(layer as usize, weight))
}

/// Index of a named layer, or -1.
#[unsafe(no_mangle)]
pub extern "C" fn mochi_anim_layer_index(entity_id: u64, name_ptr: *const u8, name_len: usize) -> i32 {
	let Some(name) = decode_c_str(name_ptr, name_len) else {
		return -1;
	};
	let mut out = -1;
	with_animators(entity_id, |a| {
		if out < 0
			&& let Some(i) = a.graph().layer_index(&name)
		{
			out = i as i32;
		}
		out >= 0
	});
	out
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_anim_clear_events(entity_id: u64) {
	with_anim_players(entity_id, |anim| {
		anim.events.clear();
		true
	});
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_anim_is_blending(entity_id: u64) -> bool {
	with_anim_players(entity_id, |anim| anim.is_blending())
}

fn with_ik_target_entities(entity_id: u64, mut f: impl FnMut(&mut IkComponent)) -> bool {
	let Some(entity) = hecs::Entity::from_bits(entity_id) else {
		return false;
	};
	CURRENT_CONTEXT.with(|ctx| {
		let borrow = ctx.borrow();
		let Some(ctx) = borrow.as_ref() else {
			return false;
		};
		let world = unsafe { &mut *ctx.world.as_ptr() };
		let mut targets = Vec::new();
		if world.get::<&AnimationPlayerComponent>(entity).is_ok() {
			targets.push(entity);
		}
		for (child, parent) in world.query::<&Parent>().iter() {
			if parent.0 == entity && world.get::<&AnimationPlayerComponent>(child).is_ok() {
				targets.push(child);
			}
		}
		if targets.is_empty() {
			return false;
		}
		for target in targets {
			if let Ok(mut ik) = world.get::<&mut IkComponent>(target) {
				f(&mut ik);
			} else {
				let mut ik = IkComponent::default();
				f(&mut ik);
				let _ = world.insert_one(target, ik);
			}
		}
		true
	})
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_ik_set_look_at(
	entity_id: u64,
	bone_idx: u32,
	tx: f32,
	ty: f32,
	tz: f32,
	max_angle_deg: f32,
	weight: f32,
) -> bool {
	let constraint = LookAtIkConstraint {
		bone_index: bone_idx as usize,
		target_model_pos: mochi_math::Vec3::new(tx, ty, tz),
		forward_axis: mochi_math::Vec3::new(0.0, 0.0, 1.0),
		max_angle_rad: max_angle_deg.max(0.0).to_radians(),
		weight,
	};
	with_ik_target_entities(entity_id, |ik| ik.set_look_at(constraint.clone()))
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_ik_set_two_bone(
	entity_id: u64,
	root: u32,
	mid: u32,
	end: u32,
	tx: f32,
	ty: f32,
	tz: f32,
	px: f32,
	py: f32,
	pz: f32,
	weight: f32,
) -> bool {
	let constraint = TwoBoneIkConstraint {
		root_bone: root as usize,
		mid_bone: mid as usize,
		end_bone: end as usize,
		target_model_pos: mochi_math::Vec3::new(tx, ty, tz),
		pole_model_pos: mochi_math::Vec3::new(px, py, pz),
		weight,
	};
	with_ik_target_entities(entity_id, |ik| ik.set_two_bone(constraint.clone()))
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_ik_clear(entity_id: u64) -> bool {
	with_ik_target_entities(entity_id, IkComponent::clear)
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_has_character_controller(entity_id: u64) -> bool {
	let Some(entity) = hecs::Entity::from_bits(entity_id) else {
		return false;
	};
	CURRENT_CONTEXT.with(|ctx| {
		ctx.borrow().as_ref().is_some_and(|ctx| {
			let world = unsafe { &*ctx.world.as_ptr() };
			world.satisfies::<&CharacterControllerComponent>(entity).unwrap_or(false)
		})
	})
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_cc_move(entity_id: u64, dx: f32, dy: f32, dz: f32) -> bool {
	let Some(entity) = hecs::Entity::from_bits(entity_id) else {
		return false;
	};
	if !(dx.is_finite() && dy.is_finite() && dz.is_finite()) {
		return false;
	}
	CURRENT_CONTEXT.with(|ctx| {
		let borrow = ctx.borrow();
		let Some(ctx) = borrow.as_ref() else {
			return false;
		};
		let world = unsafe { &mut *ctx.world.as_ptr() };
		let physics = unsafe { &mut *ctx.physics.as_ptr() };

		let own_body = body_handle_for_entity(world, entity_id);
		let Ok((transform, cc)) = world.query_one_mut::<(&mut TransformComponent, &mut CharacterControllerComponent)>(entity) else {
			return false;
		};
		let start = transform.translation;
		let end = cc.move_and_slide(physics, start, mochi_math::Vec3::new(dx, dy, dz), own_body);
		transform.translation = end;
		let rotation = transform.rotation;
		let grounded = cc.is_grounded();

		// A kinematic body attached to the character follows it so other bodies collide with the character
		if let Some(body) = own_body
			&& let Ok(rb) = world.get::<&RigidBodyComponent>(entity)
			&& rb.def.body_type != mochi_phi::BodyType::Dynamic
		{
			let _ = physics.set_body_transform(body, end, rotation);
		}
		grounded
	})
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_cc_is_grounded(entity_id: u64) -> bool {
	let Some(entity) = hecs::Entity::from_bits(entity_id) else {
		return false;
	};
	CURRENT_CONTEXT.with(|ctx| {
		ctx.borrow().as_ref().is_some_and(|ctx| {
			let world = unsafe { &*ctx.world.as_ptr() };
			world.get::<&CharacterControllerComponent>(entity).is_ok_and(|cc| cc.is_grounded())
		})
	})
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_cc_get_ground_normal(entity_id: u64, out_normal: *mut CVec3) -> bool {
	let Some(entity) = hecs::Entity::from_bits(entity_id) else {
		return false;
	};
	if out_normal.is_null() {
		return false;
	}
	CURRENT_CONTEXT.with(|ctx| {
		let borrow = ctx.borrow();
		let Some(ctx) = borrow.as_ref() else {
			return false;
		};
		let world = unsafe { &*ctx.world.as_ptr() };
		let Ok(cc) = world.get::<&CharacterControllerComponent>(entity) else {
			return false;
		};
		let n = cc.ground_normal();
		unsafe {
			*out_normal = CVec3 { x: n.x, y: n.y, z: n.z };
		}
		true
	})
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_look_at_xz(entity_id: u64, target: *const CVec3) {
	if target.is_null() {
		return;
	}
	let Some(entity) = hecs::Entity::from_bits(entity_id) else {
		return;
	};
	let tgt = unsafe { *target };
	CURRENT_CONTEXT.with(|ctx| {
		let borrow = ctx.borrow();
		let Some(ctx) = borrow.as_ref() else {
			return;
		};
		let world = unsafe { &mut *ctx.world.as_ptr() };
		let mut new_rot = None;
		if let Ok(mut tf) = world.get::<&mut TransformComponent>(entity) {
			let dx = tgt.x - tf.translation.x;
			let dz = tgt.z - tf.translation.z;
			if dx * dx + dz * dz > 1e-4 {
				// Engine forward is -Z, like cameras and nav agents
				let yaw = (-dx).atan2(-dz);
				let q = mochi_math::Quat::from_axis_angle(mochi_math::Vec3::new(0.0, 1.0, 0.0), mochi_math::Rad::new(yaw));
				tf.rotation = q;
				new_rot = Some(q);
			}
		}
		if let Some(q) = new_rot
			&& let Ok(rb) = world.get::<&RigidBodyComponent>(entity)
			&& rb.handle.is_valid()
		{
			let physics = unsafe { &mut *ctx.physics.as_ptr() };
			if let Ok((cur_pos, _)) = physics.body_transform(rb.handle) {
				let _ = physics.set_body_transform(rb.handle, cur_pos, q);
			}
		}
	});
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_set_tag(entity_id: u64, tag_ptr: *const u8, tag_len: usize) {
	let Some(entity) = hecs::Entity::from_bits(entity_id) else {
		return;
	};
	let Some(tag) = decode_c_str(tag_ptr, tag_len) else {
		return;
	};
	CURRENT_CONTEXT.with(|ctx| {
		if let Some(ctx) = ctx.borrow().as_ref() {
			let world = unsafe { &mut *ctx.world.as_ptr() };
			if world.contains(entity) {
				let _ = world.insert_one(entity, TagComponent::new(tag));
			}
		}
	});
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_has_tag(entity_id: u64, tag_ptr: *const u8, tag_len: usize) -> bool {
	let Some(entity) = hecs::Entity::from_bits(entity_id) else {
		return false;
	};
	let Some(target) = decode_c_str(tag_ptr, tag_len) else {
		return false;
	};
	CURRENT_CONTEXT.with(|ctx| {
		let borrow = ctx.borrow();
		let Some(ctx) = borrow.as_ref() else {
			return false;
		};
		let world = unsafe { &*ctx.world.as_ptr() };
		world.get::<&TagComponent>(entity).map(|t| t.0 == target).unwrap_or(false)
	})
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_set_f32(entity_id: u64, key_ptr: *const u8, key_len: usize, value: f32) {
	let Some(entity) = hecs::Entity::from_bits(entity_id) else {
		return;
	};
	let Some(key) = decode_c_str(key_ptr, key_len) else {
		return;
	};
	CURRENT_CONTEXT.with(|ctx| {
		if let Some(ctx) = ctx.borrow().as_ref() {
			let world = unsafe { &mut *ctx.world.as_ptr() };
			if !world.contains(entity) {
				return;
			}
			let updated = if let Ok(mut vars) = world.get::<&mut ScriptVarsComponent>(entity) {
				vars.set(key.clone(), value);
				true
			} else {
				false
			};
			if !updated {
				let mut vars = ScriptVarsComponent::new();
				vars.set(key, value);
				let _ = world.insert_one(entity, vars);
			}
		}
	});
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_get_f32(entity_id: u64, key_ptr: *const u8, key_len: usize, default_val: f32) -> f32 {
	let Some(entity) = hecs::Entity::from_bits(entity_id) else {
		return default_val;
	};
	let Some(key) = decode_c_str(key_ptr, key_len) else {
		return default_val;
	};
	CURRENT_CONTEXT.with(|ctx| {
		let borrow = ctx.borrow();
		let Some(ctx) = borrow.as_ref() else {
			return default_val;
		};
		let world = unsafe { &*ctx.world.as_ptr() };
		world
			.get::<&ScriptVarsComponent>(entity)
			.ok()
			.and_then(|v| v.get(&key))
			.unwrap_or(default_val)
	})
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_has_f32(entity_id: u64, key_ptr: *const u8, key_len: usize) -> bool {
	let Some(entity) = hecs::Entity::from_bits(entity_id) else {
		return false;
	};
	let Some(key) = decode_c_str(key_ptr, key_len) else {
		return false;
	};
	CURRENT_CONTEXT.with(|ctx| {
		let borrow = ctx.borrow();
		let Some(ctx) = borrow.as_ref() else {
			return false;
		};
		let world = unsafe { &*ctx.world.as_ptr() };
		world.get::<&ScriptVarsComponent>(entity).ok().and_then(|v| v.get(&key)).is_some()
	})
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_play_sound(path_ptr: *const u8, path_len: usize, volume: f32) {
	let Some(path) = decode_c_str(path_ptr, path_len) else {
		return;
	};
	if path.is_empty() {
		return;
	}
	if let Ok(mut queue) = REQUESTED_SOUNDS.lock() {
		queue.push(SoundPlayRequest {
			path,
			volume: volume.clamp(0.0, 4.0),
			position: None,
			bus: None,
			stream: false,
			looping: false,
		});
	}
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_play_sound_3d(path_ptr: *const u8, path_len: usize, pos: *const CVec3, volume: f32) {
	let Some(path) = decode_c_str(path_ptr, path_len) else {
		return;
	};
	if path.is_empty() || pos.is_null() {
		return;
	}
	let p = unsafe { *pos };
	if let Ok(mut queue) = REQUESTED_SOUNDS.lock() {
		queue.push(SoundPlayRequest {
			path,
			volume: volume.clamp(0.0, 4.0),
			position: Some(mochi_math::Vec3::new(p.x, p.y, p.z)),
			bus: None,
			stream: false,
			looping: false,
		});
	}
}


#[unsafe(no_mangle)]
pub extern "C" fn mochi_play_sound_bus(path_ptr: *const u8, path_len: usize, bus_ptr: *const u8, bus_len: usize, volume: f32) {
	let (Some(path), Some(bus)) = (decode_c_str(path_ptr, path_len), decode_c_str(bus_ptr, bus_len)) else {
		return;
	};
	if path.is_empty() {
		return;
	}
	if let Ok(mut queue) = REQUESTED_SOUNDS.lock() {
		queue.push(SoundPlayRequest {
			path,
			volume: volume.clamp(0.0, 4.0),
			position: None,
			bus: Some(bus),
			stream: false,
			looping: false,
		});
	}
}


static REQUESTED_MUSIC_STOP: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn take_requested_music_stop() -> bool {
	REQUESTED_MUSIC_STOP.swap(false, std::sync::atomic::Ordering::AcqRel)
}

/// Streams a (typically long) file on `bus`. An empty bus name means `Music`.
#[unsafe(no_mangle)]
pub extern "C" fn mochi_play_music(path_ptr: *const u8, path_len: usize, bus_ptr: *const u8, bus_len: usize, volume: f32, looping: bool) {
	let Some(path) = decode_c_str(path_ptr, path_len) else {
		return;
	};
	if path.is_empty() {
		return;
	}
	let bus = decode_c_str(bus_ptr, bus_len).filter(|b| !b.is_empty()).unwrap_or_else(|| "Music".into());
	if let Ok(mut queue) = REQUESTED_SOUNDS.lock() {
		queue.push(SoundPlayRequest {
			path,
			volume: volume.clamp(0.0, 4.0),
			position: None,
			bus: Some(bus),
			stream: true,
			looping,
		});
	}
}

/// Stops everything started with `mochi_play_music`.
#[unsafe(no_mangle)]
pub extern "C" fn mochi_stop_music() {
	REQUESTED_MUSIC_STOP.store(true, std::sync::atomic::Ordering::Release);
}


// Audio Source / Bus API

fn with_audio_source<R>(entity_id: u64, default: R, f: impl FnOnce(&mut AudioSourceComponent) -> R) -> R {
	let Some(entity) = hecs::Entity::from_bits(entity_id) else {
		return default;
	};
	CURRENT_CONTEXT.with(|ctx| {
		if let Some(ctx) = ctx.borrow().as_ref() {
			let world = unsafe { &mut *ctx.world.as_ptr() };
			if let Ok(mut source) = world.get::<&mut AudioSourceComponent>(entity) {
				return f(&mut source);
			}
		}
		default
	})
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_has_audio_source(entity_id: u64) -> bool {
	with_audio_source(entity_id, false, |_| true)
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_audio_play(entity_id: u64) {
	with_audio_source(entity_id, (), |a| a.play());
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_audio_stop(entity_id: u64) {
	with_audio_source(entity_id, (), |a| a.stop());
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_audio_pause(entity_id: u64) {
	with_audio_source(entity_id, (), |a| a.pause());
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_audio_resume(entity_id: u64) {
	with_audio_source(entity_id, (), |a| a.resume());
}

/// True while audible or about to start (a pending play request counts).
#[unsafe(no_mangle)]
pub extern "C" fn mochi_audio_is_playing(entity_id: u64) -> bool {
	with_audio_source(entity_id, false, |a| match a.request {
		Some(mochi_scene::AudioRequest::Play | mochi_scene::AudioRequest::Resume) => true,
		Some(mochi_scene::AudioRequest::Stop | mochi_scene::AudioRequest::Pause) => false,
		None => a.is_playing(),
	})
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_audio_set_volume(entity_id: u64, volume: f32) {
	with_audio_source(entity_id, (), |a| a.volume = volume.clamp(0.0, 4.0));
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_audio_set_pitch(entity_id: u64, pitch: f32) {
	with_audio_source(entity_id, (), |a| a.pitch = pitch.clamp(0.05, 8.0));
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_audio_set_looping(entity_id: u64, looping: bool) {
	with_audio_source(entity_id, (), |a| a.looping = looping);
}

/// Changes the clip; takes effect on the next play.
#[unsafe(no_mangle)]
pub extern "C" fn mochi_audio_set_clip(entity_id: u64, path_ptr: *const u8, path_len: usize) {
	let Some(path) = decode_c_str(path_ptr, path_len) else {
		return;
	};
	with_audio_source(entity_id, (), |a| a.clip = path);
}

#[derive(Clone, Debug, PartialEq)]
pub enum AudioBusRequest {
	SetVolumeDb(String, f32),
	SetMute(String, bool),
	SetSolo(String, bool),
	SetEffectParam { bus: String, index: usize, param: String, value: f32 },
	SetEffectEnabled { bus: String, index: usize, enabled: bool },
}

static REQUESTED_BUS_CHANGES: Mutex<Vec<AudioBusRequest>> = Mutex::new(Vec::new());
static BUS_VOLUMES: Mutex<Vec<(String, f32)>> = Mutex::new(Vec::new());

pub fn take_requested_bus_changes() -> Vec<AudioBusRequest> {
	REQUESTED_BUS_CHANGES.lock().map(|mut q| std::mem::take(&mut *q)).unwrap_or_default()
}

/// Bus volumes as seen by scripts; the engine publishes them after applying changes.
pub fn publish_bus_volumes(volumes: Vec<(String, f32)>) {
	if let Ok(mut v) = BUS_VOLUMES.lock() {
		*v = volumes;
	}
}

fn push_bus_request(req: AudioBusRequest) {
	if let Ok(mut q) = REQUESTED_BUS_CHANGES.lock() {
		q.push(req);
	}
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_bus_set_volume_db(bus_ptr: *const u8, bus_len: usize, volume_db: f32) {
	if let Some(bus) = decode_c_str(bus_ptr, bus_len) {
		if let Ok(mut v) = BUS_VOLUMES.lock()
			&& let Some(entry) = v.iter_mut().find(|(n, _)| *n == bus)
		{
			entry.1 = volume_db.clamp(-80.0, 24.0);
		}
		push_bus_request(AudioBusRequest::SetVolumeDb(bus, volume_db));
	}
}

/// Current bus volume in dB, or `fallback` for unknown buses.
#[unsafe(no_mangle)]
pub extern "C" fn mochi_bus_get_volume_db(bus_ptr: *const u8, bus_len: usize, fallback: f32) -> f32 {
	let Some(bus) = decode_c_str(bus_ptr, bus_len) else {
		return fallback;
	};
	BUS_VOLUMES
		.lock()
		.ok()
		.and_then(|v| v.iter().find(|(n, _)| *n == bus).map(|(_, db)| *db))
		.unwrap_or(fallback)
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_bus_set_mute(bus_ptr: *const u8, bus_len: usize, mute: bool) {
	if let Some(bus) = decode_c_str(bus_ptr, bus_len) {
		push_bus_request(AudioBusRequest::SetMute(bus, mute));
	}
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_bus_set_solo(bus_ptr: *const u8, bus_len: usize, solo: bool) {
	if let Some(bus) = decode_c_str(bus_ptr, bus_len) {
		push_bus_request(AudioBusRequest::SetSolo(bus, solo));
	}
}

/// Sets an effect parameter by name (e.g. `"mix"`, `"cutoff_hz"`, `"band2.gain_db"`; a filter's `"kind"` takes its index).
#[unsafe(no_mangle)]
pub extern "C" fn mochi_bus_set_effect_param(
	bus_ptr: *const u8,
	bus_len: usize,
	index: u32,
	param_ptr: *const u8,
	param_len: usize,
	value: f32,
) {
	if let (Some(bus), Some(param)) = (decode_c_str(bus_ptr, bus_len), decode_c_str(param_ptr, param_len)) {
		push_bus_request(AudioBusRequest::SetEffectParam {
			bus,
			index: index as usize,
			param,
			value,
		});
	}
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_bus_set_effect_enabled(bus_ptr: *const u8, bus_len: usize, index: u32, enabled: bool) {
	if let Some(bus) = decode_c_str(bus_ptr, bus_len) {
		push_bus_request(AudioBusRequest::SetEffectEnabled {
			bus,
			index: index as usize,
			enabled,
		});
	}
}


// Tween API

fn with_tweens<R>(default: R, f: impl FnOnce(&mut mochi_scene::TweenSystem) -> R) -> R {
	CURRENT_CONTEXT.with(|ctx| {
		let borrow = ctx.borrow();
		match borrow.as_ref().and_then(|c| c.tweens) {
			Some(t) => f(unsafe { &mut *t.as_ptr() }),
			None => default,
		}
	})
}

/// Property names for `mochi_tween`: position, rotation (euler degrees), scale, light_color, light_intensity,
/// light_radius, fov, base_color, emissive (rgb + intensity), roughness, metallic, or `var:<name>`.
fn tween_property(name: &str) -> Option<mochi_scene::TweenProperty> {
	use mochi_scene::TweenProperty as P;
	Some(match name {
		"position" => P::Position,
		"rotation" => P::Rotation,
		"scale" => P::Scale,
		"light_color" => P::LightColor,
		"light_intensity" => P::LightIntensity,
		"light_radius" => P::LightRadius,
		"fov" => P::CameraFov,
		"base_color" => P::MaterialBaseColor,
		"emissive" => P::MaterialEmissive,
		"roughness" => P::MaterialRoughness,
		"metallic" => P::MaterialMetallic,
		_ => P::ScriptVar(name.strip_prefix("var:")?.to_string()),
	})
}

/// Flags for `mochi_tween`.
pub const TWEEN_RELATIVE: u32 = 1;
pub const TWEEN_PING_PONG: u32 = 2;

/// Builds and schedules a tween; `after` != 0 chains it behind that tween. Returns its id, or 0 on bad input.
/// `loops`: 1 = play once, 0 = forever, n = n cycles. Rotation values are euler degrees (pitch, yaw, roll).
#[allow(clippy::too_many_arguments)]
#[unsafe(no_mangle)]
pub extern "C" fn mochi_tween(
	entity_id: u64,
	prop_ptr: *const u8,
	prop_len: usize,
	x: f32,
	y: f32,
	z: f32,
	w: f32,
	duration: f32,
	ease_ptr: *const u8,
	ease_len: usize,
	delay: f32,
	loops: u32,
	flags: u32,
	after: u64,
) -> u64 {
	let Some(entity) = hecs::Entity::from_bits(entity_id) else {
		return 0;
	};
	let Some(prop) = decode_c_str(prop_ptr, prop_len) else {
		return 0;
	};
	let ease = decode_c_str(ease_ptr, ease_len).unwrap_or_default();
	let Some(property) = tween_property(&prop) else {
		mochi_warn!("mochi_tween: unknown property '{prop}'");
		return 0;
	};
	let mut value = [x, y, z, w];
	if property == mochi_scene::TweenProperty::Rotation {
		let q = mochi_math::Euler::from_deg(mochi_math::Deg::new(x), mochi_math::Deg::new(y), mochi_math::Deg::new(z)).to_quat();
		value = mochi_scene::quat_value(q);
	}
	let ease = if ease.is_empty() {
		mochi_math::Ease::Linear
	} else {
		mochi_math::Ease::from_name(&ease).unwrap_or_else(|| {
			mochi_warn!("mochi_tween: unknown ease '{ease}', using Linear");
			mochi_math::Ease::Linear
		})
	};
	let looping = match (loops, flags & TWEEN_PING_PONG != 0) {
		(1, false) => mochi_scene::TweenLoop::Once,
		(n, false) => mochi_scene::TweenLoop::Restart(n),
		(n, true) => mochi_scene::TweenLoop::PingPong(n.saturating_mul(2)),
	};
	let mut tween = mochi_scene::Tween::new(entity, property, value, duration)
		.ease(ease)
		.delay(delay)
		.looping(looping);
	if flags & TWEEN_RELATIVE != 0 {
		tween = tween.relative();
	}
	with_tweens(0, |t| if after != 0 { t.then(after, tween) } else { t.add(tween) })
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_tween_kill(id: u64) {
	with_tweens((), |t| t.kill(id));
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_tween_kill_entity(entity_id: u64) {
	if let Some(entity) = hecs::Entity::from_bits(entity_id) {
		with_tweens((), |t| t.kill_entity(entity));
	}
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_tween_is_running(id: u64) -> bool {
	with_tweens(false, |t| t.is_running(id))
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_tween_set_paused(id: u64, paused: bool) {
	with_tweens((), |t| t.set_paused(id, paused));
}


// Navigation API

thread_local! {
	static LAST_NAV_PATH: RefCell<(Vec<mochi_math::Vec3<f32>>, bool)> = const { RefCell::new((Vec::new(), false)) };
}

fn with_navmesh<R>(default: R, f: impl FnOnce(&mut mochi_nav::NavMesh) -> R) -> R {
	CURRENT_CONTEXT.with(|ctx| {
		let borrow = ctx.borrow();
		match borrow.as_ref().and_then(|c| c.navmesh) {
			Some(n) => f(unsafe { &mut *n.as_ptr() }),
			None => default,
		}
	})
}

fn read_cvec(p: *const CVec3) -> Option<mochi_math::Vec3<f32>> {
	(!p.is_null()).then(|| {
		let v = unsafe { *p };
		mochi_math::Vec3::new(v.x, v.y, v.z)
	})
}

fn write_cvec(out: *mut CVec3, v: mochi_math::Vec3<f32>) {
	if !out.is_null() {
		unsafe { *out = CVec3 { x: v.x, y: v.y, z: v.z } };
	}
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_nav_available() -> bool {
	with_navmesh(false, |_| true)
}

/// Finds a path and keeps it for `mochi_nav_path_point`. Returns the corner count, or 0 if there is no path.
#[unsafe(no_mangle)]
pub extern "C" fn mochi_nav_find_path(from: *const CVec3, to: *const CVec3) -> u32 {
	let (Some(from), Some(to)) = (read_cvec(from), read_cvec(to)) else {
		return 0;
	};
	let path = with_navmesh(None, |n| n.find_path(from, to));
	LAST_NAV_PATH.with(|p| {
		let mut p = p.borrow_mut();
		*p = path.map_or((Vec::new(), false), |path| (path.points, path.partial));
		p.0.len() as u32
	})
}

/// Corner `index` of the last found path.
#[unsafe(no_mangle)]
pub extern "C" fn mochi_nav_path_point(index: u32, out: *mut CVec3) -> bool {
	LAST_NAV_PATH.with(|p| match p.borrow().0.get(index as usize) {
		Some(&v) => {
			write_cvec(out, v);
			true
		}
		None => false,
	})
}

/// Whether the last path stops short because the goal was unreachable.
#[unsafe(no_mangle)]
pub extern "C" fn mochi_nav_path_partial() -> bool {
	LAST_NAV_PATH.with(|p| p.borrow().1)
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_nav_closest_point(pos: *const CVec3, out: *mut CVec3) -> bool {
	let Some(pos) = read_cvec(pos) else {
		return false;
	};
	with_navmesh(None, |n| n.closest_point(pos)).map(|p| write_cvec(out, p)).is_some()
}

/// True if the navmesh edge blocks the straight walk from `from` to `to`; the hit point goes to `out_hit`.
#[unsafe(no_mangle)]
pub extern "C" fn mochi_nav_raycast(from: *const CVec3, to: *const CVec3, out_hit: *mut CVec3) -> bool {
	let (Some(from), Some(to)) = (read_cvec(from), read_cvec(to)) else {
		return false;
	};
	with_navmesh(None, |n| n.raycast(from, to))
		.map(|hit| write_cvec(out_hit, hit.position))
		.is_some()
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_nav_random_point(seed: u32, out: *mut CVec3) -> bool {
	with_navmesh(None, |n| n.random_point(seed)).map(|p| write_cvec(out, p)).is_some()
}


// Navigation Agent API

fn with_nav_agent<R>(entity_id: u64, default: R, f: impl FnOnce(&mut NavAgentComponent) -> R) -> R {
	let Some(entity) = hecs::Entity::from_bits(entity_id) else {
		return default;
	};
	CURRENT_CONTEXT.with(|ctx| {
		if let Some(ctx) = ctx.borrow().as_ref() {
			let world = unsafe { &mut *ctx.world.as_ptr() };
			if let Ok(mut agent) = world.get::<&mut NavAgentComponent>(entity) {
				return f(&mut agent);
			}
		}
		default
	})
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_has_nav_agent(entity_id: u64) -> bool {
	with_nav_agent(entity_id, false, |_| true)
}

/// Sends the agent to `target` (applied on the next navigation update).
#[unsafe(no_mangle)]
pub extern "C" fn mochi_nav_agent_move_to(entity_id: u64, target: *const CVec3) -> bool {
	let Some(target) = read_cvec(target) else {
		return false;
	};
	with_nav_agent(entity_id, false, |a| {
		a.move_to(target);
		true
	})
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_nav_agent_stop(entity_id: u64) {
	with_nav_agent(entity_id, (), |a| a.stop());
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_nav_agent_is_moving(entity_id: u64) -> bool {
	with_nav_agent(entity_id, false, |a| a.is_moving())
}

/// True once the agent reached its last target (until it is given a new one).
#[unsafe(no_mangle)]
pub extern "C" fn mochi_nav_agent_arrived(entity_id: u64) -> bool {
	with_nav_agent(entity_id, false, |a| a.arrived && a.request.is_none())
}

/// True if the last target was off the navmesh or had no path.
#[unsafe(no_mangle)]
pub extern "C" fn mochi_nav_agent_unreachable(entity_id: u64) -> bool {
	with_nav_agent(entity_id, false, |a| a.unreachable)
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_nav_agent_velocity(entity_id: u64, out: *mut CVec3) -> bool {
	with_nav_agent(entity_id, false, |a| {
		write_cvec(out, a.velocity);
		true
	})
}

/// True while the agent crosses an off-mesh link (jump, ladder).
#[unsafe(no_mangle)]
pub extern "C" fn mochi_nav_agent_on_link(entity_id: u64) -> bool {
	with_nav_agent(entity_id, false, |a| a.on_link)
}

/// Queues the navmesh tiles over the box for rebuilding (needs a rebuildable navmesh). False without one.
#[unsafe(no_mangle)]
pub extern "C" fn mochi_nav_invalidate_area(min: *const CVec3, max: *const CVec3) -> bool {
	let (Some(min), Some(max)) = (read_cvec(min), read_cvec(max)) else {
		return false;
	};
	with_navmesh(false, |n| {
		n.invalidate_area(min, max);
		n.supports_rebuild()
	})
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_nav_agent_set_speed(entity_id: u64, max_speed: f32) {
	with_nav_agent(entity_id, (), |a| a.max_speed = max_speed.max(0.0));
}


// 2D HUD Overlay API

static HUD_SCREEN_SIZE: Mutex<(f32, f32)> = Mutex::new((1280.0, 720.0));
static PENDING_HUD: Mutex<mochi_rendering::HudDraw> = Mutex::new(mochi_rendering::HudDraw { quads: Vec::new() });

pub fn set_hud_screen_size(width: f32, height: f32) {
	if let Ok(mut sz) = HUD_SCREEN_SIZE.lock() {
		*sz = (width.max(1.0), height.max(1.0));
	}
}

pub fn take_pending_hud() -> mochi_rendering::HudDraw {
	if let Ok(mut hud) = PENDING_HUD.lock() {
		std::mem::take(&mut *hud)
	} else {
		mochi_rendering::HudDraw::new()
	}
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_hud_screen_width() -> f32 {
	HUD_SCREEN_SIZE.lock().map(|s| s.0).unwrap_or(1280.0)
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_hud_screen_height() -> f32 {
	HUD_SCREEN_SIZE.lock().map(|s| s.1).unwrap_or(720.0)
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_hud_rect(x: f32, y: f32, w: f32, h: f32, r: f32, g: f32, b: f32, a: f32) {
	if let Ok(mut hud) = PENDING_HUD.lock() {
		hud.rect(x, y, w, h, [r, g, b, a]);
	}
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_hud_rect_outline(x: f32, y: f32, w: f32, h: f32, thickness: f32, r: f32, g: f32, b: f32, a: f32) {
	if let Ok(mut hud) = PENDING_HUD.lock() {
		hud.rect_outline(x, y, w, h, thickness, [r, g, b, a]);
	}
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_hud_text(x: f32, y: f32, scale: f32, r: f32, g: f32, b: f32, a: f32, text_ptr: *const u8, text_len: usize) {
	let Some(text) = decode_c_str(text_ptr, text_len) else {
		return;
	};
	if let Ok(mut hud) = PENDING_HUD.lock() {
		hud.text(x, y, scale, [r, g, b, a], &text);
	}
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_hud_text_shadow(x: f32, y: f32, scale: f32, r: f32, g: f32, b: f32, a: f32, text_ptr: *const u8, text_len: usize) {
	let Some(text) = decode_c_str(text_ptr, text_len) else {
		return;
	};
	if let Ok(mut hud) = PENDING_HUD.lock() {
		hud.text_shadow(x, y, scale, [r, g, b, a], &text);
	}
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_hud_int(x: f32, y: f32, scale: f32, r: f32, g: f32, b: f32, a: f32, val: i32) {
	let s = val.to_string();
	if let Ok(mut hud) = PENDING_HUD.lock() {
		hud.text_shadow(x, y, scale, [r, g, b, a], &s);
	}
}

#[unsafe(no_mangle)]
pub extern "C" fn mochi_hud_label_int(
	x: f32,
	y: f32,
	scale: f32,
	r: f32,
	g: f32,
	b: f32,
	a: f32,
	label_ptr: *const u8,
	label_len: usize,
	val: i32,
) {
	let label = decode_c_str(label_ptr, label_len).unwrap_or_default();
	let s = format!("{label}{val}");
	if let Ok(mut hud) = PENDING_HUD.lock() {
		hud.text_shadow(x, y, scale, [r, g, b, a], &s);
	}
}
