// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın

#![allow(clippy::not_unsafe_ptr_arg_deref)]


use std::cell::RefCell;
use std::collections::HashSet;
use std::ptr::NonNull;
use mochi_except::*;
use mochi_input::Input;
use mochi_phi::{BodyHandle, Ray};
use mochi_animation::{AnimationPlayer, AnimatorState, InverseKinematics, LookAtIkConstraint, TwoBoneIkConstraint, Skeleton, TimelinePlayer, TimelineState};
use mochi_audio::AudioSource;
use mochi_nav::NavAgent;
use mochi_rendering::{Camera, LitSprite, MeshRenderer, ParticleEmitter, PointLight, SpotLight, Sprite, SpriteAnimator, SpriteAnimatorState, SubViewport, SubmeshPart, Tilemap, TilemapState, ViewUpdate};
use mochi_physics::{BodyKind, BoxCollider, CapsuleCollider, CharacterController, CylinderCollider, DistanceJoint, FixedJoint, HingeJoint, Physics, RigidBody,
	SphereCollider, SpringJoint, TilemapCollider};
use mochi_ecs::{Children, Name, Parent, Tag, LocalTransform};
use crate::ScriptVars;
use mochi_rhi::MsaaSamples;
use mochi_rendering::{AntiAliasingMode, TextStyle};
use crate::ScriptComponent;
use crate::link::{EngineCommand, EngineLink};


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
	pub tweens: Option<NonNull<crate::TweenSystem>>,
	/// The scene's navmesh, if it has one.
	pub navmesh: Option<NonNull<mochi_nav::NavMesh>>,
	pub physics: NonNull<Physics>,
	pub input: NonNull<Input>,
	pub time: f32,
	/// Where engine requests go and engine status comes from; `None` makes requests no-ops.
	pub link: Option<NonNull<EngineLink>>,
}

thread_local! {
	static CURRENT_CONTEXT: RefCell<Option<ScriptContext>> = const { RefCell::new(None) };
}

pub struct ContextGuard;

impl ContextGuard {
	pub fn new(world: &mut hecs::World, physics: &mut Physics, input: &Input, time: f32) -> Self {
		CURRENT_CONTEXT.with(|ctx| {
			*ctx.borrow_mut() = Some(ScriptContext {
				world: NonNull::from(world),
				tweens: None,
				navmesh: None,
				physics: NonNull::from(physics),
				input: NonNull::from(input),
				time,
				link: None,
			});
		});
		Self
	}

	pub fn with_scene(scene: &mut mochi_ecs::Scene, physics: &mut Physics, input: &Input, time: f32) -> Self {
		let (world, resources) = scene.split_mut();
		resources.get_or_default::<crate::TweenSystem>();
		let (tweens, nav) = resources.get2_mut::<crate::TweenSystem, mochi_nav::Navigation>();
		let tweens = tweens.expect("inserted above");
		let navmesh = nav.and_then(|n| n.navmesh_mut());
		CURRENT_CONTEXT.with(|ctx| {
			*ctx.borrow_mut() = Some(ScriptContext {
				world: NonNull::from(world),
				tweens: Some(NonNull::from(tweens)),
				navmesh: navmesh.map(NonNull::from),
				physics: NonNull::from(physics),
				input: NonNull::from(input),
				time,
				link: None,
			});
		});
		Self
	}
}

impl ContextGuard {
	/// Sends the scripts' engine requests to `link` and reads engine status from it.
	pub fn with_link(self, link: &mut EngineLink) -> Self {
		CURRENT_CONTEXT.with(|ctx| {
			if let Some(ctx) = ctx.borrow_mut().as_mut() {
				ctx.link = Some(NonNull::from(link));
			}
		});
		self
	}
}

fn with_link<R>(default: R, f: impl FnOnce(&mut EngineLink) -> R) -> R {
	CURRENT_CONTEXT.with(|ctx| match ctx.borrow().as_ref().and_then(|c| c.link) {
		Some(mut link) => f(unsafe { link.as_mut() }),
		None => default,
	})
}

fn push_command(command: EngineCommand) {
	with_link((), |link| link.commands.push(command));
}

impl Drop for ContextGuard {
	fn drop(&mut self) {
		CURRENT_CONTEXT.with(|ctx| {
			*ctx.borrow_mut() = None;
		});
	}
}


fn with_transform_mut<F: FnOnce(&mut LocalTransform)>(entity_id: u64, f: F) {
	let entity = match hecs::Entity::from_bits(entity_id) {
		Some(e) => e,
		None => return,
	};
	CURRENT_CONTEXT.with(|ctx| {
		if let Some(ctx) = ctx.borrow().as_ref() {
			let world = unsafe { &mut *ctx.world.as_ptr() };
			if let Ok(mut transform) = world.get::<&mut LocalTransform>(entity) {
				f(&mut transform);
			}
		}
	});
}

fn with_transform<F: FnOnce(&LocalTransform)>(entity_id: u64, f: F) {
	let entity = match hecs::Entity::from_bits(entity_id) {
		Some(e) => e,
		None => return,
	};
	CURRENT_CONTEXT.with(|ctx| {
		if let Some(ctx) = ctx.borrow().as_ref() {
			let world = unsafe { &*ctx.world.as_ptr() };
			if let Ok(transform) = world.get::<&LocalTransform>(entity) {
				f(&transform);
			}
		}
	});
}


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

pub extern "C" fn mochi_set_position(entity_id: u64, in_pos: *const CVec3) {
	if in_pos.is_null() {
		return;
	}
	let pos = unsafe { *in_pos };
	with_transform_mut(entity_id, |t| {
		t.translation = mochi_math::Vec3::new(pos.x, pos.y, pos.z);
	});
}

pub extern "C" fn mochi_rotate(entity_id: u64, dx: f32, dy: f32, dz: f32) {
	with_transform_mut(entity_id, |t| {
		let rx = mochi_math::Quat::from_axis_angle(mochi_math::Vec3::new(1.0, 0.0, 0.0), mochi_math::Rad::new(dx));
		let ry = mochi_math::Quat::from_axis_angle(mochi_math::Vec3::new(0.0, 1.0, 0.0), mochi_math::Rad::new(dy));
		let rz = mochi_math::Quat::from_axis_angle(mochi_math::Vec3::new(0.0, 0.0, 1.0), mochi_math::Rad::new(dz));
		let delta = (ry * rx * rz).normalize();
		t.rotation = (t.rotation * delta).normalize();
	});
}

pub extern "C" fn mochi_move_relative(entity_id: u64, forward_delta: f32, right_delta: f32, up_delta: f32) {
	with_transform_mut(entity_id, |t| {
		let forward = t.rotation * mochi_math::Vec3::new(0.0, 0.0, -1.0);
		let right = t.rotation * mochi_math::Vec3::new(1.0, 0.0, 0.0);
		let up = mochi_math::Vec3::new(0.0, 1.0, 0.0);
		t.translation += forward * forward_delta + right * right_delta + up * up_delta;
	});
}

pub extern "C" fn mochi_camera_look(entity_id: u64, pitch_delta: f32, yaw_delta: f32) {
	with_transform_mut(entity_id, |t| {
		let yaw_rot = mochi_math::Quat::from_axis_angle(mochi_math::Vec3::new(0.0, 1.0, 0.0), mochi_math::Rad::new(yaw_delta));
		let r1 = (yaw_rot * t.rotation).normalize();
		let local_right = r1 * mochi_math::Vec3::new(1.0, 0.0, 0.0);
		let pitch_rot = mochi_math::Quat::from_axis_angle(local_right, mochi_math::Rad::new(pitch_delta));
		t.rotation = (pitch_rot * r1).normalize();
	});
}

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

pub extern "C" fn mochi_set_scale(entity_id: u64, in_scale: *const CVec3) {
	if in_scale.is_null() {
		return;
	}
	let s = unsafe { *in_scale };
	with_transform_mut(entity_id, |t| {
		t.scale = mochi_math::Vec3::new(s.x, s.y, s.z);
	});
}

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

thread_local! {
	/// The names scripts asked for that are no action, each told once.
	static UNKNOWN_ACTIONS: RefCell<HashSet<String>> = RefCell::default();
}

fn with_action<R: Default>(name_ptr: *const u8, name_len: usize, f: impl FnOnce(&Input, &str) -> R) -> R {
	let Some(name) = decode_str(name_ptr, name_len) else {
		return R::default();
	};
	CURRENT_CONTEXT.with(|ctx| {
		let borrow = ctx.borrow();
		let Some(ctx) = borrow.as_ref() else {
			return R::default();
		};
		let input = unsafe { ctx.input.as_ref() };
		if !input.has_action(&name) {
			if UNKNOWN_ACTIONS.with(|told| told.borrow_mut().insert(name.clone())) {
				mochi_warn!("there is no action '{name}'; add it to `input` in mochi.ron or bind it in a script");
			}
			return R::default();
		}
		f(input, &name)
	})
}

pub extern "C" fn mochi_action_strength(name_ptr: *const u8, name_len: usize) -> f32 {
	with_action(name_ptr, name_len, |input, name| input.action_strength(name))
}

pub extern "C" fn mochi_is_action_down(name_ptr: *const u8, name_len: usize) -> bool {
	with_action(name_ptr, name_len, |input, name| input.is_action_down(name))
}

pub extern "C" fn mochi_is_action_just_pressed(name_ptr: *const u8, name_len: usize) -> bool {
	with_action(name_ptr, name_len, |input, name| input.is_action_just_pressed(name))
}

pub extern "C" fn mochi_is_action_just_released(name_ptr: *const u8, name_len: usize) -> bool {
	with_action(name_ptr, name_len, |input, name| input.is_action_just_released(name))
}

/// Takes effect in the next frame.
pub extern "C" fn mochi_bind_action(name_ptr: *const u8, name_len: usize, binding_ptr: *const u8, binding_len: usize) -> bool {
	let (Some(name), Some(binding)) = (decode_str(name_ptr, name_len), decode_str(binding_ptr, binding_len)) else {
		return false;
	};
	match binding.parse() {
		Ok(binding) => {
			UNKNOWN_ACTIONS.with(|told| told.borrow_mut().insert(name.clone()));
			push_command(EngineCommand::BindAction(name, binding));
			true
		}
		Err(e) => {
			mochi_warn!("bind_action('{name}'): {e}");
			false
		}
	}
}

/// Takes effect in the next frame.
pub extern "C" fn mochi_clear_action(name_ptr: *const u8, name_len: usize) {
	if let Some(name) = decode_str(name_ptr, name_len) {
		push_command(EngineCommand::ClearAction(name));
	}
}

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

pub extern "C" fn mochi_get_time() -> f32 {
	CURRENT_CONTEXT.with(|ctx| ctx.borrow().as_ref().map(|c| c.time).unwrap_or(0.0))
}

pub extern "C" fn mochi_set_time_scale(scale: f32) {
	let clamped = if scale.is_finite() { scale.clamp(0.0, 4.0) } else { 1.0 };
	with_link((), |link| link.status.time_scale = clamped);
}

pub extern "C" fn mochi_get_time_scale() -> f32 {
	with_link(1.0, |link| link.status.time_scale)
}

pub extern "C" fn mochi_trigger_hitstop(seconds: f32) {
	if seconds.is_finite() && seconds > 0.0 {
		push_command(EngineCommand::Hitstop(seconds.min(2.0)));
	}
}

pub extern "C" fn mochi_is_hitstop_active() -> bool {
	with_link(false, |link| link.status.hitstop_active)
}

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

fn with_sub_viewport(entity_id: u64, f: impl FnOnce(&mut SubViewport)) {
	let Some(entity) = hecs::Entity::from_bits(entity_id) else {
		return;
	};
	CURRENT_CONTEXT.with(|ctx| {
		if let Some(ctx) = ctx.borrow().as_ref() {
			let world = unsafe { &*ctx.world.as_ptr() };
			if let Ok(mut view) = world.get::<&mut SubViewport>(entity) {
				f(&mut view);
			}
		}
	});
}

pub extern "C" fn mochi_set_view_update(entity_id: u64, update: i32) {
	with_sub_viewport(entity_id, |view| {
		view.update = match update {
			1 => ViewUpdate::Once,
			2 => ViewUpdate::Never,
			_ => ViewUpdate::Always,
		};
	});
}

pub extern "C" fn mochi_redraw_view(entity_id: u64) {
	with_sub_viewport(entity_id, SubViewport::redraw);
}

pub extern "C" fn mochi_get_camera_fov(entity_id: u64) -> f32 {
	let Some(entity) = hecs::Entity::from_bits(entity_id) else {
		return 60.0;
	};
	CURRENT_CONTEXT.with(|ctx| {
		if let Some(ctx) = ctx.borrow().as_ref() {
			let world = unsafe { &*ctx.world.as_ptr() };
			if let Ok(cam) = world.get::<&Camera>(entity) {
				return cam.fov_deg;
			}
		}
		60.0
	})
}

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
			if let Ok(mut cam) = world.get::<&mut Camera>(entity) {
				cam.fov_deg = fov_deg.clamp(20.0, 150.0);
			}
		}
	});
}

pub extern "C" fn mochi_set_msaa(samples: i32) {
	push_command(EngineCommand::Msaa(MsaaSamples::from_u32(samples.max(1) as u32)));
}

pub extern "C" fn mochi_get_msaa() -> i32 {
	with_link(1, |link| link.status.msaa.count() as i32)
}

pub extern "C" fn mochi_set_aa_mode(mode: i32) {
	if mode >= 0 {
		push_command(EngineCommand::AntiAliasing(AntiAliasingMode::from_i32(mode)));
	}
}

pub extern "C" fn mochi_get_aa_mode() -> i32 {
	with_link(0, |link| link.status.aa_mode.to_i32())
}

pub extern "C" fn mochi_set_frame_generation(enabled: bool) {
	push_command(EngineCommand::FrameGeneration(enabled));
}

pub extern "C" fn mochi_is_frame_generation_enabled() -> bool {
	with_link(false, |link| link.status.frame_generation)
}

#[derive(Debug, Clone)]
pub enum PostProcessRequest {
	/// `effect` is a path or a file name (`bloom`).
	EffectEnabled {
		effect: String,
		enabled: bool,
	},
	EffectParam {
		effect: String,
		name: String,
		value: [f32; 4],
	},
	Exposure(f32),
	SkyMode(mochi_rendering::SkyMode),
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
	GlobalIllumination {
		mode: i32,
		intensity: f32,
		radius: f32,
	},
	Fog {
		enabled: bool,
		density: f32,
		height_falloff: f32,
		base_height: f32,
	},
	FogColor([f32; 3]),
	VolumetricFog {
		enabled: bool,
		distance: f32,
		anisotropy: f32,
		light_scattering: f32,
	},
	AmbientLight([f32; 3]),
	AutoExposure {
		enabled: bool,
		min_ev: f32,
		max_ev: f32,
	},
}

fn push_post_process(request: PostProcessRequest) {
	push_command(EngineCommand::PostProcess(request));
}

pub extern "C" fn mochi_set_effect_enabled(effect_ptr: *const u8, effect_len: usize, enabled: bool) {
	if let Some(effect) = decode_str(effect_ptr, effect_len) {
		push_post_process(PostProcessRequest::EffectEnabled { effect, enabled });
	}
}

#[allow(clippy::too_many_arguments)]
pub extern "C" fn mochi_set_effect_param(
	effect_ptr: *const u8,
	effect_len: usize,
	name_ptr: *const u8,
	name_len: usize,
	x: f32,
	y: f32,
	z: f32,
	w: f32,
) {
	if let (Some(effect), Some(name)) = (decode_str(effect_ptr, effect_len), decode_str(name_ptr, name_len)) {
		push_post_process(PostProcessRequest::EffectParam {
			effect,
			name,
			value: [x, y, z, w],
		});
	}
}

pub extern "C" fn mochi_set_exposure(exposure: f32) {
	push_post_process(PostProcessRequest::Exposure(exposure.max(0.0)));
}

pub extern "C" fn mochi_set_sky_mode(mode: i32) {
	push_post_process(PostProcessRequest::SkyMode(mochi_rendering::SkyMode::from_i32(mode)));
}

pub extern "C" fn mochi_set_ibl_intensity(intensity: f32) {
	push_post_process(PostProcessRequest::IblIntensity(intensity.max(0.0)));
}

pub extern "C" fn mochi_set_sky_rotation(deg: f32) {
	push_post_process(PostProcessRequest::SkyRotation(deg));
}

pub extern "C" fn mochi_set_sun_angles(elevation_deg: f32, azimuth_deg: f32) {
	push_post_process(PostProcessRequest::SunAngles {
		elevation_deg,
		azimuth_deg,
	});
}

pub extern "C" fn mochi_set_ssao(enabled: bool, radius: f32, intensity: f32) {
	push_post_process(PostProcessRequest::Ssao {
		enabled,
		radius: radius.max(0.01),
		intensity: intensity.max(0.0),
	});
}

pub extern "C" fn mochi_set_global_illumination(mode: i32, intensity: f32, radius: f32) {
	push_post_process(PostProcessRequest::GlobalIllumination {
		mode,
		intensity: intensity.max(0.0),
		radius: radius.max(0.1),
	});
}

pub extern "C" fn mochi_set_fog(enabled: bool, density: f32, height_falloff: f32, base_height: f32) {
	push_post_process(PostProcessRequest::Fog {
		enabled,
		density: density.max(0.0),
		height_falloff: height_falloff.max(0.0),
		base_height,
	});
}

pub extern "C" fn mochi_set_fog_color(r: f32, g: f32, b: f32) {
	push_post_process(PostProcessRequest::FogColor([r.max(0.0), g.max(0.0), b.max(0.0)]));
}

pub extern "C" fn mochi_set_volumetric_fog(enabled: bool, distance: f32, anisotropy: f32, light_scattering: f32) {
	push_post_process(PostProcessRequest::VolumetricFog {
		enabled,
		distance: distance.max(1.0),
		anisotropy: anisotropy.clamp(-0.9, 0.9),
		light_scattering: light_scattering.max(0.0),
	});
}

pub extern "C" fn mochi_set_auto_exposure(enabled: bool, min_ev: f32, max_ev: f32) {
	push_post_process(PostProcessRequest::AutoExposure {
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

pub extern "C" fn mochi_spawn_prefab(path_ptr: *const u8, path_len: usize, px: f32, py: f32, pz: f32, rx: f32, ry: f32, rz: f32, rw: f32) {
	if let Some(path) = decode_str(path_ptr, path_len) {
		push_command(EngineCommand::Scene(SceneRequest::SpawnPrefab {
			path,
			position: [px, py, pz],
			rotation: [rx, ry, rz, rw],
		}));
	}
}

pub extern "C" fn mochi_load_scene(path_ptr: *const u8, path_len: usize) {
	if let Some(path) = decode_str(path_ptr, path_len) {
		push_command(EngineCommand::Scene(SceneRequest::LoadScene(path)));
	}
}

pub extern "C" fn mochi_set_cursor_captured(captured: bool) {
	push_command(EngineCommand::CaptureCursor(captured));
}

pub extern "C" fn mochi_is_cursor_captured() -> bool {
	with_link(false, |link| link.status.cursor_captured)
}

pub extern "C" fn mochi_toggle_cursor_capture() {
	with_link((), |link| {
		link.commands.push(EngineCommand::CaptureCursor(!link.status.cursor_captured))
	});
}

pub extern "C" fn mochi_quit() {
	push_command(EngineCommand::Exit);
}

// Spot Light Component API

pub extern "C" fn mochi_has_spot_light(entity_id: u64) -> bool {
	let entity = match hecs::Entity::from_bits(entity_id) {
		Some(e) => e,
		None => return false,
	};
	CURRENT_CONTEXT.with(|ctx| {
		if let Some(ctx) = ctx.borrow().as_ref() {
			let world = unsafe { &*ctx.world.as_ptr() };
			world.get::<&SpotLight>(entity).is_ok()
		} else {
			false
		}
	})
}

pub extern "C" fn mochi_get_spot_light_intensity(entity_id: u64) -> f32 {
	let entity = match hecs::Entity::from_bits(entity_id) {
		Some(e) => e,
		None => return 0.0,
	};
	CURRENT_CONTEXT.with(|ctx| {
		if let Some(ctx) = ctx.borrow().as_ref() {
			let world = unsafe { &*ctx.world.as_ptr() };
			if let Ok(light) = world.get::<&SpotLight>(entity) {
				return light.intensity;
			}
		}
		0.0
	})
}

pub extern "C" fn mochi_set_spot_light_intensity(entity_id: u64, intensity: f32) {
	let entity = match hecs::Entity::from_bits(entity_id) {
		Some(e) => e,
		None => return,
	};
	CURRENT_CONTEXT.with(|ctx| {
		if let Some(ctx) = ctx.borrow().as_ref() {
			let world = unsafe { &mut *ctx.world.as_ptr() };
			if let Ok(mut light) = world.get::<&mut SpotLight>(entity) {
				light.intensity = intensity;
			}
		}
	});
}

pub extern "C" fn mochi_get_spot_light_radius(entity_id: u64) -> f32 {
	let entity = match hecs::Entity::from_bits(entity_id) {
		Some(e) => e,
		None => return 0.0,
	};
	CURRENT_CONTEXT.with(|ctx| {
		if let Some(ctx) = ctx.borrow().as_ref() {
			let world = unsafe { &*ctx.world.as_ptr() };
			if let Ok(light) = world.get::<&SpotLight>(entity) {
				return light.radius;
			}
		}
		0.0
	})
}

pub extern "C" fn mochi_set_spot_light_radius(entity_id: u64, radius: f32) {
	let entity = match hecs::Entity::from_bits(entity_id) {
		Some(e) => e,
		None => return,
	};
	CURRENT_CONTEXT.with(|ctx| {
		if let Some(ctx) = ctx.borrow().as_ref() {
			let world = unsafe { &mut *ctx.world.as_ptr() };
			if let Ok(mut light) = world.get::<&mut SpotLight>(entity) {
				light.radius = radius;
			}
		}
	});
}

pub extern "C" fn mochi_get_spot_light_cone(entity_id: u64, out_inner_deg: *mut f32, out_outer_deg: *mut f32) {
	let entity = match hecs::Entity::from_bits(entity_id) {
		Some(e) => e,
		None => return,
	};
	CURRENT_CONTEXT.with(|ctx| {
		if let Some(ctx) = ctx.borrow().as_ref() {
			let world = unsafe { &*ctx.world.as_ptr() };
			if let Ok(light) = world.get::<&SpotLight>(entity) {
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

pub extern "C" fn mochi_set_spot_light_cone(entity_id: u64, inner_deg: f32, outer_deg: f32) {
	let entity = match hecs::Entity::from_bits(entity_id) {
		Some(e) => e,
		None => return,
	};
	CURRENT_CONTEXT.with(|ctx| {
		if let Some(ctx) = ctx.borrow().as_ref() {
			let world = unsafe { &mut *ctx.world.as_ptr() };
			if let Ok(mut light) = world.get::<&mut SpotLight>(entity) {
				light.inner_cone_angle_deg = inner_deg;
				light.outer_cone_angle_deg = outer_deg;
			}
		}
	});
}

// Point Light Component API

pub extern "C" fn mochi_has_point_light(entity_id: u64) -> bool {
	let entity = match hecs::Entity::from_bits(entity_id) {
		Some(e) => e,
		None => return false,
	};
	CURRENT_CONTEXT.with(|ctx| {
		if let Some(ctx) = ctx.borrow().as_ref() {
			let world = unsafe { &*ctx.world.as_ptr() };
			world.get::<&PointLight>(entity).is_ok()
		} else {
			false
		}
	})
}

pub extern "C" fn mochi_get_point_light_intensity(entity_id: u64) -> f32 {
	let entity = match hecs::Entity::from_bits(entity_id) {
		Some(e) => e,
		None => return 0.0,
	};
	CURRENT_CONTEXT.with(|ctx| {
		if let Some(ctx) = ctx.borrow().as_ref() {
			let world = unsafe { &*ctx.world.as_ptr() };
			if let Ok(light) = world.get::<&PointLight>(entity) {
				return light.intensity;
			}
		}
		0.0
	})
}

pub extern "C" fn mochi_set_point_light_intensity(entity_id: u64, intensity: f32) {
	let entity = match hecs::Entity::from_bits(entity_id) {
		Some(e) => e,
		None => return,
	};
	CURRENT_CONTEXT.with(|ctx| {
		if let Some(ctx) = ctx.borrow().as_ref() {
			let world = unsafe { &mut *ctx.world.as_ptr() };
			if let Ok(mut light) = world.get::<&mut PointLight>(entity) {
				light.intensity = intensity;
			}
		}
	});
}

pub extern "C" fn mochi_get_point_light_radius(entity_id: u64) -> f32 {
	let entity = match hecs::Entity::from_bits(entity_id) {
		Some(e) => e,
		None => return 0.0,
	};
	CURRENT_CONTEXT.with(|ctx| {
		if let Some(ctx) = ctx.borrow().as_ref() {
			let world = unsafe { &*ctx.world.as_ptr() };
			if let Ok(light) = world.get::<&PointLight>(entity) {
				return light.radius;
			}
		}
		0.0
	})
}

pub extern "C" fn mochi_set_point_light_radius(entity_id: u64, radius: f32) {
	let entity = match hecs::Entity::from_bits(entity_id) {
		Some(e) => e,
		None => return,
	};
	CURRENT_CONTEXT.with(|ctx| {
		if let Some(ctx) = ctx.borrow().as_ref() {
			let world = unsafe { &mut *ctx.world.as_ptr() };
			if let Ok(mut light) = world.get::<&mut PointLight>(entity) {
				light.radius = radius;
			}
		}
	});
}


// Particle Emitter Component API

/// Runs `f` on the entity's `ParticleEmitter`, returning `default` when the entity,
/// the component or the script context is missing.
fn with_particle_emitter<R>(entity_id: u64, default: R, f: impl FnOnce(&mut ParticleEmitter) -> R) -> R {
	let Some(entity) = hecs::Entity::from_bits(entity_id) else {
		return default;
	};
	CURRENT_CONTEXT.with(|ctx| {
		if let Some(ctx) = ctx.borrow().as_ref() {
			let world = unsafe { &mut *ctx.world.as_ptr() };
			if let Ok(mut emitter) = world.get::<&mut ParticleEmitter>(entity) {
				return f(&mut emitter);
			}
		}
		default
	})
}

pub extern "C" fn mochi_has_particle_emitter(entity_id: u64) -> bool {
	with_particle_emitter(entity_id, false, |_| true)
}

pub extern "C" fn mochi_particle_play(entity_id: u64) {
	with_particle_emitter(entity_id, (), |e| e.play());
}

/// Stops emission; with `clear`, live particles are removed immediately.
pub extern "C" fn mochi_particle_stop(entity_id: u64, clear: bool) {
	with_particle_emitter(entity_id, (), |e| e.stop(clear));
}

pub extern "C" fn mochi_particle_restart(entity_id: u64) {
	with_particle_emitter(entity_id, (), |e| e.restart());
}

/// Emits `count` particles on the next update, even when the emitter is stopped.
pub extern "C" fn mochi_particle_burst(entity_id: u64, count: u32) {
	with_particle_emitter(entity_id, (), |e| e.burst(count));
}

pub extern "C" fn mochi_particle_is_playing(entity_id: u64) -> bool {
	with_particle_emitter(entity_id, false, |e| e.is_playing())
}

/// Number of live particles, 0 for an emitter that its parent triggers.
pub extern "C" fn mochi_particle_count(entity_id: u64) -> u32 {
	with_particle_emitter(entity_id, 0, |e| e.count())
}

pub extern "C" fn mochi_particle_set_rate(entity_id: u64, rate: f32) {
	with_particle_emitter(entity_id, (), |e| e.settings.spawn_rate = rate.max(0.0));
}

pub extern "C" fn mochi_particle_set_start_color(entity_id: u64, r: f32, g: f32, b: f32, a: f32) {
	with_particle_emitter(entity_id, (), |e| e.settings.start_color = [r, g, b, a]);
}

pub extern "C" fn mochi_particle_set_end_color(entity_id: u64, r: f32, g: f32, b: f32, a: f32) {
	with_particle_emitter(entity_id, (), |e| e.settings.end_color = [r, g, b, a]);
}

/// HDR multiplier applied to particle RGB (values > 1 feed Bloom).
pub extern "C" fn mochi_particle_set_intensity(entity_id: u64, intensity: f32) {
	with_particle_emitter(entity_id, (), |e| e.settings.intensity = intensity.max(0.0));
}


// Physics C-ABI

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

		let hit_entity_bits = find_entity_for_body(physics, hit.body);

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
			let physics = unsafe { &mut *ctx.physics.as_ptr() };
			if let Some(body) = physics.body_of(entity) {
				let _ = physics.apply_impulse(body, mochi_math::Vec3::new(imp.x, imp.y, imp.z));
			}
		}
	});
}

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
			let physics = unsafe { &mut *ctx.physics.as_ptr() };
			if let Some(body) = physics.body_of(entity) {
				let _ = physics.apply_force(body, mochi_math::Vec3::new(f.x, f.y, f.z));
			}
		}
	});
}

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
			let physics = unsafe { &mut *ctx.physics.as_ptr() };
			if let Some(body) = physics.body_of(entity) {
				let angular = physics.body_velocity(body).map(|(_, a)| a).unwrap_or(mochi_math::Vec3::ZERO);
				let _ = physics.set_body_velocity(body, mochi_math::Vec3::new(v.x, v.y, v.z), angular);
			}
		}
	});
}

pub extern "C" fn mochi_get_velocity(entity_id: u64, out_linear: *mut CVec3) {
	if out_linear.is_null() {
		return;
	}
	let Some(entity) = hecs::Entity::from_bits(entity_id) else {
		return;
	};
	CURRENT_CONTEXT.with(|ctx| {
		if let Some(ctx) = ctx.borrow().as_ref() {
			let physics = unsafe { &*ctx.physics.as_ptr() };
			if let Some(body) = physics.body_of(entity)
				&& let Ok((lin, _)) = physics.body_velocity(body)
			{
				unsafe {
					*out_linear = CVec3 {
						x: lin.x,
						y: lin.y,
						z: lin.z,
					};
				}
			}
		}
	});
}


fn find_entity_for_body(physics: &Physics, body: BodyHandle) -> u64 {
	physics.entity_of_body(body).map_or(0, |e| e.to_bits().get())
}

fn body_handle_for_entity(physics: &Physics, entity_id: u64) -> Option<BodyHandle> {
	physics.body_of(hecs::Entity::from_bits(entity_id)?)
}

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
		let physics = unsafe { &*ctx.physics.as_ptr() };
		let ignore_body = body_handle_for_entity(physics, ignore_entity_id);
		let Some(hit) = physics.raycast_filtered(&ray, ignore_body) else {
			return false;
		};
		let hit_entity_bits = find_entity_for_body(physics, hit.body);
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
		let physics = unsafe { &*ctx.physics.as_ptr() };
		let ignore_body = body_handle_for_entity(physics, ignore_entity_id);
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
		let hit_entity_bits = find_entity_for_body(physics, hit.body);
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
		let physics = unsafe { &*ctx.physics.as_ptr() };
		let ignore_body = body_handle_for_entity(physics, ignore_entity_id);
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
		let hit_entity_bits = find_entity_for_body(physics, hit.body);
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
		let physics = unsafe { &*ctx.physics.as_ptr() };
		let bodies = physics.overlap_sphere(mochi_math::Vec3::new(c.x, c.y, c.z), radius, mask);
		let mut count = 0usize;
		for body in bodies {
			if count >= max_count {
				break;
			}
			let entity_bits = find_entity_for_body(physics, body);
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
			let rot = if let Ok(mut tf) = world.get::<&mut LocalTransform>(entity) {
				tf.translation = new_pos;
				tf.rotation
			} else {
				mochi_math::Quat::IDENTITY
			};
			let physics = unsafe { &mut *ctx.physics.as_ptr() };
			if physics.body_of(entity).is_some() && world.get::<&Parent>(entity).is_err() {
				physics.teleport(entity, new_pos, rot);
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

/// The text of a `&str` of QW.
fn decode_str(ptr: *const u8, len: usize) -> Option<String> {
	if ptr.is_null() {
		return None;
	}
	let bytes = unsafe { std::slice::from_raw_parts(ptr, len) };
	std::str::from_utf8(bytes).ok().map(str::to_string)
}

pub extern "C" fn mochi_find_entity_by_name(name_ptr: *const u8, name_len: usize) -> u64 {
	let Some(target) = decode_str(name_ptr, name_len) else {
		return 0;
	};
	CURRENT_CONTEXT.with(|ctx| {
		let borrow = ctx.borrow();
		let Some(ctx) = borrow.as_ref() else {
			return 0;
		};
		let world = unsafe { &*ctx.world.as_ptr() };
		for (entity, name) in world.query::<&Name>().iter() {
			if name.0 == target {
				return entity.to_bits().get();
			}
		}
		0
	})
}

pub extern "C" fn mochi_set_visible(entity_id: u64, visible: bool) {
	let Some(entity) = hecs::Entity::from_bits(entity_id) else {
		return;
	};
	CURRENT_CONTEXT.with(|ctx| {
		if let Some(ctx) = ctx.borrow().as_ref() {
			let world = unsafe { &mut *ctx.world.as_ptr() };
			if let Ok(mut mr) = world.get::<&mut MeshRenderer>(entity) {
				mr.is_visible = visible;
			}
			if let Ok(mut sprite) = world.get::<&mut Sprite>(entity) {
				sprite.visible = visible;
			}
			for (_, (mr, parent)) in world.query_mut::<(&mut MeshRenderer, &mochi_ecs::Parent)>().with::<&SubmeshPart>() {
				if parent.get() == entity {
					mr.is_visible = visible;
				}
			}
		}
	});
}

pub extern "C" fn mochi_set_point_light_color(entity_id: u64, r: f32, g: f32, b: f32) {
	let Some(entity) = hecs::Entity::from_bits(entity_id) else {
		return;
	};
	CURRENT_CONTEXT.with(|ctx| {
		if let Some(ctx) = ctx.borrow().as_ref() {
			let world = unsafe { &mut *ctx.world.as_ptr() };
			if let Ok(mut pl) = world.get::<&mut PointLight>(entity) {
				pl.color = mochi_math::Vec3::new(r, g, b);
			}
		}
	});
}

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

		let mut tf = world.get::<&LocalTransform>(src_entity).map(|t| *t).unwrap_or_default();
		if !in_pos.is_null() {
			let p = unsafe { *in_pos };
			tf.translation = mochi_math::Vec3::new(p.x, p.y, p.z);
		}

		let mesh_comp = world.get::<&MeshRenderer>(src_entity).ok().map(|m| MeshRenderer {
			is_visible: true,
			..MeshRenderer::clone(&m)
		});
		let point_light = world.get::<&PointLight>(src_entity).ok().map(|p| *p);
		let spot_light = world.get::<&SpotLight>(src_entity).ok().map(|s| *s);
		let sprite = world.get::<&Sprite>(src_entity).ok().map(|s| Sprite {
			visible: true,
			..Sprite::clone(&s)
		});
		let lit_sprite = world.get::<&LitSprite>(src_entity).ok().map(|s| LitSprite::clone(&s));
		let tilemap = world.get::<&Tilemap>(src_entity).ok().map(|t| Tilemap::clone(&t));
		let tilemap_collider = world.get::<&TilemapCollider>(src_entity).ok().map(|t| *t);
		let sprite_animator = world.get::<&SpriteAnimator>(src_entity).ok().map(|a| SpriteAnimator::clone(&a));
		let timeline = world.get::<&TimelinePlayer>(src_entity).ok().map(|t| TimelinePlayer::clone(&t));
		// Clones start with a fresh particle pool (same settings/texture), not a copy of the live particles.
		let emitter = world.get::<&ParticleEmitter>(src_entity).ok().map(|e| {
			let mut fresh = ParticleEmitter::new(e.settings.clone());
			fresh.texture_id = e.texture_id;
			fresh
		});
		// Clones start airborne; the first move re-probes the ground.
		let controller = world
			.get::<&CharacterController>(src_entity)
			.ok()
			.map(|c| CharacterController::new(c.height, c.radius, c.max_slope_deg, c.step_height, c.skin_width));
		let audio_source = world.get::<&AudioSource>(src_entity).ok().map(|a| a.fresh_copy());
		let nav_agent = world.get::<&NavAgent>(src_entity).ok().map(|a| a.fresh_copy());
		let script_comp = world.get::<&ScriptComponent>(src_entity).ok().map(|s| (*s).clone());
		let tag_comp = world.get::<&Tag>(src_entity).ok().map(|t| (*t).clone());
		let vars_comp = world.get::<&ScriptVars>(src_entity).ok().map(|v| (*v).clone());
		let skel_joints = world.get::<&Skeleton>(src_entity).ok().map(|s| s.joint_matrices.len());
		let anim_comp = world.get::<&AnimationPlayer>(src_entity).ok().map(|a| (*a).clone());
		let animator = world.get::<&AnimatorState>(src_entity).ok().map(|a| (*a).clone());

		let new_entity = world.spawn((tf,));
		if let Some(m) = mesh_comp {
			let _ = world.insert_one(new_entity, m);
		}
		if let Some(s) = sprite {
			let _ = world.insert_one(new_entity, s);
		}
		if let Some(s) = lit_sprite {
			let _ = world.insert_one(new_entity, s);
		}
		if let Some(t) = tilemap {
			let _ = world.insert_one(new_entity, t);
		}
		if let Some(t) = tilemap_collider {
			let _ = world.insert_one(new_entity, t);
		}
		if let Some(t) = timeline {
			let _ = world.insert_one(new_entity, t);
		}
		if let Some(a) = sprite_animator {
			let _ = world.insert_one(new_entity, a);
		}
		if let Some(jc) = skel_joints {
			let mut skel = Skeleton::new(jc);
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
		copy_physics(world, src_entity, new_entity);
		clone_children(world, src_entity, new_entity);

		// The clone's body must exist right away: scripts usually push or launch what they just spawned.
		let physics = unsafe { &mut *ctx.physics.as_ptr() };
		physics.sync(world);

		new_entity.to_bits().get()
	})
}

/// Clones the visual, skinned and physics parts of `src`'s descendants under `dst`. Recursive because a model on a
/// child entity draws its extra submeshes with `SubmeshPart` grandchildren.
fn clone_children(world: &mut hecs::World, src: hecs::Entity, dst: hecs::Entity) {
	let children: Vec<hecs::Entity> = world.get::<&Children>(src).map(|c| c.as_slice().to_vec()).unwrap_or_default();
	for child in children {
		let c_tf = world.get::<&LocalTransform>(child).map(|t| *t).unwrap_or_default();
		let c_mesh = world.get::<&MeshRenderer>(child).ok().map(|m| MeshRenderer {
			is_visible: true,
			..MeshRenderer::clone(&m)
		});
		let c_skel = world.get::<&Skeleton>(child).ok().map(|s| s.joint_matrices.len());
		let c_anim = world.get::<&AnimationPlayer>(child).ok().map(|a| (*a).clone());
		let c_animator = world.get::<&AnimatorState>(child).ok().map(|a| (*a).clone());
		let is_part = world.get::<&SubmeshPart>(child).is_ok();
		let new_child = world.spawn((c_tf,));
		mochi_ecs::set_parent(world, new_child, dst);
		if is_part {
			let _ = world.insert_one(new_child, SubmeshPart);
		}
		if let Some(m) = c_mesh {
			let _ = world.insert_one(new_child, m);
		}
		copy_physics(world, child, new_child);
		if let Some(jc) = c_skel {
			let mut skel = Skeleton::new(jc);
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
		clone_children(world, child, new_child);
	}
}

fn copy_physics(world: &mut hecs::World, src: hecs::Entity, dst: hecs::Entity) {
	fn copy<T: hecs::Component + Clone>(world: &mut hecs::World, src: hecs::Entity, dst: hecs::Entity) {
		if let Some(c) = world.get::<&T>(src).ok().map(|c| (*c).clone()) {
			let _ = world.insert_one(dst, c);
		}
	}
	copy::<RigidBody>(world, src, dst);
	copy::<BoxCollider>(world, src, dst);
	copy::<SphereCollider>(world, src, dst);
	copy::<CapsuleCollider>(world, src, dst);
	copy::<CylinderCollider>(world, src, dst);
	copy::<FixedJoint>(world, src, dst);
	copy::<HingeJoint>(world, src, dst);
	copy::<DistanceJoint>(world, src, dst);
	copy::<SpringJoint>(world, src, dst);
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
	let children_of =
		|parent: hecs::Entity| -> Vec<hecs::Entity> { world.get::<&Children>(parent).map(|c| c.as_slice().to_vec()).unwrap_or_default() };
	let mut targets = vec![entity];
	for child in children_of(entity) {
		targets.push(child);
		if world.get::<&SubmeshPart>(child).is_err() {
			targets.extend(children_of(child).into_iter().filter(|&g| world.get::<&SubmeshPart>(g).is_ok()));
		}
	}
	targets
}

fn with_anim_players(entity_id: u64, mut f: impl FnMut(&mut AnimationPlayer) -> bool) -> bool {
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
			if let Ok(mut anim) = world.get::<&mut AnimationPlayer>(target) {
				any |= f(&mut anim);
			}
		}
		any
	})
}

pub extern "C" fn mochi_play_anim(entity_id: u64, clip_ptr: *const u8, clip_len: usize, looping: bool, speed: f32) -> bool {
	let Some(clip) = decode_str(clip_ptr, clip_len) else {
		return false;
	};
	with_anim_players(entity_id, |anim| anim.play(&clip, looping, speed))
}

pub extern "C" fn mochi_anim_cross_fade(
	entity_id: u64,
	clip_ptr: *const u8,
	clip_len: usize,
	duration: f32,
	looping: bool,
	speed: f32,
) -> bool {
	let Some(clip) = decode_str(clip_ptr, clip_len) else {
		return false;
	};
	let duration = if duration.is_finite() { duration.max(0.0) } else { 0.0 };
	with_anim_players(entity_id, |anim| anim.cross_fade(&clip, duration, looping, speed))
}

pub extern "C" fn mochi_anim_add_event(
	entity_id: u64,
	clip_ptr: *const u8,
	clip_len: usize,
	time: f32,
	name_ptr: *const u8,
	name_len: usize,
) -> bool {
	let (Some(clip), Some(name)) = (decode_str(clip_ptr, clip_len), decode_str(name_ptr, name_len)) else {
		return false;
	};
	if !time.is_finite() {
		return false;
	}
	with_anim_players(entity_id, |anim| anim.add_event(&clip, time, name.clone()))
}

pub extern "C" fn mochi_anim_event_fired(entity_id: u64, name_ptr: *const u8, name_len: usize) -> bool {
	let Some(name) = decode_str(name_ptr, name_len) else {
		return false;
	};
	with_anim_players(entity_id, |anim| anim.event_fired(&name)) || with_animators(entity_id, |a| a.event_fired(&name))
}

/// Runs `f` on the animators of `entity` and its direct children; true if any call returned true.
fn with_animators(entity_id: u64, mut f: impl FnMut(&mut AnimatorState) -> bool) -> bool {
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
			if let Ok(mut a) = world.get::<&mut AnimatorState>(target) {
				any |= f(&mut a);
			}
		}
		any
	})
}

/// Sets a Float parameter on the entity's animators (and its children's). False if none has it.
pub extern "C" fn mochi_anim_set_float(entity_id: u64, name_ptr: *const u8, name_len: usize, value: f32) -> bool {
	let Some(name) = decode_str(name_ptr, name_len) else {
		return false;
	};
	with_animators(entity_id, |a| a.set_float(&name, value))
}

pub extern "C" fn mochi_anim_set_int(entity_id: u64, name_ptr: *const u8, name_len: usize, value: i32) -> bool {
	let Some(name) = decode_str(name_ptr, name_len) else {
		return false;
	};
	with_animators(entity_id, |a| a.set_int(&name, value))
}

pub extern "C" fn mochi_anim_set_bool(entity_id: u64, name_ptr: *const u8, name_len: usize, value: bool) -> bool {
	let Some(name) = decode_str(name_ptr, name_len) else {
		return false;
	};
	with_animators(entity_id, |a| a.set_bool(&name, value))
}

/// Arms a Trigger parameter; it stays armed until a transition uses it.
pub extern "C" fn mochi_anim_trigger(entity_id: u64, name_ptr: *const u8, name_len: usize) -> bool {
	let Some(name) = decode_str(name_ptr, name_len) else {
		return false;
	};
	with_animators(entity_id, |a| a.set_trigger(&name))
}

/// Any parameter as a number (bools/triggers as 0 or 1), or `fallback`.
pub extern "C" fn mochi_anim_get_param(entity_id: u64, name_ptr: *const u8, name_len: usize, fallback: f32) -> f32 {
	let Some(name) = decode_str(name_ptr, name_len) else {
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

pub extern "C" fn mochi_anim_in_state(entity_id: u64, layer: u32, state_ptr: *const u8, state_len: usize) -> bool {
	let Some(state) = decode_str(state_ptr, state_len) else {
		return false;
	};
	with_animators(entity_id, |a| a.is_in_state(layer as usize, &state))
}

pub extern "C" fn mochi_anim_is_transitioning(entity_id: u64, layer: u32) -> bool {
	with_animators(entity_id, |a| a.is_transitioning(layer as usize))
}

pub extern "C" fn mochi_anim_set_layer_weight(entity_id: u64, layer: u32, weight: f32) -> bool {
	with_animators(entity_id, |a| a.set_layer_weight(layer as usize, weight))
}

/// Index of a named layer, or -1.
pub extern "C" fn mochi_anim_layer_index(entity_id: u64, name_ptr: *const u8, name_len: usize) -> i32 {
	let Some(name) = decode_str(name_ptr, name_len) else {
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

pub extern "C" fn mochi_anim_clear_events(entity_id: u64) {
	with_anim_players(entity_id, |anim| {
		anim.events.clear();
		true
	});
}

pub extern "C" fn mochi_anim_is_blending(entity_id: u64) -> bool {
	with_anim_players(entity_id, |anim| anim.is_blending())
}

fn with_ik_target_entities(entity_id: u64, mut f: impl FnMut(&mut InverseKinematics)) -> bool {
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
		if world.get::<&AnimationPlayer>(entity).is_ok() {
			targets.push(entity);
		}
		for (child, parent) in world.query::<&Parent>().iter() {
			if parent.get() == entity && world.get::<&AnimationPlayer>(child).is_ok() {
				targets.push(child);
			}
		}
		if targets.is_empty() {
			return false;
		}
		for target in targets {
			if let Ok(mut ik) = world.get::<&mut InverseKinematics>(target) {
				f(&mut ik);
			} else {
				let mut ik = InverseKinematics::default();
				f(&mut ik);
				let _ = world.insert_one(target, ik);
			}
		}
		true
	})
}

pub extern "C" fn mochi_ik_set_look_at(entity_id: u64, bone_idx: u32, tx: f32, ty: f32, tz: f32, max_angle_deg: f32, weight: f32) -> bool {
	let constraint = LookAtIkConstraint {
		bone_index: bone_idx as usize,
		target_model_pos: mochi_math::Vec3::new(tx, ty, tz),
		forward_axis: mochi_math::Vec3::new(0.0, 0.0, 1.0),
		max_angle_rad: max_angle_deg.max(0.0).to_radians(),
		weight,
	};
	with_ik_target_entities(entity_id, |ik| ik.set_look_at(constraint.clone()))
}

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

pub extern "C" fn mochi_ik_clear(entity_id: u64) -> bool {
	with_ik_target_entities(entity_id, InverseKinematics::clear)
}

pub extern "C" fn mochi_has_character_controller(entity_id: u64) -> bool {
	let Some(entity) = hecs::Entity::from_bits(entity_id) else {
		return false;
	};
	CURRENT_CONTEXT.with(|ctx| {
		ctx.borrow().as_ref().is_some_and(|ctx| {
			let world = unsafe { &*ctx.world.as_ptr() };
			world.satisfies::<&CharacterController>(entity).unwrap_or(false)
		})
	})
}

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

		let own_body = physics.body_of(entity);
		let Ok((transform, cc)) = world.query_one_mut::<(&mut LocalTransform, &mut CharacterController)>(entity) else {
			return false;
		};
		let start = transform.translation;
		let end = cc.move_and_slide(physics, start, mochi_math::Vec3::new(dx, dy, dz), own_body);
		transform.translation = end;
		let rotation = transform.rotation;
		let grounded = cc.is_grounded();

		// A kinematic body attached to the character follows it so other bodies collide with the character
		if physics.body_kind(entity).is_some_and(|k| k != BodyKind::Dynamic) {
			physics.teleport(entity, end, rotation);
		}
		grounded
	})
}

pub extern "C" fn mochi_cc_drop_down(entity_id: u64) {
	let Some(entity) = hecs::Entity::from_bits(entity_id) else { return };
	CURRENT_CONTEXT.with(|ctx| {
		if let Some(ctx) = ctx.borrow().as_ref()
			&& let world = unsafe { &mut *ctx.world.as_ptr() }
			&& let Ok((transform, cc)) = world.query_one_mut::<(&LocalTransform, &mut CharacterController)>(entity)
		{
			cc.drop_down(transform.translation);
		}
	});
}

pub extern "C" fn mochi_cc_set_height(entity_id: u64, height: f32) -> bool {
	let Some(entity) = hecs::Entity::from_bits(entity_id) else {
		return false;
	};
	if !height.is_finite() {
		return false;
	}
	CURRENT_CONTEXT.with(|ctx| {
		let borrow = ctx.borrow();
		let Some(ctx) = borrow.as_ref() else {
			return false;
		};
		let world = unsafe { &mut *ctx.world.as_ptr() };
		let physics = unsafe { &mut *ctx.physics.as_ptr() };

		let own_body = physics.body_of(entity);
		let Ok((transform, cc)) = world.query_one_mut::<(&mut LocalTransform, &mut CharacterController)>(entity) else {
			return false;
		};
		let Some(center) = cc.set_height(physics, transform.translation, height, own_body) else {
			return false;
		};
		transform.translation = center;
		true
	})
}

pub extern "C" fn mochi_cc_is_grounded(entity_id: u64) -> bool {
	let Some(entity) = hecs::Entity::from_bits(entity_id) else {
		return false;
	};
	CURRENT_CONTEXT.with(|ctx| {
		ctx.borrow().as_ref().is_some_and(|ctx| {
			let world = unsafe { &*ctx.world.as_ptr() };
			world.get::<&CharacterController>(entity).is_ok_and(|cc| cc.is_grounded())
		})
	})
}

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
		let Ok(cc) = world.get::<&CharacterController>(entity) else {
			return false;
		};
		let n = cc.ground_normal();
		unsafe {
			*out_normal = CVec3 { x: n.x, y: n.y, z: n.z };
		}
		true
	})
}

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
		if let Ok(mut tf) = world.get::<&mut LocalTransform>(entity) {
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
		let physics = unsafe { &mut *ctx.physics.as_ptr() };
		if let Some(q) = new_rot
			&& let Some(body) = physics.body_of(entity)
			&& let Ok((cur_pos, _)) = physics.body_transform(body)
		{
			physics.teleport(entity, cur_pos, q);
		}
	});
}

pub extern "C" fn mochi_set_tag(entity_id: u64, tag_ptr: *const u8, tag_len: usize) {
	let Some(entity) = hecs::Entity::from_bits(entity_id) else {
		return;
	};
	let Some(tag) = decode_str(tag_ptr, tag_len) else {
		return;
	};
	CURRENT_CONTEXT.with(|ctx| {
		if let Some(ctx) = ctx.borrow().as_ref() {
			let world = unsafe { &mut *ctx.world.as_ptr() };
			if world.contains(entity) {
				let _ = world.insert_one(entity, Tag::new(tag));
			}
		}
	});
}

pub extern "C" fn mochi_has_tag(entity_id: u64, tag_ptr: *const u8, tag_len: usize) -> bool {
	let Some(entity) = hecs::Entity::from_bits(entity_id) else {
		return false;
	};
	let Some(target) = decode_str(tag_ptr, tag_len) else {
		return false;
	};
	CURRENT_CONTEXT.with(|ctx| {
		let borrow = ctx.borrow();
		let Some(ctx) = borrow.as_ref() else {
			return false;
		};
		let world = unsafe { &*ctx.world.as_ptr() };
		world.get::<&Tag>(entity).map(|t| t.0 == target).unwrap_or(false)
	})
}

pub extern "C" fn mochi_set_f32(entity_id: u64, key_ptr: *const u8, key_len: usize, value: f32) {
	let Some(entity) = hecs::Entity::from_bits(entity_id) else {
		return;
	};
	let Some(key) = decode_str(key_ptr, key_len) else {
		return;
	};
	CURRENT_CONTEXT.with(|ctx| {
		if let Some(ctx) = ctx.borrow().as_ref() {
			let world = unsafe { &mut *ctx.world.as_ptr() };
			if !world.contains(entity) {
				return;
			}
			let updated = if let Ok(mut vars) = world.get::<&mut ScriptVars>(entity) {
				vars.set(key.clone(), value);
				true
			} else {
				false
			};
			if !updated {
				let mut vars = ScriptVars::new();
				vars.set(key, value);
				let _ = world.insert_one(entity, vars);
			}
		}
	});
}

pub extern "C" fn mochi_get_f32(entity_id: u64, key_ptr: *const u8, key_len: usize, default_val: f32) -> f32 {
	let Some(entity) = hecs::Entity::from_bits(entity_id) else {
		return default_val;
	};
	let Some(key) = decode_str(key_ptr, key_len) else {
		return default_val;
	};
	CURRENT_CONTEXT.with(|ctx| {
		let borrow = ctx.borrow();
		let Some(ctx) = borrow.as_ref() else {
			return default_val;
		};
		let world = unsafe { &*ctx.world.as_ptr() };
		world
			.get::<&ScriptVars>(entity)
			.ok()
			.and_then(|v| v.get(&key))
			.unwrap_or(default_val)
	})
}

pub extern "C" fn mochi_has_f32(entity_id: u64, key_ptr: *const u8, key_len: usize) -> bool {
	let Some(entity) = hecs::Entity::from_bits(entity_id) else {
		return false;
	};
	let Some(key) = decode_str(key_ptr, key_len) else {
		return false;
	};
	CURRENT_CONTEXT.with(|ctx| {
		let borrow = ctx.borrow();
		let Some(ctx) = borrow.as_ref() else {
			return false;
		};
		let world = unsafe { &*ctx.world.as_ptr() };
		world.get::<&ScriptVars>(entity).ok().and_then(|v| v.get(&key)).is_some()
	})
}

pub extern "C" fn mochi_play_sound(path_ptr: *const u8, path_len: usize, volume: f32) {
	let Some(path) = decode_str(path_ptr, path_len) else {
		return;
	};
	if path.is_empty() {
		return;
	}
	push_command(EngineCommand::PlaySound(SoundPlayRequest {
		path,
		volume: volume.clamp(0.0, 4.0),
		position: None,
		bus: None,
		stream: false,
		looping: false,
	}));
}

pub extern "C" fn mochi_play_sound_3d(path_ptr: *const u8, path_len: usize, pos: *const CVec3, volume: f32) {
	let Some(path) = decode_str(path_ptr, path_len) else {
		return;
	};
	if path.is_empty() || pos.is_null() {
		return;
	}
	let p = unsafe { *pos };
	push_command(EngineCommand::PlaySound(SoundPlayRequest {
		path,
		volume: volume.clamp(0.0, 4.0),
		position: Some(mochi_math::Vec3::new(p.x, p.y, p.z)),
		bus: None,
		stream: false,
		looping: false,
	}));
}


pub extern "C" fn mochi_play_sound_bus(path_ptr: *const u8, path_len: usize, bus_ptr: *const u8, bus_len: usize, volume: f32) {
	let (Some(path), Some(bus)) = (decode_str(path_ptr, path_len), decode_str(bus_ptr, bus_len)) else {
		return;
	};
	if path.is_empty() {
		return;
	}
	push_command(EngineCommand::PlaySound(SoundPlayRequest {
		path,
		volume: volume.clamp(0.0, 4.0),
		position: None,
		bus: Some(bus),
		stream: false,
		looping: false,
	}));
}


/// Streams a (typically long) file on `bus`. An empty bus name means `Music`.
pub extern "C" fn mochi_play_music(path_ptr: *const u8, path_len: usize, bus_ptr: *const u8, bus_len: usize, volume: f32, looping: bool) {
	let Some(path) = decode_str(path_ptr, path_len) else {
		return;
	};
	if path.is_empty() {
		return;
	}
	let bus = decode_str(bus_ptr, bus_len)
		.filter(|b| !b.is_empty())
		.unwrap_or_else(|| "Music".into());
	push_command(EngineCommand::PlaySound(SoundPlayRequest {
		path,
		volume: volume.clamp(0.0, 4.0),
		position: None,
		bus: Some(bus),
		stream: true,
		looping,
	}));
}

/// Stops everything started with `mochi_play_music`.
pub extern "C" fn mochi_stop_music() {
	push_command(EngineCommand::StopMusic);
}


// Audio Source / Bus API

fn with_audio_source<R>(entity_id: u64, default: R, f: impl FnOnce(&mut AudioSource) -> R) -> R {
	let Some(entity) = hecs::Entity::from_bits(entity_id) else {
		return default;
	};
	CURRENT_CONTEXT.with(|ctx| {
		if let Some(ctx) = ctx.borrow().as_ref() {
			let world = unsafe { &mut *ctx.world.as_ptr() };
			if let Ok(mut source) = world.get::<&mut AudioSource>(entity) {
				return f(&mut source);
			}
		}
		default
	})
}

pub extern "C" fn mochi_has_audio_source(entity_id: u64) -> bool {
	with_audio_source(entity_id, false, |_| true)
}

pub extern "C" fn mochi_audio_play(entity_id: u64) {
	with_audio_source(entity_id, (), |a| a.play());
}

pub extern "C" fn mochi_audio_stop(entity_id: u64) {
	with_audio_source(entity_id, (), |a| a.stop());
}

pub extern "C" fn mochi_audio_pause(entity_id: u64) {
	with_audio_source(entity_id, (), |a| a.pause());
}

pub extern "C" fn mochi_audio_resume(entity_id: u64) {
	with_audio_source(entity_id, (), |a| a.resume());
}

/// True while audible or about to start (a pending play request counts).
pub extern "C" fn mochi_audio_is_playing(entity_id: u64) -> bool {
	with_audio_source(entity_id, false, |a| match a.request {
		Some(mochi_audio::AudioRequest::Play | mochi_audio::AudioRequest::Resume) => true,
		Some(mochi_audio::AudioRequest::Stop | mochi_audio::AudioRequest::Pause) => false,
		None => a.is_playing(),
	})
}

pub extern "C" fn mochi_audio_set_volume(entity_id: u64, volume: f32) {
	with_audio_source(entity_id, (), |a| a.volume = volume.clamp(0.0, 4.0));
}

pub extern "C" fn mochi_audio_set_pitch(entity_id: u64, pitch: f32) {
	with_audio_source(entity_id, (), |a| a.pitch = pitch.clamp(0.05, 8.0));
}

pub extern "C" fn mochi_audio_set_looping(entity_id: u64, looping: bool) {
	with_audio_source(entity_id, (), |a| a.looping = looping);
}

/// Changes the clip; takes effect on the next play.
pub extern "C" fn mochi_audio_set_clip(entity_id: u64, path_ptr: *const u8, path_len: usize) {
	let Some(path) = decode_str(path_ptr, path_len) else {
		return;
	};
	with_audio_source(entity_id, (), |a| a.clip = path);
}

#[derive(Clone, Debug, PartialEq)]
pub enum AudioBusRequest {
	SetVolumeDb(String, f32),
	SetMute(String, bool),
	SetSolo(String, bool),
	SetEffectParam {
		bus: String,
		index: usize,
		param: String,
		value: f32,
	},
	SetEffectEnabled {
		bus: String,
		index: usize,
		enabled: bool,
	},
}

fn push_bus_request(req: AudioBusRequest) {
	push_command(EngineCommand::AudioBus(req));
}

pub extern "C" fn mochi_bus_set_volume_db(bus_ptr: *const u8, bus_len: usize, volume_db: f32) {
	if let Some(bus) = decode_str(bus_ptr, bus_len) {
		with_link((), |link| {
			if let Some(entry) = link.status.bus_volumes.iter_mut().find(|(n, _)| *n == bus) {
				entry.1 = volume_db.clamp(-80.0, 24.0);
			}
		});
		push_bus_request(AudioBusRequest::SetVolumeDb(bus, volume_db));
	}
}

/// Current bus volume in dB, or `fallback` for unknown buses.
pub extern "C" fn mochi_bus_get_volume_db(bus_ptr: *const u8, bus_len: usize, fallback: f32) -> f32 {
	let Some(bus) = decode_str(bus_ptr, bus_len) else {
		return fallback;
	};
	with_link(fallback, |link| {
		link
			.status
			.bus_volumes
			.iter()
			.find(|(n, _)| *n == bus)
			.map_or(fallback, |(_, db)| *db)
	})
}

pub extern "C" fn mochi_bus_set_mute(bus_ptr: *const u8, bus_len: usize, mute: bool) {
	if let Some(bus) = decode_str(bus_ptr, bus_len) {
		push_bus_request(AudioBusRequest::SetMute(bus, mute));
	}
}

pub extern "C" fn mochi_bus_set_solo(bus_ptr: *const u8, bus_len: usize, solo: bool) {
	if let Some(bus) = decode_str(bus_ptr, bus_len) {
		push_bus_request(AudioBusRequest::SetSolo(bus, solo));
	}
}

/// Sets an effect parameter by name (e.g. `"mix"`, `"cutoff_hz"`, `"band2.gain_db"`; a filter's `"kind"` takes its index).
pub extern "C" fn mochi_bus_set_effect_param(
	bus_ptr: *const u8,
	bus_len: usize,
	index: u32,
	param_ptr: *const u8,
	param_len: usize,
	value: f32,
) {
	if let (Some(bus), Some(param)) = (decode_str(bus_ptr, bus_len), decode_str(param_ptr, param_len)) {
		push_bus_request(AudioBusRequest::SetEffectParam {
			bus,
			index: index as usize,
			param,
			value,
		});
	}
}

pub extern "C" fn mochi_bus_set_effect_enabled(bus_ptr: *const u8, bus_len: usize, index: u32, enabled: bool) {
	if let Some(bus) = decode_str(bus_ptr, bus_len) {
		push_bus_request(AudioBusRequest::SetEffectEnabled {
			bus,
			index: index as usize,
			enabled,
		});
	}
}


// Tween API

fn with_tweens<R>(default: R, f: impl FnOnce(&mut crate::TweenSystem) -> R) -> R {
	CURRENT_CONTEXT.with(|ctx| {
		let borrow = ctx.borrow();
		match borrow.as_ref().and_then(|c| c.tweens) {
			Some(t) => f(unsafe { &mut *t.as_ptr() }),
			None => default,
		}
	})
}

/// Property names for `mochi_tween`: position, rotation (euler degrees), scale, light_color, light_intensity,
/// light_radius, light_direction, fov, ortho_height, sprite_color, sprite_size, sprite_region, base_color, emissive (rgb + intensity), roughness, metallic,
/// `param:<name>` (a parameter of the material) or `var:<name>`.
fn tween_property(name: &str) -> Option<crate::TweenProperty> {
	use crate::TweenProperty as P;
	Some(match name {
		"position" => P::Position,
		"rotation" => P::Rotation,
		"scale" => P::Scale,
		"light_color" => P::LightColor,
		"light_intensity" => P::LightIntensity,
		"light_radius" => P::LightRadius,
		"light_direction" => P::LightDirection,
		"fov" => P::CameraFov,
		"ortho_height" => P::CameraOrthoHeight,
		"sprite_color" => P::SpriteColor,
		"sprite_size" => P::SpriteSize,
		"sprite_region" => P::SpriteRegion,
		"base_color" => P::MaterialBaseColor,
		"emissive" => P::MaterialEmissive,
		"roughness" => P::MaterialRoughness,
		"metallic" => P::MaterialMetallic,
		_ => match name.strip_prefix("param:") {
			Some(param) => P::MaterialParam(param.to_string()),
			None => P::ScriptVar(name.strip_prefix("var:")?.to_string()),
		},
	})
}

/// Flags for `mochi_tween`.
pub const TWEEN_RELATIVE: u32 = 1;
pub const TWEEN_PING_PONG: u32 = 2;

/// Builds and schedules a tween; `after` != 0 chains it behind that tween. Returns its id, or 0 on bad input.
/// `loops`: 1 = play once, 0 = forever, n = n cycles. Rotation values are euler degrees (pitch, yaw, roll).
#[allow(clippy::too_many_arguments)]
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
	let Some(prop) = decode_str(prop_ptr, prop_len) else {
		return 0;
	};
	let ease = decode_str(ease_ptr, ease_len).unwrap_or_default();
	let Some(property) = tween_property(&prop) else {
		mochi_warn!("mochi_tween: unknown property '{prop}'");
		return 0;
	};
	let mut value = [x, y, z, w];
	if property == crate::TweenProperty::Rotation {
		value = crate::quat_value(euler_deg(x, y, z));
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
		(1, false) => crate::TweenLoop::Once,
		(n, false) => crate::TweenLoop::Restart(n),
		(n, true) => crate::TweenLoop::PingPong(n.saturating_mul(2)),
	};
	let mut tween = crate::Tween::new(entity, property, value, duration)
		.ease(ease)
		.delay(delay)
		.looping(looping);
	if flags & TWEEN_RELATIVE != 0 {
		tween = tween.relative();
	}
	with_tweens(0, |t| if after != 0 { t.then(after, tween) } else { t.add(tween) })
}

pub extern "C" fn mochi_tween_kill(id: u64) {
	with_tweens((), |t| t.kill(id));
}

pub extern "C" fn mochi_tween_kill_entity(entity_id: u64) {
	if let Some(entity) = hecs::Entity::from_bits(entity_id) {
		with_tweens((), |t| t.kill_entity(entity));
	}
}

pub extern "C" fn mochi_tween_is_running(id: u64) -> bool {
	with_tweens(false, |t| t.is_running(id))
}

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

pub extern "C" fn mochi_nav_available() -> bool {
	with_navmesh(false, |_| true)
}

/// Finds a path and keeps it for `mochi_nav_path_point`. Returns the corner count, or 0 if there is no path.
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
pub extern "C" fn mochi_nav_path_partial() -> bool {
	LAST_NAV_PATH.with(|p| p.borrow().1)
}

pub extern "C" fn mochi_nav_closest_point(pos: *const CVec3, out: *mut CVec3) -> bool {
	let Some(pos) = read_cvec(pos) else {
		return false;
	};
	with_navmesh(None, |n| n.closest_point(pos)).map(|p| write_cvec(out, p)).is_some()
}

/// True if the navmesh edge blocks the straight walk from `from` to `to`; the hit point goes to `out_hit`.
pub extern "C" fn mochi_nav_raycast(from: *const CVec3, to: *const CVec3, out_hit: *mut CVec3) -> bool {
	let (Some(from), Some(to)) = (read_cvec(from), read_cvec(to)) else {
		return false;
	};
	with_navmesh(None, |n| n.raycast(from, to))
		.map(|hit| write_cvec(out_hit, hit.position))
		.is_some()
}

pub extern "C" fn mochi_nav_random_point(seed: u32, out: *mut CVec3) -> bool {
	with_navmesh(None, |n| n.random_point(seed)).map(|p| write_cvec(out, p)).is_some()
}


// Navigation Agent API

fn with_nav_agent<R>(entity_id: u64, default: R, f: impl FnOnce(&mut NavAgent) -> R) -> R {
	let Some(entity) = hecs::Entity::from_bits(entity_id) else {
		return default;
	};
	CURRENT_CONTEXT.with(|ctx| {
		if let Some(ctx) = ctx.borrow().as_ref() {
			let world = unsafe { &mut *ctx.world.as_ptr() };
			if let Ok(mut agent) = world.get::<&mut NavAgent>(entity) {
				return f(&mut agent);
			}
		}
		default
	})
}

pub extern "C" fn mochi_has_nav_agent(entity_id: u64) -> bool {
	with_nav_agent(entity_id, false, |_| true)
}

/// Sends the agent to `target` (applied on the next navigation update).
pub extern "C" fn mochi_nav_agent_move_to(entity_id: u64, target: *const CVec3) -> bool {
	let Some(target) = read_cvec(target) else {
		return false;
	};
	with_nav_agent(entity_id, false, |a| {
		a.move_to(target);
		true
	})
}

pub extern "C" fn mochi_nav_agent_stop(entity_id: u64) {
	with_nav_agent(entity_id, (), |a| a.stop());
}

pub extern "C" fn mochi_nav_agent_is_moving(entity_id: u64) -> bool {
	with_nav_agent(entity_id, false, |a| a.is_moving())
}

/// True once the agent reached its last target (until it is given a new one).
pub extern "C" fn mochi_nav_agent_arrived(entity_id: u64) -> bool {
	with_nav_agent(entity_id, false, |a| a.arrived && a.request.is_none())
}

/// True if the last target was off the navmesh or had no path.
pub extern "C" fn mochi_nav_agent_unreachable(entity_id: u64) -> bool {
	with_nav_agent(entity_id, false, |a| a.unreachable)
}

pub extern "C" fn mochi_nav_agent_velocity(entity_id: u64, out: *mut CVec3) -> bool {
	with_nav_agent(entity_id, false, |a| {
		write_cvec(out, a.velocity);
		true
	})
}

/// True while the agent crosses an off-mesh link (jump, ladder).
pub extern "C" fn mochi_nav_agent_on_link(entity_id: u64) -> bool {
	with_nav_agent(entity_id, false, |a| a.on_link)
}

/// Queues the navmesh tiles over the box for rebuilding (needs a rebuildable navmesh). False without one.
pub extern "C" fn mochi_nav_invalidate_area(min: *const CVec3, max: *const CVec3) -> bool {
	let (Some(min), Some(max)) = (read_cvec(min), read_cvec(max)) else {
		return false;
	};
	with_navmesh(false, |n| {
		n.invalidate_area(min, max);
		n.supports_rebuild()
	})
}

pub extern "C" fn mochi_nav_agent_set_speed(entity_id: u64, max_speed: f32) {
	with_nav_agent(entity_id, (), |a| a.max_speed = max_speed.max(0.0));
}


// Sprite and Screen API

fn with_sprite(entity_id: u64, f: impl FnOnce(&mut Sprite)) {
	let Some(entity) = hecs::Entity::from_bits(entity_id) else {
		return;
	};
	CURRENT_CONTEXT.with(|ctx| {
		if let Some(ctx) = ctx.borrow().as_ref() {
			let world = unsafe { &*ctx.world.as_ptr() };
			if let Ok(mut sprite) = world.get::<&mut Sprite>(entity) {
				f(&mut sprite);
			}
		}
	});
}

/// Shows another image file; an empty path shows a rectangle of the sprite's color.
pub extern "C" fn mochi_sprite_set_texture(entity_id: u64, path_ptr: *const u8, path_len: usize) {
	let path = decode_str(path_ptr, path_len).unwrap_or_default();
	with_sprite(entity_id, |s| s.texture = path);
}

pub extern "C" fn mochi_sprite_set_flip(entity_id: u64, x: bool, y: bool) {
	with_sprite(entity_id, |s| (s.flip_x, s.flip_y) = (x, y));
}

pub extern "C" fn mochi_sprite_set_order(entity_id: u64, layer: i32, order: i32) {
	with_sprite(entity_id, |s| (s.layer, s.order) = (layer, order));
}

/// Plays a clip of the entity's sprite sheet. One that already plays goes on, unless `restart` is set.
pub extern "C" fn mochi_sprite_play(entity_id: u64, clip_ptr: *const u8, clip_len: usize, restart: bool) {
	let (Some(entity), Some(clip)) = (hecs::Entity::from_bits(entity_id), decode_str(clip_ptr, clip_len)) else {
		return;
	};
	with_world((), |world| {
		let Ok(mut animator) = world.get::<&mut SpriteAnimator>(entity) else { return };
		let changed = animator.clip != clip;
		animator.clip = clip;
		if (changed || restart)
			&& let Ok(mut state) = world.get::<&mut SpriteAnimatorState>(entity)
		{
			state.restart();
		}
	});
}

pub extern "C" fn mochi_sprite_set_speed(entity_id: u64, speed: f32) {
	let Some(entity) = hecs::Entity::from_bits(entity_id) else { return };
	with_world((), |world| {
		if let Ok(mut animator) = world.get::<&mut SpriteAnimator>(entity) {
			animator.speed = speed.max(0.0);
		}
	});
}

fn with_sprite_state<R>(entity_id: u64, default: R, f: impl FnOnce(&SpriteAnimatorState) -> R) -> R {
	let Some(entity) = hecs::Entity::from_bits(entity_id) else {
		return default;
	};
	with_world(None, |world| world.get::<&SpriteAnimatorState>(entity).ok().map(|s| f(&s))).unwrap_or(default)
}

pub extern "C" fn mochi_sprite_finished(entity_id: u64) -> bool {
	with_sprite_state(entity_id, false, |s| s.finished())
}

pub extern "C" fn mochi_sprite_frame(entity_id: u64) -> i32 {
	with_sprite_state(entity_id, 0, |s| s.frame() as i32)
}

pub extern "C" fn mochi_sprite_event_fired(entity_id: u64, name_ptr: *const u8, name_len: usize) -> bool {
	let Some(name) = decode_str(name_ptr, name_len) else {
		return false;
	};
	with_sprite_state(entity_id, false, |s| s.event_fired(&name))
}

/// Where a named point of the clip is in the world. False if the clip has no such point.
pub extern "C" fn mochi_sprite_point(entity_id: u64, name_ptr: *const u8, name_len: usize, out_pos: *mut CVec3) -> bool {
	let (Some(entity), Some(name)) = (hecs::Entity::from_bits(entity_id), decode_str(name_ptr, name_len)) else {
		return false;
	};
	with_world(false, |world| {
		let point = world.query_one::<(&SpriteAnimatorState, &Sprite)>(entity).ok().and_then(|mut q| q.get().and_then(|(state, sprite)| state.point(&name, sprite)));
		let Some(point) = point else { return false };
		write_cvec(out_pos, mochi_ecs::world_pose(world, entity).transform_point(point));
		true
	})
}

fn with_tilemap<R>(entity_id: u64, default: R, f: impl FnOnce(&mut TilemapState) -> R) -> R {
	let Some(entity) = hecs::Entity::from_bits(entity_id) else {
		return default;
	};
	with_world(None, |world| world.get::<&mut TilemapState>(entity).ok().map(|mut t| f(&mut t))).unwrap_or(default)
}

/// How many columns and rows a tilemap has.
pub extern "C" fn mochi_tilemap_size(entity_id: u64, out_columns: *mut i32, out_rows: *mut i32) {
	let (columns, rows) = with_tilemap(entity_id, (0, 0), |t| t.size());
	if !out_columns.is_null() && !out_rows.is_null() {
		unsafe {
			*out_columns = columns as i32;
			*out_rows = rows as i32;
		}
	}
}

/// The tile in a cell of a tilemap, counted from the top left, or -1.
pub extern "C" fn mochi_tile_at(entity_id: u64, x: i32, y: i32) -> i32 {
	with_tilemap(entity_id, None, |t| t.tile(x, y)).map_or(-1, |t| t as i32)
}

/// Puts a tile into a cell, or empties it if `tile` is negative.
pub extern "C" fn mochi_set_tile(entity_id: u64, x: i32, y: i32, tile: i32) -> bool {
	with_tilemap(entity_id, false, |t| t.set_tile(x, y, u32::try_from(tile).ok()))
}

pub extern "C" fn mochi_tile_has_tag(entity_id: u64, x: i32, y: i32, tag_ptr: *const u8, tag_len: usize) -> bool {
	let Some(tag) = decode_str(tag_ptr, tag_len) else {
		return false;
	};
	with_tilemap(entity_id, false, |t| t.has_tag(x, y, &tag))
}

/// The cell at a point of the world, which may lie outside the map. False if the entity has no tilemap.
pub extern "C" fn mochi_cell_at(entity_id: u64, point: *const CVec3, out_x: *mut i32, out_y: *mut i32) -> bool {
	let (Some(entity), Some(point)) = (hecs::Entity::from_bits(entity_id), read_cvec(point)) else {
		return false;
	};
	with_world(false, |world| {
		let local = mochi_ecs::world_pose(world, entity).inverse().transform_point(point);
		let cell = world.query_one::<(&TilemapState, &Sprite)>(entity).ok().and_then(|mut q| q.get().and_then(|(t, sprite)| t.cell_at(sprite, local)));
		let Some((x, y)) = cell.filter(|_| !out_x.is_null() && !out_y.is_null()) else { return false };
		unsafe {
			*out_x = x;
			*out_y = y;
		}
		true
	})
}

/// Where the middle of a cell is in the world. False if the entity has no tilemap.
pub extern "C" fn mochi_cell_center(entity_id: u64, x: i32, y: i32, out_pos: *mut CVec3) -> bool {
	let Some(entity) = hecs::Entity::from_bits(entity_id) else {
		return false;
	};
	with_world(false, |world| {
		let center = world.query_one::<(&TilemapState, &Sprite)>(entity).ok().and_then(|mut q| q.get().and_then(|(t, sprite)| t.cell_center(sprite, x, y)));
		let Some(center) = center else { return false };
		write_cvec(out_pos, mochi_ecs::world_pose(world, entity).transform_point(center));
		true
	})
}

/// Where the cursor is in the window, in pixels from the top left.
pub extern "C" fn mochi_get_mouse_position(out_x: *mut f32, out_y: *mut f32) {
	let (x, y) = CURRENT_CONTEXT.with(|ctx| {
		ctx.borrow().as_ref().map_or((0.0, 0.0), |ctx| unsafe { &*ctx.input.as_ptr() }.mouse_position())
	});
	if !out_x.is_null() && !out_y.is_null() {
		unsafe {
			*out_x = x;
			*out_y = y;
		}
	}
}

/// The ray of the active camera under a point of the window, in pixels from the top left. False without a camera.
pub extern "C" fn mochi_screen_ray(x: f32, y: f32, out_origin: *mut CVec3, out_direction: *mut CVec3) -> bool {
	let (width, height) = with_link((1280.0, 720.0), |link| link.status.screen_size);
	if width <= 0.0 || height <= 0.0 {
		return false;
	}
	let camera = CURRENT_CONTEXT.with(|ctx| {
		let borrow = ctx.borrow();
		mochi_rendering::active_camera(unsafe { &*borrow.as_ref()?.world.as_ptr() })
	});
	let Some((_, transform, camera)) = camera else {
		return false;
	};
	let (origin, direction) = camera.screen_ray(&transform, width / height, x / width, y / height);
	write_cvec(out_origin, origin);
	write_cvec(out_direction, direction);
	true
}


// 2D HUD Overlay API

pub extern "C" fn mochi_hud_screen_width() -> f32 {
	with_link(1280.0, |link| link.status.screen_size.0)
}

pub extern "C" fn mochi_hud_screen_height() -> f32 {
	with_link(720.0, |link| link.status.screen_size.1)
}

pub extern "C" fn mochi_hud_rect(x: f32, y: f32, w: f32, h: f32, r: f32, g: f32, b: f32, a: f32) {
	with_link((), |link| link.hud.rect(x, y, w, h, [r, g, b, a]));
}

#[allow(clippy::too_many_arguments)]
pub extern "C" fn mochi_hud_image(path_ptr: *const u8, path_len: usize, x: f32, y: f32, w: f32, h: f32, r: f32, g: f32, b: f32, a: f32) {
	let Some(path) = decode_str(path_ptr, path_len) else {
		return;
	};
	with_link((), |link| link.hud.image(&path, x, y, w, h, [r, g, b, a]));
}

pub extern "C" fn mochi_hud_rect_outline(x: f32, y: f32, w: f32, h: f32, thickness: f32, r: f32, g: f32, b: f32, a: f32) {
	with_link((), |link| link.hud.rect_outline(x, y, w, h, thickness, [r, g, b, a]));
}

pub extern "C" fn mochi_hud_text(x: f32, y: f32, scale: f32, r: f32, g: f32, b: f32, a: f32, text_ptr: *const u8, text_len: usize) {
	let Some(text) = decode_str(text_ptr, text_len) else {
		return;
	};
	with_link((), |link| link.hud.text(x, y, scale, [r, g, b, a], &text));
}

/// `text` in the font `font`, the engine's if it is empty.
#[allow(clippy::too_many_arguments)]
pub extern "C" fn mochi_hud_write(
	font_ptr: *const u8,
	font_len: usize,
	x: f32,
	y: f32,
	size: f32,
	align: f32,
	shadow: bool,
	r: f32,
	g: f32,
	b: f32,
	a: f32,
	text_ptr: *const u8,
	text_len: usize,
) {
	let Some(text) = decode_str(text_ptr, text_len) else {
		return;
	};
	let font = decode_str(font_ptr, font_len).unwrap_or_default();
	let style = TextStyle { font: &font, size, align };
	with_link((), |link| {
		if shadow {
			let off = (size / 16.0).max(1.0);
			link.hud.write(&mut link.fonts, x + off, y + off, style, [0.0, 0.0, 0.0, a * 0.85], &text);
		}
		link.hud.write(&mut link.fonts, x, y, style, [r, g, b, a], &text);
	});
}

pub extern "C" fn mochi_hud_text_size(
	font_ptr: *const u8,
	font_len: usize,
	size: f32,
	text_ptr: *const u8,
	text_len: usize,
	out_width: *mut f32,
	out_height: *mut f32,
) {
	let text = decode_str(text_ptr, text_len).unwrap_or_default();
	let font = decode_str(font_ptr, font_len).unwrap_or_default();
	let style = TextStyle { font: &font, size, align: 0.0 };
	let (width, height) = with_link((0.0, 0.0), |link| link.fonts.measure(style, &text));
	unsafe {
		if !out_width.is_null() {
			*out_width = width;
		}
		if !out_height.is_null() {
			*out_height = height;
		}
	}
}

pub extern "C" fn mochi_hud_text_shadow(x: f32, y: f32, scale: f32, r: f32, g: f32, b: f32, a: f32, text_ptr: *const u8, text_len: usize) {
	let Some(text) = decode_str(text_ptr, text_len) else {
		return;
	};
	with_link((), |link| link.hud.text_shadow(x, y, scale, [r, g, b, a], &text));
}

pub extern "C" fn mochi_hud_int(x: f32, y: f32, scale: f32, r: f32, g: f32, b: f32, a: f32, val: i32) {
	let s = val.to_string();
	with_link((), |link| link.hud.text_shadow(x, y, scale, [r, g, b, a], &s));
}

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
	let label = decode_str(label_ptr, label_len).unwrap_or_default();
	let s = format!("{label}{val}");
	with_link((), |link| link.hud.text_shadow(x, y, scale, [r, g, b, a], &s));
}


/// The vector or number a property holds, by the names of `mochi_tween`; rotations are euler degrees.
pub extern "C" fn mochi_get_property(entity_id: u64, name_ptr: *const u8, name_len: usize, out: *mut [f32; 4]) -> bool {
	let Some(value) = with_property(entity_id, name_ptr, name_len, |world, entity, property| {
		let value = crate::tween::read(world, entity, property)?;
		Some(match property {
			crate::TweenProperty::Rotation => {
				let [x, y, z, w] = value;
				let e = mochi_math::Euler::from(mochi_math::Quat::new(x, y, z, w));
				[e.pitch.to_degrees().deg, e.yaw.to_degrees().deg, e.roll.to_degrees().deg, 0.0]
			}
			_ => value,
		})
	}) else {
		return false;
	};
	if !out.is_null() {
		unsafe { *out = value };
	}
	true
}

pub extern "C" fn mochi_set_property(entity_id: u64, name_ptr: *const u8, name_len: usize, value: *const [f32; 4]) -> bool {
	if value.is_null() {
		return false;
	}
	let value = unsafe { *value };
	with_property(entity_id, name_ptr, name_len, |world, entity, property| {
		let value = match property {
			crate::TweenProperty::Rotation => crate::quat_value(euler_deg(value[0], value[1], value[2])),
			_ => value,
		};
		crate::tween::write(world, entity, property, value).then_some(())
	})
	.is_some()
}

pub extern "C" fn mochi_set_shared(entity_id: u64, name_ptr: *const u8, name_len: usize, value: *const [f32; 4]) -> bool {
	if value.is_null() {
		return false;
	}
	let value = unsafe { *value };
	with_property(entity_id, name_ptr, name_len, |world, entity, property| {
		crate::tween::write_shared(world, entity, property, value).then_some(())
	})
	.is_some()
}

fn euler_deg(pitch: f32, yaw: f32, roll: f32) -> mochi_math::Quat<f32> {
	use mochi_math::Deg;
	mochi_math::Euler::from_deg(Deg::new(pitch), Deg::new(yaw), Deg::new(roll)).to_quat()
}

fn with_property<R>(
	entity_id: u64,
	name_ptr: *const u8,
	name_len: usize,
	f: impl FnOnce(&mut hecs::World, hecs::Entity, &crate::TweenProperty) -> Option<R>,
) -> Option<R> {
	let entity = hecs::Entity::from_bits(entity_id)?;
	let name = decode_str(name_ptr, name_len)?;
	let Some(property) = tween_property(&name) else {
		mochi_warn!("a script used an unknown property '{name}'");
		return None;
	};
	with_world(None, |world| f(world, entity, &property))
}

fn with_world<R>(default: R, f: impl FnOnce(&mut hecs::World) -> R) -> R {
	CURRENT_CONTEXT.with(|ctx| match ctx.borrow().as_ref() {
		Some(ctx) => f(unsafe { &mut *ctx.world.as_ptr() }),
		None => default,
	})
}

pub extern "C" fn mochi_get_world_position(entity_id: u64, out_pos: *mut CVec3) -> bool {
	let Some(entity) = hecs::Entity::from_bits(entity_id) else {
		return false;
	};
	with_world(false, |world| {
		if !world.contains(entity) {
			return false;
		}
		write_cvec(out_pos, mochi_ecs::world_pose(world, entity).translation);
		true
	})
}

/// Turns the entity's forward (-Z) to `target`, given in the space of its parent.
pub extern "C" fn mochi_look_at(entity_id: u64, target: *const CVec3) {
	let Some(target) = read_cvec(target) else {
		return;
	};
	with_transform_mut(entity_id, |t| {
		let d = target - t.translation;
		let flat = (d.x * d.x + d.z * d.z).sqrt();
		if flat < 1e-4 && d.y.abs() < 1e-4 {
			return;
		}
		let yaw = if flat < 1e-4 { 0.0 } else { (-d.x).atan2(-d.z) };
		t.rotation = euler_deg(d.y.atan2(flat).to_degrees(), yaw.to_degrees(), 0.0);
	});
}

pub extern "C" fn mochi_set_active(entity_id: u64, active: bool) {
	if let Some(entity) = hecs::Entity::from_bits(entity_id) {
		with_world((), |world| mochi_ecs::set_active(world, entity, active));
	}
}

pub extern "C" fn mochi_is_active(entity_id: u64) -> bool {
	hecs::Entity::from_bits(entity_id).is_some_and(|entity| {
		with_world(false, |world| {
			world.contains(entity) && world.get::<&mochi_ecs::InactiveInHierarchy>(entity).is_err()
		})
	})
}

pub extern "C" fn mochi_get_parent(entity_id: u64) -> u64 {
	hecs::Entity::from_bits(entity_id).map_or(0, |entity| {
		with_world(0, |world| world.get::<&Parent>(entity).map_or(0, |p| p.get().to_bits().get()))
	})
}

/// Moves the entity below `parent_id`, or to the root with 0.
pub extern "C" fn mochi_set_parent(entity_id: u64, parent_id: u64) -> bool {
	let Some(entity) = hecs::Entity::from_bits(entity_id) else {
		return false;
	};
	with_world(false, |world| match hecs::Entity::from_bits(parent_id) {
		Some(parent) => mochi_ecs::set_parent(world, entity, parent),
		None => {
			mochi_ecs::remove_parent(world, entity);
			world.contains(entity)
		}
	})
}

pub extern "C" fn mochi_get_child(entity_id: u64, index: u32) -> u64 {
	hecs::Entity::from_bits(entity_id).map_or(0, |entity| {
		with_world(0, |world| {
			let children = world.get::<&Children>(entity).ok();
			children
				.and_then(|c| c.as_slice().get(index as usize).copied())
				.map_or(0, |e| e.to_bits().get())
		})
	})
}

pub extern "C" fn mochi_entity_exists(entity_id: u64) -> bool {
	hecs::Entity::from_bits(entity_id).is_some_and(|entity| with_world(false, |world| world.contains(entity)))
}

pub extern "C" fn mochi_set_ambient_light(r: f32, g: f32, b: f32) {
	push_post_process(PostProcessRequest::AmbientLight([r.max(0.0), g.max(0.0), b.max(0.0)]));
}

/// `level`: 0 = info, 1 = warning, 2 = error.
pub extern "C" fn mochi_script_log(level: u32, text_ptr: *const u8, text_len: usize) {
	let text = decode_str(text_ptr, text_len).unwrap_or_default();
	match level {
		0 => mochi_log!("{text}"),
		1 => mochi_warn!("{text}"),
		_ => mochi_error!("{text}"),
	}
}

/// A number in 0..1 that differs from one run to the next.
pub extern "C" fn mochi_random() -> f32 {
	thread_local! {
		static STATE: std::cell::Cell<u64> = std::cell::Cell::new({
			use std::hash::BuildHasher;
			std::hash::RandomState::new().hash_one(0_u8)
		});
	}
	STATE.with(|state| {
		let next = state.get().wrapping_add(0x9e37_79b9_7f4a_7c15);
		state.set(next);
		let mut z = next;
		z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
		z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
		z ^= z >> 31;
		(z >> 40) as f32 / (1_u64 << 24) as f32
	})
}

/// Plays the entity's timeline from the start, or the one at `path` if it is not empty.
pub extern "C" fn mochi_timeline_play(entity_id: u64, path_ptr: *const u8, path_len: usize) {
	let (Some(entity), Some(path)) = (hecs::Entity::from_bits(entity_id), decode_str(path_ptr, path_len)) else {
		return;
	};
	with_world((), |world| {
		if !world.contains(entity) || (path.is_empty() && world.get::<&TimelinePlayer>(entity).is_err()) {
			return;
		}
		if world.get::<&TimelinePlayer>(entity).is_err() {
			let _ = world.insert_one(entity, TimelinePlayer::default());
		}
		if !path.is_empty()
			&& let Ok(mut player) = world.get::<&mut TimelinePlayer>(entity)
		{
			player.timeline = path;
		}
		// The asset manager loads a new timeline and plays it if there is a state already.
		if world.get::<&TimelineState>(entity).is_err() {
			let _ = world.insert_one(entity, TimelineState::new(String::new(), None, true));
		}
		if let Ok(mut state) = world.get::<&mut TimelineState>(entity) {
			state.play();
		}
	});
}

fn with_timeline<R>(entity_id: u64, default: R, f: impl FnOnce(&mut TimelineState) -> R) -> R {
	let Some(entity) = hecs::Entity::from_bits(entity_id) else {
		return default;
	};
	with_world(None, |world| world.get::<&mut TimelineState>(entity).ok().map(|mut s| f(&mut s))).unwrap_or(default)
}

pub extern "C" fn mochi_timeline_pause(entity_id: u64, paused: bool) {
	with_timeline(entity_id, (), |s| s.set_paused(paused));
}

pub extern "C" fn mochi_timeline_seek(entity_id: u64, time: f32) {
	with_timeline(entity_id, (), |s| s.seek(time));
}

pub extern "C" fn mochi_timeline_set_speed(entity_id: u64, speed: f32) {
	let Some(entity) = hecs::Entity::from_bits(entity_id) else { return };
	with_world((), |world| {
		if let Ok(mut player) = world.get::<&mut TimelinePlayer>(entity) {
			player.speed = speed.max(0.0);
		}
	});
}

pub extern "C" fn mochi_timeline_time(entity_id: u64) -> f32 {
	with_timeline(entity_id, 0.0, |s| s.time())
}

pub extern "C" fn mochi_timeline_finished(entity_id: u64) -> bool {
	with_timeline(entity_id, false, |s| s.finished())
}

pub extern "C" fn mochi_timeline_event_fired(entity_id: u64, name_ptr: *const u8, name_len: usize) -> bool {
	let Some(name) = decode_str(name_ptr, name_len) else {
		return false;
	};
	with_timeline(entity_id, false, |s| s.event_fired(&name))
}
