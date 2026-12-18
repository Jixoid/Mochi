// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::sync::Mutex;

use mochi_input::Input;
use mochi_math::Vec3;
use mochi_phi::{BodyDef, ColliderDef, ColliderShape, PhysicsConfig, PhysicsWorld};
use mochi_phi_baryon::BaryonBackend;
use mochi_rendering::{Camera, ParticleEmitter, ParticleEmitterSettings};
use mochi_physics::{CharacterControllerComponent, ColliderComponent, RigidBodyComponent};
use mochi_ecs::{Scene, LocalTransform};
use mochi_script::ScriptSystem;
use mochi_script::api::{
	CRaycastHit, CVec3, ContextGuard, current_time_scale, mochi_clone_entity, mochi_despawn_entity, mochi_find_entity_by_name,
	mochi_get_camera_fov, mochi_get_f32, mochi_get_forward, mochi_get_position, mochi_get_time_scale, mochi_has_f32, mochi_has_tag,
	mochi_overlap_sphere, mochi_play_sound, mochi_play_sound_3d, mochi_raycast_ignore, mochi_set_camera_fov, mochi_set_f32,
	mochi_has_particle_emitter, mochi_particle_burst, mochi_particle_count, mochi_particle_is_playing, mochi_particle_play,
	mochi_particle_restart, mochi_particle_set_intensity, mochi_particle_set_rate, mochi_particle_set_start_color, mochi_particle_stop,
	mochi_set_point_light_color, mochi_set_tag, mochi_set_time_scale, mochi_set_visible, mochi_sweep_capsule, mochi_trigger_hitstop,
	take_requested_hitstop, take_requested_sounds,
};
use mochi_script::api::{mochi_cc_get_ground_normal, mochi_cc_is_grounded, mochi_cc_move, mochi_has_character_controller, mochi_set_position};
use mochi_script::api::{PostProcessRequest, mochi_set_auto_exposure, mochi_set_fog, mochi_set_fog_color, take_requested_post_process};


static GLOBAL_STATE_LOCK: Mutex<()> = Mutex::new(());

#[test]
fn script_play_sound_queues_and_clamps_volume() {
	let _lock = GLOBAL_STATE_LOCK.lock().unwrap_or_else(|e| e.into_inner());

	// Drain any prior requests
	let _ = take_requested_sounds();

	let path = "audio/step.wav";
	mochi_play_sound(path.as_ptr(), path.len(), 6.0);
	mochi_play_sound(path.as_ptr(), path.len(), -0.5);
	// Null / empty paths must be safely ignored
	mochi_play_sound(std::ptr::null(), 0, 1.0);

	let requests = take_requested_sounds();
	assert_eq!(requests.len(), 2);
	assert_eq!(requests[0].path, "audio/step.wav");
	assert!((requests[0].volume - 4.0).abs() < 1e-6);
	assert!((requests[1].volume - 0.0).abs() < 1e-6);

	// Subsequent drain must be empty
	assert!(take_requested_sounds().is_empty());
}

#[test]
fn script_scene_abi_is_safe_without_active_scene_context() {
	// Without an active scene context, lookups return 0 and mutators are safe no-ops.
	let name = "Player";
	assert_eq!(mochi_find_entity_by_name(name.as_ptr(), name.len()), 0);
	assert_eq!(mochi_find_entity_by_name(std::ptr::null(), 0), 0);
	mochi_set_visible(42, false);
	mochi_set_point_light_color(42, 1.0, 0.5, 0.25);
}

#[test]
fn script_play_sound_3d_and_time_hitstop() {
	let _lock = GLOBAL_STATE_LOCK.lock().unwrap_or_else(|e| e.into_inner());

	let _ = take_requested_sounds();
	let _ = take_requested_hitstop();

	let path = "audio/parry.wav";
	let pos = CVec3 { x: 1.0, y: 2.0, z: 3.0 };
	mochi_play_sound_3d(path.as_ptr(), path.len(), &pos, 1.5);
	let requests = take_requested_sounds();
	assert_eq!(requests.len(), 1);
	assert_eq!(requests[0].path, "audio/parry.wav");
	assert_eq!(requests[0].position, Some(Vec3::new(1.0, 2.0, 3.0)));

	mochi_set_time_scale(0.5);
	assert!((mochi_get_time_scale() - 0.5).abs() < 1e-6);
	assert!((current_time_scale() - 0.5).abs() < 1e-6);
	mochi_set_time_scale(1.0);

	mochi_trigger_hitstop(0.05);
	mochi_trigger_hitstop(0.08);
	mochi_trigger_hitstop(0.02);
	let hs = take_requested_hitstop();
	assert!((hs - 0.08).abs() < 1e-6);
	assert!((take_requested_hitstop() - 0.0).abs() < 1e-6);
}

#[test]
fn script_physics_queries_camera_and_clone_despawn() {
	let mut scene = Scene::new();
	let mut physics = PhysicsWorld::new(&BaryonBackend, PhysicsConfig::default()).unwrap();
	let input = Input::new();

	// Spawn player entity with capsule body + camera
	let player_def = BodyDef::kinematic().with_position(Vec3::new(0.0, 1.0, 0.0));
	let player_handle = physics.create_body(&player_def).unwrap();
	let player_col_def = ColliderDef::new(ColliderShape::capsule(0.4, 1.0));
	let player_col = physics.add_collider(player_handle, &player_col_def).unwrap();
	let player = scene.world_mut().spawn((
		LocalTransform::new(Vec3::new(0.0, 1.0, 0.0)),
		Camera::default(),
		RigidBodyComponent {
			def: player_def,
			handle: player_handle,
		},
		ColliderComponent {
			def: player_col_def,
			handle: player_col,
		},
	));

	// Spawn wall entity behind player along -Z (forward)
	let wall_def = BodyDef::static_body().with_position(Vec3::new(0.0, 1.0, -5.0));
	let wall_handle = physics.create_body(&wall_def).unwrap();
	let wall_col_def = ColliderDef::new(ColliderShape::box_shape(2.0, 2.0, 0.5));
	let wall_col = physics.add_collider(wall_handle, &wall_col_def).unwrap();
	let wall = scene.world_mut().spawn((
		LocalTransform::new(Vec3::new(0.0, 1.0, -5.0)),
		RigidBodyComponent {
			def: wall_def,
			handle: wall_handle,
		},
		ColliderComponent {
			def: wall_col_def,
			handle: wall_col,
		},
	));

	let _guard = ContextGuard::new(scene.world_mut(), &mut physics, &input, 1.0);

	// Camera FOV + forward vector
	let player_id = player.to_bits().get();
	let wall_id = wall.to_bits().get();
	mochi_set_camera_fov(player_id, 105.0);
	assert!((mochi_get_camera_fov(player_id) - 105.0).abs() < 1e-4);

	let mut fwd = CVec3::default();
	mochi_get_forward(player_id, &mut fwd);
	assert!((fwd.z + 1.0).abs() < 1e-4);

	// Filtered raycast ignoring player hits wall
	let origin = CVec3 { x: 0.0, y: 1.0, z: 0.0 };
	let mut hit = CRaycastHit::default();
	assert!(mochi_raycast_ignore(&origin, &fwd, 10.0, u32::MAX, player_id, &mut hit));
	assert_eq!(hit.entity, wall_id);

	// Filtered capsule sweep ignoring player hits wall
	let mut sweep = CRaycastHit::default();
	assert!(mochi_sweep_capsule(&origin, 0.4, 1.0, &fwd, 10.0, u32::MAX, player_id, &mut sweep));
	assert_eq!(sweep.entity, wall_id);

	// Overlap sphere around wall finds wall
	let wall_center = CVec3 { x: 0.0, y: 1.0, z: -5.0 };
	let mut found = [0u64; 4];
	let count = mochi_overlap_sphere(&wall_center, 1.5, u32::MAX, found.as_mut_ptr(), found.len());
	assert!(count >= 1);
	assert!(found[..count].contains(&wall_id));

	// Per-entity Tag & ScriptVars (inherited on clone!)
	let tag = "enemy";
	let hp_key = "hp";
	mochi_set_tag(wall_id, tag.as_ptr(), tag.len());
	assert!(mochi_has_tag(wall_id, tag.as_ptr(), tag.len()));
	mochi_set_f32(wall_id, hp_key.as_ptr(), hp_key.len(), 75.0);
	assert!(mochi_has_f32(wall_id, hp_key.as_ptr(), hp_key.len()));
	assert!((mochi_get_f32(wall_id, hp_key.as_ptr(), hp_key.len(), 0.0) - 75.0).abs() < 1e-4);

	// Clone wall to new position and verify inherited tag/vars, then despawn it
	let clone_pos = CVec3 { x: 10.0, y: 2.0, z: 0.0 };
	let cloned_id = mochi_clone_entity(wall_id, &clone_pos);
	assert_ne!(cloned_id, 0);
	assert!(mochi_has_tag(cloned_id, tag.as_ptr(), tag.len()));
	assert!((mochi_get_f32(cloned_id, hp_key.as_ptr(), hp_key.len(), 0.0) - 75.0).abs() < 1e-4);
	let mut out_pos = CVec3::default();
	mochi_get_position(cloned_id, &mut out_pos);
	assert!((out_pos.x - 10.0).abs() < 1e-4);

	// Despawn is deferred: the entity stays alive until the script system flushes the queue.
	assert!(mochi_despawn_entity(cloned_id));
	assert!(mochi_despawn_entity(cloned_id), "queued entity still exists until the flush");
	drop(_guard);
	let cloned = hecs::Entity::from_bits(cloned_id).unwrap();
	assert!(scene.world().contains(cloned));

	ScriptSystem::new().update(&mut scene, &mut physics, &input, 0.0, 1.0, |_| None);
	assert!(!scene.world().contains(cloned));
	assert!(scene.world().contains(wall));

	let _guard = ContextGuard::new(scene.world_mut(), &mut physics, &input, 1.0);
	assert!(!mochi_despawn_entity(cloned_id));
}

#[test]
fn script_particle_emitter_controls() {
	let mut scene = Scene::new();
	let mut physics = PhysicsWorld::new(&BaryonBackend, PhysicsConfig::default()).unwrap();
	let input = Input::new();

	let emitter = scene.world_mut().spawn((
		LocalTransform::default(),
		ParticleEmitter::new(ParticleEmitterSettings {
			autoplay: false,
			spawn_rate: 0.0,
			lifetime: [10.0, 10.0],
			seed: 7,
			..Default::default()
		}),
	));
	let plain = scene.world_mut().spawn((LocalTransform::default(),));
	let id = emitter.to_bits().get();
	let plain_id = plain.to_bits().get();

	{
		let _guard = ContextGuard::new(scene.world_mut(), &mut physics, &input, 0.0);
		assert!(mochi_has_particle_emitter(id));
		assert!(!mochi_has_particle_emitter(plain_id));
		assert!(!mochi_particle_is_playing(id));

		// Calls on entities without an emitter are safe no-ops
		mochi_particle_burst(plain_id, 10);
		assert_eq!(mochi_particle_count(plain_id), 0);

		// Burst emits even while stopped
		mochi_particle_burst(id, 5);
		mochi_particle_set_start_color(id, 4.0, 1.0, 0.5, 1.0);
		mochi_particle_set_intensity(id, 2.0);
	}
	mochi_rendering::update_particles(scene.world_mut(), 0.016);

	{
		let _guard = ContextGuard::new(scene.world_mut(), &mut physics, &input, 0.0);
		assert_eq!(mochi_particle_count(id), 5);

		mochi_particle_set_rate(id, 100.0);
		mochi_particle_play(id);
		assert!(mochi_particle_is_playing(id));
	}
	mochi_rendering::update_particles(scene.world_mut(), 0.1);

	{
		let _guard = ContextGuard::new(scene.world_mut(), &mut physics, &input, 0.0);
		assert!(mochi_particle_count(id) >= 14, "5 burst + ~10 from rate");

		mochi_particle_stop(id, false);
		assert!(!mochi_particle_is_playing(id));
		assert!(mochi_particle_count(id) > 0, "stop without clear keeps live particles");

		mochi_particle_stop(id, true);
		assert_eq!(mochi_particle_count(id), 0);

		mochi_particle_restart(id);
		assert!(mochi_particle_is_playing(id));
	}

	let e = scene.world().get::<&ParticleEmitter>(emitter).unwrap();
	assert_eq!(e.settings.start_color, [4.0, 1.0, 0.5, 1.0]);
	assert_eq!(e.settings.intensity, 2.0);
	assert_eq!(e.settings.spawn_rate, 100.0);
}


#[test]
fn script_fog_and_auto_exposure_requests_are_queued_and_sanitized() {
	let _lock = GLOBAL_STATE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
	let _ = take_requested_post_process();

	mochi_set_fog(true, -1.0, 0.3, 2.0);
	mochi_set_fog_color(0.5, -2.0, 1.5);
	mochi_set_auto_exposure(true, 2.0, -3.0);

	let requests = take_requested_post_process();
	assert_eq!(requests.len(), 3);
	match &requests[0] {
		PostProcessRequest::Fog {
			enabled,
			density,
			height_falloff,
			base_height,
		} => {
			assert!(*enabled);
			assert_eq!(*density, 0.0);
			assert!((*height_falloff - 0.3).abs() < 1e-6);
			assert!((*base_height - 2.0).abs() < 1e-6);
		}
		other => panic!("unexpected request {other:?}"),
	}
	match &requests[1] {
		PostProcessRequest::FogColor(c) => assert_eq!(*c, [0.5, 0.0, 1.5]),
		other => panic!("unexpected request {other:?}"),
	}
	match &requests[2] {
		PostProcessRequest::AutoExposure { enabled, min_ev, max_ev } => {
			assert!(*enabled);
			assert_eq!(*min_ev, 2.0);
			// max_ev never drops below min_ev
			assert_eq!(*max_ev, 2.0);
		}
		other => panic!("unexpected request {other:?}"),
	}
	assert!(take_requested_post_process().is_empty());
}


fn spawn_static_box(scene: &mut Scene, physics: &mut PhysicsWorld, center: Vec3<f32>, half: Vec3<f32>, rotation: mochi_math::Quat<f32>) {
	let def = BodyDef::static_body().with_position(center).with_rotation(rotation);
	let handle = physics.create_body(&def).unwrap();
	let col_def = ColliderDef::new(ColliderShape::box_shape(half.x, half.y, half.z));
	let col = physics.add_collider(handle, &col_def).unwrap();
	scene.world_mut().spawn((
		LocalTransform::new(center),
		RigidBodyComponent { def, handle },
		ColliderComponent { def: col_def, handle: col },
	));
}

fn cc_position(id: u64) -> CVec3 {
	let mut p = CVec3::default();
	mochi_get_position(id, &mut p);
	p
}

#[test]
fn character_controller_lands_slides_along_walls_and_climbs_steps() {
	let _lock = GLOBAL_STATE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
	let mut scene = Scene::new();
	let mut physics = PhysicsWorld::new(&BaryonBackend, PhysicsConfig::default()).unwrap();
	let input = Input::new();
	let ident = mochi_math::Quat::IDENTITY;

	// Floor (top at y = 0), wall at x = 2.5, a 0.3 m step at z <= -3 and a steep (60 deg) ramp at x <= -3
	spawn_static_box(
		&mut scene,
		&mut physics,
		Vec3::new(0.0, -0.5, 0.0),
		Vec3::new(20.0, 0.5, 20.0),
		ident,
	);
	spawn_static_box(&mut scene, &mut physics, Vec3::new(3.0, 2.0, 0.0), Vec3::new(0.5, 2.0, 6.0), ident);
	spawn_static_box(
		&mut scene,
		&mut physics,
		Vec3::new(0.0, 0.15, -5.0),
		Vec3::new(1.0, 0.15, 2.0),
		ident,
	);
	let steep = mochi_math::Quat::from_axis_angle(Vec3::new(0.0, 0.0, 1.0), mochi_math::Rad::new(60f32.to_radians()));
	spawn_static_box(&mut scene, &mut physics, Vec3::new(-4.0, 0.0, 3.0), Vec3::new(2.0, 0.1, 1.5), steep);

	let player = scene.world_mut().spawn((
		LocalTransform::new(Vec3::new(0.0, 1.5, 0.0)),
		CharacterControllerComponent::new(1.8, 0.35, 45.0, 0.35, 0.02),
	));
	let id = player.to_bits().get();

	let _guard = ContextGuard::new(scene.world_mut(), &mut physics, &input, 1.0);
	assert!(mochi_has_character_controller(id));

	// Falls onto the floor and stays grounded with an up normal
	for _ in 0..20 {
		mochi_cc_move(id, 0.0, -0.1, 0.0);
	}
	let p = cc_position(id);
	assert!(mochi_cc_is_grounded(id));
	assert!((p.y - 0.9).abs() < 0.05, "landed at y = {}", p.y);
	let mut n = CVec3::default();
	assert!(mochi_cc_get_ground_normal(id, &mut n));
	assert!(n.y > 0.99);

	// Blocked by the wall: the capsule surface stops at x = 2.5
	for _ in 0..50 {
		mochi_cc_move(id, 0.1, -0.05, 0.0);
	}
	let p = cc_position(id);
	assert!(p.x < 2.5 - 0.3 && p.x > 2.5 - 0.45, "stopped at x = {}", p.x);
	assert!(mochi_cc_is_grounded(id));

	// Pushing diagonally into the wall slides along it
	let before = cc_position(id);
	for _ in 0..10 {
		mochi_cc_move(id, 0.1, -0.05, 0.1);
	}
	let after = cc_position(id);
	assert!(after.z - before.z > 0.8, "slid {} along the wall", after.z - before.z);
	assert!((after.x - before.x).abs() < 0.05);

	// Walks onto the 0.3 m step automatically
	mochi_set_position(id, &CVec3 { x: 0.0, y: 0.92, z: 0.0 });
	mochi_cc_move(id, 0.0, -0.05, 0.0);
	for _ in 0..40 {
		mochi_cc_move(id, 0.0, -0.05, -0.1);
	}
	let p = cc_position(id);
	assert!(p.z < -3.5, "stuck in front of the step at z = {}", p.z);
	assert!((p.y - 1.2).abs() < 0.08, "on the step at y = {}", p.y);
	assert!(mochi_cc_is_grounded(id));

	// Cannot walk up the steep ramp
	mochi_set_position(id, &CVec3 { x: 0.0, y: 0.92, z: 3.0 });
	mochi_cc_move(id, 0.0, -0.05, 0.0);
	for _ in 0..60 {
		mochi_cc_move(id, -0.1, -0.05, 0.0);
	}
	let p = cc_position(id);
	assert!(p.y < 1.3, "climbed the steep ramp to y = {}", p.y);
}

#[test]
fn script_audio_source_controls_and_bus_requests() {
	use mochi_audio::{AudioRequest, AudioSource};
	use mochi_script::api::{
		AudioBusRequest, mochi_audio_is_playing, mochi_audio_pause, mochi_audio_play, mochi_audio_set_clip, mochi_audio_set_pitch,
		mochi_audio_set_volume, mochi_audio_stop, mochi_bus_get_volume_db, mochi_bus_set_effect_param, mochi_bus_set_mute,
		mochi_bus_set_volume_db, mochi_has_audio_source, mochi_play_sound_bus, publish_bus_volumes, take_requested_bus_changes,
	};
	let _lock = GLOBAL_STATE_LOCK.lock().unwrap_or_else(|e| e.into_inner());

	let mut scene = Scene::new();
	let mut physics = PhysicsWorld::new(&BaryonBackend, PhysicsConfig::default()).unwrap();
	let input = Input::new();
	let source = scene.world_mut().spawn((
		LocalTransform::default(),
		AudioSource {
			autoplay: false,
			..AudioSource::new("audio/hum.ogg")
		},
	));
	let plain = scene.world_mut().spawn((LocalTransform::default(),));
	let id = source.to_bits().get();
	let plain_id = plain.to_bits().get();

	{
		let _guard = ContextGuard::new(scene.world_mut(), &mut physics, &input, 0.0);
		assert!(mochi_has_audio_source(id));
		assert!(!mochi_has_audio_source(plain_id));
		assert!(!mochi_audio_is_playing(id));

		mochi_audio_play(id);
		assert!(mochi_audio_is_playing(id), "a pending play counts as playing");
		mochi_audio_set_volume(id, 9.0);
		mochi_audio_set_pitch(id, 0.0);
		let clip = "audio/other.wav";
		mochi_audio_set_clip(id, clip.as_ptr(), clip.len());

		// No-ops on entities without a source.
		mochi_audio_play(plain_id);
		mochi_audio_stop(plain_id);
	}
	{
		let a = scene.world().get::<&AudioSource>(source).unwrap();
		assert_eq!(a.request, Some(AudioRequest::Play));
		assert_eq!(a.volume, 4.0);
		assert_eq!(a.pitch, 0.05);
		assert_eq!(a.clip, "audio/other.wav");
	}
	{
		let _guard = ContextGuard::new(scene.world_mut(), &mut physics, &input, 0.0);
		mochi_audio_pause(id);
		assert!(!mochi_audio_is_playing(id));
	}

	// Clones get settings but no runtime state.
	scene.world().get::<&mut AudioSource>(source).unwrap().playing = true;
	{
		let _guard = ContextGuard::new(scene.world_mut(), &mut physics, &input, 0.0);
		let pos = CVec3 { x: 1.0, y: 0.0, z: 0.0 };
		let clone_id = mochi_clone_entity(id, &pos);
		assert!(mochi_has_audio_source(clone_id));
		assert!(!mochi_audio_is_playing(clone_id));
	}

	let _ = take_requested_bus_changes();
	publish_bus_volumes(vec![("Music".into(), -6.0)]);
	let (music, sfx, mix) = ("Music", "SFX", "mix");
	assert_eq!(mochi_bus_get_volume_db(music.as_ptr(), music.len(), 0.0), -6.0);
	assert_eq!(mochi_bus_get_volume_db(sfx.as_ptr(), sfx.len(), 1.5), 1.5);
	mochi_bus_set_volume_db(music.as_ptr(), music.len(), -12.0);
	assert_eq!(mochi_bus_get_volume_db(music.as_ptr(), music.len(), 0.0), -12.0, "setter updates the script-side mirror");
	mochi_bus_set_mute(sfx.as_ptr(), sfx.len(), true);
	mochi_bus_set_effect_param(sfx.as_ptr(), sfx.len(), 1, mix.as_ptr(), mix.len(), 0.25);
	assert_eq!(
		take_requested_bus_changes(),
		vec![
			AudioBusRequest::SetVolumeDb("Music".into(), -12.0),
			AudioBusRequest::SetMute("SFX".into(), true),
			AudioBusRequest::SetEffectParam {
				bus: "SFX".into(),
				index: 1,
				param: "mix".into(),
				value: 0.25
			},
		]
	);

	let _ = take_requested_sounds();
	let theme = "music/theme.ogg";
	mochi_script::api::mochi_play_music(theme.as_ptr(), theme.len(), std::ptr::null(), 0, 0.7, true);
	let music = take_requested_sounds();
	assert!(music[0].stream && music[0].looping);
	assert_eq!(music[0].bus.as_deref(), Some("Music"));
	assert!(!mochi_script::api::take_requested_music_stop());
	mochi_script::api::mochi_stop_music();
	assert!(mochi_script::api::take_requested_music_stop());
	assert!(!mochi_script::api::take_requested_music_stop());

	let path = "audio/ui.wav";
	mochi_play_sound_bus(path.as_ptr(), path.len(), "UI".as_ptr(), 2, 1.0);
	let sounds = take_requested_sounds();
	assert_eq!(sounds.len(), 1);
	assert_eq!(sounds[0].bus.as_deref(), Some("UI"));
}

#[test]
fn script_tweens_schedule_chain_and_kill() {
	use mochi_script::api::{
		TWEEN_PING_PONG, TWEEN_RELATIVE, mochi_tween, mochi_tween_is_running, mochi_tween_kill, mochi_tween_kill_entity,
		mochi_tween_set_paused,
	};
	let mut scene = Scene::new();
	let mut physics = PhysicsWorld::new(&BaryonBackend, PhysicsConfig::default()).unwrap();
	let input = Input::new();
	let e = scene.world_mut().spawn((LocalTransform::default(),));
	let id = e.to_bits().get();
	let s = |v: &'static str| (v.as_ptr(), v.len());

	let (first, chained, looping, bad_prop, bad_ease);
	{
		let _guard = ContextGuard::with_scene(&mut scene, &mut physics, &input, 0.0);
		let (p, pl) = s("position");
		let (e1, el) = s("OutQuad");
		first = mochi_tween(id, p, pl, 2.0, 0.0, 0.0, 0.0, 1.0, e1, el, 0.0, 1, 0, 0);
		let (r, rl) = s("rotation");
		chained = mochi_tween(id, r, rl, 0.0, 90.0, 0.0, 0.0, 1.0, std::ptr::null(), 0, 0.0, 1, 0, first);
		let (v, vl) = s("var:charge");
		looping = mochi_tween(id, v, vl, 1.0, 0.0, 0.0, 0.0, 0.5, e1, el, 0.0, 0, TWEEN_RELATIVE | TWEEN_PING_PONG, 0);
		let (x, xl) = s("wobble");
		bad_prop = mochi_tween(id, x, xl, 1.0, 0.0, 0.0, 0.0, 1.0, e1, el, 0.0, 1, 0, 0);
		let (w, wl) = s("Wobble");
		bad_ease = mochi_tween(id, p, pl, 0.0, 0.0, 0.0, 0.0, 1.0, w, wl, 0.0, 1, 0, 0);
		mochi_tween_kill(bad_ease);
		assert!(first != 0 && chained != 0 && looping != 0);
		assert_eq!(bad_prop, 0, "unknown property is rejected");
		assert!(bad_ease != 0, "unknown ease falls back to Linear");
		assert!(mochi_tween_is_running(chained));
	}
	for _ in 0..105 {
		mochi_script::update_tweens(&mut scene, 0.01);
	}
	{
		let tf = scene.world().get::<&LocalTransform>(e).unwrap();
		assert_eq!(tf.translation.x, 2.0);
	}
	{
		let _guard = ContextGuard::with_scene(&mut scene, &mut physics, &input, 0.0);
		assert!(!mochi_tween_is_running(first));
		assert!(mochi_tween_is_running(chained), "rotation starts after the move");
		mochi_tween_set_paused(chained, true);
	}
	let before = scene.world().get::<&LocalTransform>(e).unwrap().rotation;
	mochi_script::update_tweens(&mut scene, 0.25);
	assert_eq!(scene.world().get::<&LocalTransform>(e).unwrap().rotation, before, "paused tween holds");

	{
		let _guard = ContextGuard::with_scene(&mut scene, &mut physics, &input, 0.0);
		mochi_tween_kill_entity(id);
		assert!(!mochi_tween_is_running(chained) && !mochi_tween_is_running(looping));
	}
	{
		// A world-only context has no tween system: calls are safe no-ops.
		let _guard = ContextGuard::new(scene.world_mut(), &mut physics, &input, 0.0);
		let (p, pl) = s("position");
		assert_eq!(mochi_tween(id, p, pl, 1.0, 0.0, 0.0, 0.0, 1.0, std::ptr::null(), 0, 0.0, 1, 0, 0), 0);
	}
	assert!(scene.resource::<mochi_script::TweenSystem>().is_none_or(|t| t.is_empty()));
}

#[test]
fn script_animator_parameters_states_and_layers() {
	use std::sync::Arc;
	use mochi_files::manimgraph::{
		AnimConditionDesc, AnimGraphDesc, AnimLayerBlend, AnimLayerDesc, AnimMotionDesc, AnimParamDesc, AnimParamKind, AnimStateDesc,
		AnimTransitionDesc,
	};
	use mochi_math::{Mat4x4, Quat};
	use mochi_animation::{AnimGraph, Animator, RigNode, RigSkin, Skeleton, SkeletonRig};
	use mochi_script::api::{
		mochi_anim_get_param, mochi_anim_in_state, mochi_anim_is_transitioning, mochi_anim_layer_index, mochi_anim_set_bool,
		mochi_anim_set_float, mochi_anim_set_int, mochi_anim_set_layer_weight, mochi_anim_trigger,
	};

	let state = |name: &str| AnimStateDesc {
		name: name.into(),
		motion: AnimMotionDesc::Clip(name.into()),
		speed: 1.0,
		looping: true,
	};
	let param = |name: &str, kind| AnimParamDesc { name: name.into(), kind };
	let desc = AnimGraphDesc {
		parameters: vec![
			param("speed", AnimParamKind::Float(0.0)),
			param("weapon", AnimParamKind::Int(0)),
			param("crouch", AnimParamKind::Bool(false)),
			param("jump", AnimParamKind::Trigger),
		],
		layers: vec![
			AnimLayerDesc {
				name: "Base".into(),
				weight: 1.0,
				blend: AnimLayerBlend::Override,
				mask: Vec::new(),
				mask_children: true,
				entry: String::new(),
				states: vec![state("Idle"), state("Jump")],
				transitions: vec![AnimTransitionDesc {
					from: "Idle".into(),
					to: "Jump".into(),
					conditions: vec![AnimConditionDesc::Trigger("jump".into())],
					duration: 0.2,
					exit_time: None,
					interruptible: false,
				}],
			},
			AnimLayerDesc {
				name: "Upper".into(),
				weight: 1.0,
				blend: AnimLayerBlend::Override,
				mask: Vec::new(),
				mask_children: true,
				entry: String::new(),
				states: vec![state("Aim")],
				transitions: Vec::new(),
			},
		],
		events: Vec::new(),
	};
	let graph = Arc::new(AnimGraph::new(&desc).unwrap());
	let rig = Arc::new(SkeletonRig::new(
		vec![RigNode {
			name: "Root".into(),
			parent: None,
			translation: Vec3::ZERO,
			rotation: Quat::IDENTITY,
			scale: Vec3::new(1.0, 1.0, 1.0),
		}],
		vec![RigSkin {
			name: "skin".into(),
			joint_node_indices: vec![0],
			inverse_bind_matrices: vec![Mat4x4::IDENTITY],
		}],
		Vec::new(),
	));

	let mut scene = Scene::new();
	let mut physics = PhysicsWorld::new(&BaryonBackend, PhysicsConfig::default()).unwrap();
	let input = Input::new();
	let root = scene.world_mut().spawn((LocalTransform::default(),));
	// The skinned mesh lives on a child, as glTF imports usually do.
	let mesh = scene.world_mut().spawn((
		LocalTransform::default(),
		Skeleton::new(1),
		Animator::new(Arc::clone(&graph), Arc::clone(&rig), 0),
	));
	scene.set_parent(mesh, root);
	let (id, mesh_id) = (root.to_bits().get(), mesh.to_bits().get());
	let s = |v: &'static str| (v.as_ptr(), v.len());

	{
		let _guard = ContextGuard::with_scene(&mut scene, &mut physics, &input, 0.0);
		let (n, l) = s("speed");
		assert!(mochi_anim_set_float(id, n, l, 3.5), "parameters reach animators on children");
		assert_eq!(mochi_anim_get_param(id, n, l, -1.0), 3.5);
		let (w, wl) = s("weapon");
		assert!(mochi_anim_set_int(id, w, wl, 2));
		assert!(!mochi_anim_set_float(id, w, wl, 2.0), "wrong parameter kind is rejected");
		let (c, cl) = s("crouch");
		assert!(mochi_anim_set_bool(mesh_id, c, cl, true));
		let (m, ml) = s("missing");
		assert_eq!(mochi_anim_get_param(id, m, ml, -1.0), -1.0);

		let (st, stl) = s("Idle");
		assert!(mochi_anim_in_state(id, 0, st, stl));
		let (j, jl) = s("jump");
		assert!(mochi_anim_trigger(id, j, jl));
		let (u, ul) = s("Upper");
		assert_eq!(mochi_anim_layer_index(id, u, ul), 1);
		assert_eq!(mochi_anim_layer_index(id, m, ml), -1);
		assert!(mochi_anim_set_layer_weight(id, 1, 0.25));
		assert!(!mochi_anim_set_layer_weight(id, 7, 0.25));
	}
	mochi_animation::update_animations(scene.world_mut(), 0.016);
	{
		let _guard = ContextGuard::with_scene(&mut scene, &mut physics, &input, 0.0);
		let (st, stl) = s("Jump");
		assert!(mochi_anim_in_state(id, 0, st, stl));
		assert!(mochi_anim_is_transitioning(id, 0));
		let (j, jl) = s("jump");
		assert_eq!(mochi_anim_get_param(id, j, jl, -1.0), 0.0, "trigger consumed");
	}
	assert_eq!(scene.world().get::<&Animator>(mesh).unwrap().layer_weight(1), Some(0.25));
}

#[test]
fn script_navigation_queries() {
	use mochi_nav::{NavGeometry, NavMesh, NavSettings, bake};
	use mochi_script::api::{
		mochi_nav_available, mochi_nav_closest_point, mochi_nav_find_path, mochi_nav_path_partial, mochi_nav_path_point,
		mochi_nav_random_point, mochi_nav_raycast,
	};

	let mut floor = NavGeometry::default();
	floor.append(
		[[-8.0, 0.0, -8.0], [8.0, 0.0, -8.0], [8.0, 0.0, 8.0], [-8.0, 0.0, 8.0]],
		[[0, 2, 1], [0, 3, 2]],
	);
	let mut scene = Scene::new();
	let mut physics = PhysicsWorld::new(&BaryonBackend, PhysicsConfig::default()).unwrap();
	let input = Input::new();
	let v = |x: f32, y: f32, z: f32| CVec3 { x, y, z };
	let mut out = v(0.0, 0.0, 0.0);

	{
		let _guard = ContextGuard::with_scene(&mut scene, &mut physics, &input, 0.0);
		assert!(!mochi_nav_available());
		assert_eq!(mochi_nav_find_path(&v(0.0, 0.0, 0.0), &v(1.0, 0.0, 1.0)), 0, "no navmesh, no path");
		assert!(!mochi_nav_closest_point(&v(0.0, 0.0, 0.0), &mut out));
	}

	mochi_nav::set_navmesh(&mut scene, Some(NavMesh::from_data(&bake(&floor, &NavSettings::default()).unwrap()).unwrap()));
	{
		let _guard = ContextGuard::with_scene(&mut scene, &mut physics, &input, 0.0);
		assert!(mochi_nav_available());
		let n = mochi_nav_find_path(&v(-5.0, 0.0, -5.0), &v(5.0, 0.0, 5.0));
		assert_eq!(n, 2, "open floor: straight line");
		assert!(mochi_nav_path_point(1, &mut out));
		assert!((out.x - 5.0).abs() < 0.3 && (out.z - 5.0).abs() < 0.3);
		assert!(!mochi_nav_path_point(2, &mut out));
		assert!(!mochi_nav_path_partial());

		assert!(mochi_nav_closest_point(&v(2.0, 1.0, 2.0), &mut out));
		assert!(out.y.abs() < 0.3);
		assert!(mochi_nav_raycast(&v(0.0, 0.0, 0.0), &v(20.0, 0.0, 0.0), &mut out), "the floor ends at x = 8");
		assert!(out.x < 8.5);
		assert!(mochi_nav_random_point(3, &mut out));
		assert!(out.x.abs() <= 8.0 && out.z.abs() <= 8.0);
	}
}

#[test]
fn script_nav_agent_moves_to_target() {
	use mochi_nav::{NavGeometry, NavMesh, NavSettings, bake};
	use mochi_nav::NavAgent;
	use mochi_script::api::{
		mochi_has_nav_agent, mochi_nav_agent_arrived, mochi_nav_agent_is_moving, mochi_nav_agent_move_to, mochi_nav_agent_set_speed,
		mochi_nav_agent_stop, mochi_nav_agent_unreachable, mochi_nav_agent_velocity,
	};

	let mut floor = NavGeometry::default();
	floor.append(
		[[-8.0, 0.0, -8.0], [8.0, 0.0, -8.0], [8.0, 0.0, 8.0], [-8.0, 0.0, 8.0]],
		[[0, 2, 1], [0, 3, 2]],
	);
	let mut scene = Scene::new();
	mochi_nav::set_navmesh(&mut scene, Some(NavMesh::from_data(&bake(&floor, &NavSettings::default()).unwrap()).unwrap()));
	let mut physics = PhysicsWorld::new(&BaryonBackend, PhysicsConfig::default()).unwrap();
	let input = Input::new();
	let agent = scene.world_mut().spawn((LocalTransform::default(), NavAgent::default()));
	let plain = scene.world_mut().spawn((LocalTransform::default(),));
	let (id, plain_id) = (agent.to_bits().get(), plain.to_bits().get());
	let goal = CVec3 { x: 5.0, y: 0.0, z: 0.0 };

	{
		let _guard = ContextGuard::with_scene(&mut scene, &mut physics, &input, 0.0);
		assert!(mochi_has_nav_agent(id) && !mochi_has_nav_agent(plain_id));
		assert!(!mochi_nav_agent_move_to(plain_id, &goal));
		assert!(mochi_nav_agent_move_to(id, &goal));
		assert!(mochi_nav_agent_is_moving(id), "a pending move counts as moving");
		mochi_nav_agent_set_speed(id, 6.0);
	}
	for _ in 0..30 {
		mochi_nav::update_navigation(&mut scene, 1.0 / 60.0, Some(&mut physics));
	}
	{
		let _guard = ContextGuard::with_scene(&mut scene, &mut physics, &input, 0.0);
		let mut vel = CVec3 { x: 0.0, y: 0.0, z: 0.0 };
		assert!(mochi_nav_agent_velocity(id, &mut vel));
		assert!(vel.x > 1.0, "heading towards +x: {vel:?}");
		assert!(!mochi_nav_agent_arrived(id));
	}
	for _ in 0..(5 * 60) {
		mochi_nav::update_navigation(&mut scene, 1.0 / 60.0, Some(&mut physics));
	}
	{
		let _guard = ContextGuard::with_scene(&mut scene, &mut physics, &input, 0.0);
		assert!(mochi_nav_agent_arrived(id) && !mochi_nav_agent_is_moving(id));
		let off_mesh = CVec3 { x: 90.0, y: 0.0, z: 0.0 };
		mochi_nav_agent_move_to(id, &off_mesh);
		assert!(!mochi_nav_agent_arrived(id), "a new move clears arrival");
	}
	mochi_nav::update_navigation(&mut scene, 1.0 / 60.0, Some(&mut physics));
	{
		let _guard = ContextGuard::with_scene(&mut scene, &mut physics, &input, 0.0);
		assert!(mochi_nav_agent_unreachable(id));
		mochi_nav_agent_stop(id);
	}
	let x = scene.world().get::<&LocalTransform>(agent).unwrap().translation.x;
	assert!((x - 5.0).abs() < 0.5, "ended at the goal, x = {x}");
}
