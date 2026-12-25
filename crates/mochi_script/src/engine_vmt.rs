// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use crate::api::*;


// Scripts reach the engine through the `Engine` trait in `mochi.qw` instead of importing symbols from the host:
// a Windows DLL cannot leave imports unresolved, and the host module differs between the CLI, Studio, tests and exports.
// The layout follows QW's VMT: `{ size, align, drop, methods... }`, each method taking the data pointer first; a `&str` or slice is a pointer and a length.
macro_rules! engine_vmt {
	($($method:ident => $func:ident($($arg:ident: $ty:ty),*) $(-> $ret:ty)?;)*) => {
		#[repr(C)]
		pub(crate) struct EngineVmt {
			size: usize,
			align: usize,
			drop: usize,
			$($method: extern "C" fn(*const u8 $(, $ty)*) $(-> $ret)?,)*
		}

		static ENGINE_VMT: EngineVmt = EngineVmt {
			size: 0,
			align: 1,
			drop: 0,
			$($method: {
				extern "C" fn shim(_: *const u8 $(, $arg: $ty)*) $(-> $ret)? {
					$func($($arg),*)
				}
				shim
			},)*
		};

		#[cfg(test)]
		pub(crate) const ENGINE_METHODS: &[&str] = &[$(stringify!($method)),*];
	};
}


/// What `mochi_bind` receives: the `&dyn Engine` fat pointer of `Host` in `mochi.qw`.
#[repr(C)]
pub(crate) struct EngineHost {
	data: *const u8,
	vmt: *const EngineVmt,
}

// SAFETY: both pointers refer to immutable statics.
unsafe impl Sync for EngineHost {}

pub(crate) static ENGINE_HOST: EngineHost = EngineHost {
	data: &ENGINE_VMT as *const EngineVmt as *const u8,
	vmt: &ENGINE_VMT,
};


engine_vmt! {
	get_position => mochi_get_position(entity_id: u64, out_pos: *mut CVec3);
	set_position => mochi_set_position(entity_id: u64, in_pos: *const CVec3);
	rotate => mochi_rotate(entity_id: u64, dx: f32, dy: f32, dz: f32);
	move_relative => mochi_move_relative(entity_id: u64, forward_delta: f32, right_delta: f32, up_delta: f32);
	camera_look => mochi_camera_look(entity_id: u64, pitch_delta: f32, yaw_delta: f32);
	get_scale => mochi_get_scale(entity_id: u64, out_scale: *mut CVec3);
	set_scale => mochi_set_scale(entity_id: u64, in_scale: *const CVec3);
	is_key_down => mochi_is_key_down(keycode: i32) -> bool;
	is_key_just_pressed => mochi_is_key_just_pressed(keycode: i32) -> bool;
	is_mouse_button_down => mochi_is_mouse_button_down(button: i32) -> bool;
	get_mouse_delta => mochi_get_mouse_delta(out_dx: *mut f32, out_dy: *mut f32);
	get_mouse_wheel => mochi_get_mouse_wheel() -> f32;
	get_time => mochi_get_time() -> f32;
	set_msaa => mochi_set_msaa(samples: i32);
	get_msaa => mochi_get_msaa() -> i32;
	set_aa_mode => mochi_set_aa_mode(mode: i32);
	get_aa_mode => mochi_get_aa_mode() -> i32;
	set_frame_generation => mochi_set_frame_generation(enabled: bool);
	is_frame_generation_enabled => mochi_is_frame_generation_enabled() -> bool;
	set_effect_enabled => mochi_set_effect_enabled(effect_ptr: *const u8, effect_len: usize, enabled: bool);
	set_effect_param => mochi_set_effect_param(effect_ptr: *const u8, effect_len: usize, name_ptr: *const u8, name_len: usize, x: f32, y: f32, z: f32, w: f32);
	set_exposure => mochi_set_exposure(exposure: f32);
	set_sky_mode => mochi_set_sky_mode(mode: i32);
	set_ibl_intensity => mochi_set_ibl_intensity(intensity: f32);
	set_sky_rotation => mochi_set_sky_rotation(deg: f32);
	set_sun_angles => mochi_set_sun_angles(elevation_deg: f32, azimuth_deg: f32);
	set_ssao => mochi_set_ssao(enabled: bool, radius: f32, intensity: f32);
	set_fog => mochi_set_fog(enabled: bool, density: f32, height_falloff: f32, base_height: f32);
	set_fog_color => mochi_set_fog_color(r: f32, g: f32, b: f32);
	set_volumetric_fog => mochi_set_volumetric_fog(enabled: bool, distance: f32, anisotropy: f32, light_scattering: f32);
	set_auto_exposure => mochi_set_auto_exposure(enabled: bool, min_ev: f32, max_ev: f32);
	spawn_prefab => mochi_spawn_prefab(path_ptr: *const u8, path_len: usize, px: f32, py: f32, pz: f32, rx: f32, ry: f32, rz: f32, rw: f32);
	load_scene => mochi_load_scene(path_ptr: *const u8, path_len: usize);
	has_spot_light => mochi_has_spot_light(entity_id: u64) -> bool;
	get_spot_light_intensity => mochi_get_spot_light_intensity(entity_id: u64) -> f32;
	set_spot_light_intensity => mochi_set_spot_light_intensity(entity_id: u64, intensity: f32);
	get_spot_light_radius => mochi_get_spot_light_radius(entity_id: u64) -> f32;
	set_spot_light_radius => mochi_set_spot_light_radius(entity_id: u64, radius: f32);
	get_spot_light_cone => mochi_get_spot_light_cone(entity_id: u64, out_inner_deg: *mut f32, out_outer_deg: *mut f32);
	set_spot_light_cone => mochi_set_spot_light_cone(entity_id: u64, inner_deg: f32, outer_deg: f32);
	has_point_light => mochi_has_point_light(entity_id: u64) -> bool;
	get_point_light_intensity => mochi_get_point_light_intensity(entity_id: u64) -> f32;
	set_point_light_intensity => mochi_set_point_light_intensity(entity_id: u64, intensity: f32);
	get_point_light_radius => mochi_get_point_light_radius(entity_id: u64) -> f32;
	set_point_light_radius => mochi_set_point_light_radius(entity_id: u64, radius: f32);
	set_point_light_color => mochi_set_point_light_color(entity_id: u64, r: f32, g: f32, b: f32);
	has_particle_emitter => mochi_has_particle_emitter(entity_id: u64) -> bool;
	particle_play => mochi_particle_play(entity_id: u64);
	particle_stop => mochi_particle_stop(entity_id: u64, clear: bool);
	particle_restart => mochi_particle_restart(entity_id: u64);
	particle_burst => mochi_particle_burst(entity_id: u64, count: u32);
	particle_is_playing => mochi_particle_is_playing(entity_id: u64) -> bool;
	particle_count => mochi_particle_count(entity_id: u64) -> u32;
	particle_set_rate => mochi_particle_set_rate(entity_id: u64, rate: f32);
	particle_set_start_color => mochi_particle_set_start_color(entity_id: u64, r: f32, g: f32, b: f32, a: f32);
	particle_set_end_color => mochi_particle_set_end_color(entity_id: u64, r: f32, g: f32, b: f32, a: f32);
	particle_set_intensity => mochi_particle_set_intensity(entity_id: u64, intensity: f32);
	find_entity_by_name => mochi_find_entity_by_name(name_ptr: *const u8, name_len: usize) -> u64;
	set_visible => mochi_set_visible(entity_id: u64, visible: bool);
	play_sound => mochi_play_sound(path_ptr: *const u8, path_len: usize, volume: f32);
	play_sound_3d => mochi_play_sound_3d(path_ptr: *const u8, path_len: usize, pos: *const CVec3, volume: f32);
	play_sound_bus => mochi_play_sound_bus(path_ptr: *const u8, path_len: usize, bus_ptr: *const u8, bus_len: usize, volume: f32);
	play_music => mochi_play_music(path_ptr: *const u8, path_len: usize, bus_ptr: *const u8, bus_len: usize, volume: f32, looping: bool);
	stop_music => mochi_stop_music();
	anim_set_float => mochi_anim_set_float(entity_id: u64, name_ptr: *const u8, name_len: usize, value: f32) -> bool;
	anim_set_int => mochi_anim_set_int(entity_id: u64, name_ptr: *const u8, name_len: usize, value: i32) -> bool;
	anim_set_bool => mochi_anim_set_bool(entity_id: u64, name_ptr: *const u8, name_len: usize, value: bool) -> bool;
	anim_trigger => mochi_anim_trigger(entity_id: u64, name_ptr: *const u8, name_len: usize) -> bool;
	anim_get_param => mochi_anim_get_param(entity_id: u64, name_ptr: *const u8, name_len: usize, fallback: f32) -> f32;
	anim_in_state => mochi_anim_in_state(entity_id: u64, layer: u32, state_ptr: *const u8, state_len: usize) -> bool;
	anim_is_transitioning => mochi_anim_is_transitioning(entity_id: u64, layer: u32) -> bool;
	anim_set_layer_weight => mochi_anim_set_layer_weight(entity_id: u64, layer: u32, weight: f32) -> bool;
	anim_layer_index => mochi_anim_layer_index(entity_id: u64, name_ptr: *const u8, name_len: usize) -> i32;
	nav_available => mochi_nav_available() -> bool;
	nav_find_path => mochi_nav_find_path(from: *const CVec3, to: *const CVec3) -> u32;
	nav_path_point => mochi_nav_path_point(index: u32, out: *mut CVec3) -> bool;
	nav_path_partial => mochi_nav_path_partial() -> bool;
	nav_closest_point => mochi_nav_closest_point(pos: *const CVec3, out: *mut CVec3) -> bool;
	nav_raycast => mochi_nav_raycast(from: *const CVec3, to: *const CVec3, out_hit: *mut CVec3) -> bool;
	nav_random_point => mochi_nav_random_point(seed: u32, out: *mut CVec3) -> bool;
	has_nav_agent => mochi_has_nav_agent(entity_id: u64) -> bool;
	nav_agent_move_to => mochi_nav_agent_move_to(entity_id: u64, target: *const CVec3) -> bool;
	nav_agent_stop => mochi_nav_agent_stop(entity_id: u64);
	nav_agent_is_moving => mochi_nav_agent_is_moving(entity_id: u64) -> bool;
	nav_agent_arrived => mochi_nav_agent_arrived(entity_id: u64) -> bool;
	nav_agent_unreachable => mochi_nav_agent_unreachable(entity_id: u64) -> bool;
	nav_agent_velocity => mochi_nav_agent_velocity(entity_id: u64, out: *mut CVec3) -> bool;
	nav_agent_set_speed => mochi_nav_agent_set_speed(entity_id: u64, max_speed: f32);
	nav_agent_on_link => mochi_nav_agent_on_link(entity_id: u64) -> bool;
	nav_invalidate_area => mochi_nav_invalidate_area(min: *const CVec3, max: *const CVec3) -> bool;
	tween => mochi_tween(entity_id: u64, prop_ptr: *const u8, prop_len: usize, x: f32, y: f32, z: f32, w: f32, duration: f32, ease_ptr: *const u8, ease_len: usize, delay: f32, loops: u32, flags: u32, after: u64) -> u64;
	tween_kill => mochi_tween_kill(id: u64);
	tween_kill_entity => mochi_tween_kill_entity(entity_id: u64);
	tween_is_running => mochi_tween_is_running(id: u64) -> bool;
	tween_set_paused => mochi_tween_set_paused(id: u64, paused: bool);
	has_audio_source => mochi_has_audio_source(entity_id: u64) -> bool;
	audio_play => mochi_audio_play(entity_id: u64);
	audio_stop => mochi_audio_stop(entity_id: u64);
	audio_pause => mochi_audio_pause(entity_id: u64);
	audio_resume => mochi_audio_resume(entity_id: u64);
	audio_is_playing => mochi_audio_is_playing(entity_id: u64) -> bool;
	audio_set_volume => mochi_audio_set_volume(entity_id: u64, volume: f32);
	audio_set_pitch => mochi_audio_set_pitch(entity_id: u64, pitch: f32);
	audio_set_looping => mochi_audio_set_looping(entity_id: u64, looping: bool);
	audio_set_clip => mochi_audio_set_clip(entity_id: u64, path_ptr: *const u8, path_len: usize);
	bus_set_volume_db => mochi_bus_set_volume_db(bus_ptr: *const u8, bus_len: usize, volume_db: f32);
	bus_get_volume_db => mochi_bus_get_volume_db(bus_ptr: *const u8, bus_len: usize, fallback: f32) -> f32;
	bus_set_mute => mochi_bus_set_mute(bus_ptr: *const u8, bus_len: usize, mute: bool);
	bus_set_solo => mochi_bus_set_solo(bus_ptr: *const u8, bus_len: usize, solo: bool);
	bus_set_effect_param => mochi_bus_set_effect_param(bus_ptr: *const u8, bus_len: usize, index: u32, param_ptr: *const u8, param_len: usize, value: f32);
	bus_set_effect_enabled => mochi_bus_set_effect_enabled(bus_ptr: *const u8, bus_len: usize, index: u32, enabled: bool);
	set_cursor_captured => mochi_set_cursor_captured(captured: bool);
	is_cursor_captured => mochi_is_cursor_captured() -> bool;
	toggle_cursor_capture => mochi_toggle_cursor_capture();
	quit => mochi_quit();
	is_key_just_released => mochi_is_key_just_released(keycode: i32) -> bool;
	is_mouse_button_just_pressed => mochi_is_mouse_button_just_pressed(button: i32) -> bool;
	is_mouse_button_just_released => mochi_is_mouse_button_just_released(button: i32) -> bool;
	get_forward => mochi_get_forward(entity_id: u64, out_dir: *mut CVec3);
	get_right => mochi_get_right(entity_id: u64, out_dir: *mut CVec3);
	get_up => mochi_get_up(entity_id: u64, out_dir: *mut CVec3);
	get_camera_fov => mochi_get_camera_fov(entity_id: u64) -> f32;
	set_camera_fov => mochi_set_camera_fov(entity_id: u64, fov_deg: f32);
	set_view_update => mochi_set_view_update(entity_id: u64, update: i32);
	redraw_view => mochi_redraw_view(entity_id: u64);
	set_time_scale => mochi_set_time_scale(scale: f32);
	get_time_scale => mochi_get_time_scale() -> f32;
	trigger_hitstop => mochi_trigger_hitstop(seconds: f32);
	is_hitstop_active => mochi_is_hitstop_active() -> bool;
	raycast => mochi_raycast(origin: *const CVec3, direction: *const CVec3, max_distance: f32, mask: u32, out_hit: *mut CRaycastHit) -> bool;
	raycast_ignore => mochi_raycast_ignore(origin: *const CVec3, direction: *const CVec3, max_distance: f32, mask: u32, ignore_entity_id: u64, out_hit: *mut CRaycastHit) -> bool;
	sweep_sphere => mochi_sweep_sphere(origin: *const CVec3, radius: f32, direction: *const CVec3, max_distance: f32, mask: u32, ignore_entity_id: u64, out_hit: *mut CRaycastHit) -> bool;
	sweep_capsule => mochi_sweep_capsule(origin: *const CVec3, radius: f32, height: f32, direction: *const CVec3, max_distance: f32, mask: u32, ignore_entity_id: u64, out_hit: *mut CRaycastHit) -> bool;
	overlap_sphere => mochi_overlap_sphere(center: *const CVec3, radius: f32, mask: u32, out_entities: *mut u64, max_count: usize) -> usize;
	apply_impulse => mochi_apply_impulse(entity_id: u64, impulse: *const CVec3);
	apply_force => mochi_apply_force(entity_id: u64, force: *const CVec3);
	set_velocity => mochi_set_velocity(entity_id: u64, linear: *const CVec3);
	get_velocity => mochi_get_velocity(entity_id: u64, out_linear: *mut CVec3);
	set_body_position => mochi_set_body_position(entity_id: u64, in_pos: *const CVec3);
	clone_entity => mochi_clone_entity(source_entity_id: u64, in_pos: *const CVec3) -> u64;
	despawn_entity => mochi_despawn_entity(entity_id: u64) -> bool;
	set_tag => mochi_set_tag(entity_id: u64, tag_ptr: *const u8, tag_len: usize);
	has_tag => mochi_has_tag(entity_id: u64, tag_ptr: *const u8, tag_len: usize) -> bool;
	set_f32 => mochi_set_f32(entity_id: u64, key_ptr: *const u8, key_len: usize, value: f32);
	get_f32 => mochi_get_f32(entity_id: u64, key_ptr: *const u8, key_len: usize, default_val: f32) -> f32;
	has_f32 => mochi_has_f32(entity_id: u64, key_ptr: *const u8, key_len: usize) -> bool;
	hud_screen_width => mochi_hud_screen_width() -> f32;
	hud_screen_height => mochi_hud_screen_height() -> f32;
	hud_rect => mochi_hud_rect(x: f32, y: f32, w: f32, h: f32, r: f32, g: f32, b: f32, a: f32);
	hud_rect_outline => mochi_hud_rect_outline(x: f32, y: f32, w: f32, h: f32, thickness: f32, r: f32, g: f32, b: f32, a: f32);
	hud_text => mochi_hud_text(x: f32, y: f32, scale: f32, r: f32, g: f32, b: f32, a: f32, text_ptr: *const u8, text_len: usize);
	hud_text_shadow => mochi_hud_text_shadow(x: f32, y: f32, scale: f32, r: f32, g: f32, b: f32, a: f32, text_ptr: *const u8, text_len: usize);
	hud_int => mochi_hud_int(x: f32, y: f32, scale: f32, r: f32, g: f32, b: f32, a: f32, val: i32);
	hud_label_int => mochi_hud_label_int(x: f32, y: f32, scale: f32, r: f32, g: f32, b: f32, a: f32, label_ptr: *const u8, label_len: usize, val: i32);
	play_anim => mochi_play_anim(entity_id: u64, clip_ptr: *const u8, clip_len: usize, looping: bool, speed: f32) -> bool;
	anim_cross_fade => mochi_anim_cross_fade(entity_id: u64, clip_ptr: *const u8, clip_len: usize, duration: f32, looping: bool, speed: f32) -> bool;
	anim_add_event => mochi_anim_add_event(entity_id: u64, clip_ptr: *const u8, clip_len: usize, time: f32, name_ptr: *const u8, name_len: usize) -> bool;
	anim_event_fired => mochi_anim_event_fired(entity_id: u64, name_ptr: *const u8, name_len: usize) -> bool;
	anim_clear_events => mochi_anim_clear_events(entity_id: u64);
	anim_is_blending => mochi_anim_is_blending(entity_id: u64) -> bool;
	ik_set_look_at => mochi_ik_set_look_at(entity_id: u64, bone_idx: u32, tx: f32, ty: f32, tz: f32, max_angle_deg: f32, weight: f32) -> bool;
	ik_set_two_bone => mochi_ik_set_two_bone(entity_id: u64, root: u32, mid: u32, end: u32, tx: f32, ty: f32, tz: f32, px: f32, py: f32, pz: f32, weight: f32) -> bool;
	ik_clear => mochi_ik_clear(entity_id: u64) -> bool;
	has_character_controller => mochi_has_character_controller(entity_id: u64) -> bool;
	cc_move => mochi_cc_move(entity_id: u64, dx: f32, dy: f32, dz: f32) -> bool;
	cc_drop_down => mochi_cc_drop_down(entity_id: u64);
	cc_set_height => mochi_cc_set_height(entity_id: u64, height: f32) -> bool;
	cc_is_grounded => mochi_cc_is_grounded(entity_id: u64) -> bool;
	cc_get_ground_normal => mochi_cc_get_ground_normal(entity_id: u64, out_normal: *mut CVec3) -> bool;
	look_at_xz => mochi_look_at_xz(entity_id: u64, target: *const CVec3);
	get_property => mochi_get_property(entity_id: u64, name_ptr: *const u8, name_len: usize, out: *mut [f32; 4]) -> bool;
	set_property => mochi_set_property(entity_id: u64, name_ptr: *const u8, name_len: usize, value: *const [f32; 4]) -> bool;
	set_shared => mochi_set_shared(entity_id: u64, name_ptr: *const u8, name_len: usize, value: *const [f32; 4]) -> bool;
	get_world_position => mochi_get_world_position(entity_id: u64, out_pos: *mut CVec3) -> bool;
	look_at => mochi_look_at(entity_id: u64, target: *const CVec3);
	set_active => mochi_set_active(entity_id: u64, active: bool);
	is_active => mochi_is_active(entity_id: u64) -> bool;
	get_parent => mochi_get_parent(entity_id: u64) -> u64;
	set_parent => mochi_set_parent(entity_id: u64, parent_id: u64) -> bool;
	get_child => mochi_get_child(entity_id: u64, index: u32) -> u64;
	entity_exists => mochi_entity_exists(entity_id: u64) -> bool;
	set_ambient_light => mochi_set_ambient_light(r: f32, g: f32, b: f32);
	log => mochi_script_log(level: u32, text_ptr: *const u8, text_len: usize);
	random => mochi_random() -> f32;
	action_strength => mochi_action_strength(name_ptr: *const u8, name_len: usize) -> f32;
	is_action_down => mochi_is_action_down(name_ptr: *const u8, name_len: usize) -> bool;
	is_action_just_pressed => mochi_is_action_just_pressed(name_ptr: *const u8, name_len: usize) -> bool;
	is_action_just_released => mochi_is_action_just_released(name_ptr: *const u8, name_len: usize) -> bool;
	bind_action => mochi_bind_action(name_ptr: *const u8, name_len: usize, binding_ptr: *const u8, binding_len: usize) -> bool;
	clear_action => mochi_clear_action(name_ptr: *const u8, name_len: usize);
	set_global_illumination => mochi_set_global_illumination(mode: i32, intensity: f32, radius: f32);
	hud_write => mochi_hud_write(font_ptr: *const u8, font_len: usize, x: f32, y: f32, size: f32, align: f32, shadow: bool, r: f32, g: f32, b: f32, a: f32, text_ptr: *const u8, text_len: usize);
	hud_text_size => mochi_hud_text_size(font_ptr: *const u8, font_len: usize, size: f32, text_ptr: *const u8, text_len: usize, out_width: *mut f32, out_height: *mut f32);
	hud_image => mochi_hud_image(path_ptr: *const u8, path_len: usize, x: f32, y: f32, w: f32, h: f32, r: f32, g: f32, b: f32, a: f32);
	sprite_set_texture => mochi_sprite_set_texture(entity_id: u64, path_ptr: *const u8, path_len: usize);
	sprite_set_flip => mochi_sprite_set_flip(entity_id: u64, x: bool, y: bool);
	sprite_set_order => mochi_sprite_set_order(entity_id: u64, layer: i32, order: i32);
	get_mouse_position => mochi_get_mouse_position(out_x: *mut f32, out_y: *mut f32);
	screen_ray => mochi_screen_ray(x: f32, y: f32, out_origin: *mut CVec3, out_direction: *mut CVec3) -> bool;
	sprite_play => mochi_sprite_play(entity_id: u64, clip_ptr: *const u8, clip_len: usize, restart: bool);
	sprite_set_speed => mochi_sprite_set_speed(entity_id: u64, speed: f32);
	sprite_finished => mochi_sprite_finished(entity_id: u64) -> bool;
	sprite_frame => mochi_sprite_frame(entity_id: u64) -> i32;
	sprite_event_fired => mochi_sprite_event_fired(entity_id: u64, name_ptr: *const u8, name_len: usize) -> bool;
	sprite_point => mochi_sprite_point(entity_id: u64, name_ptr: *const u8, name_len: usize, out_pos: *mut CVec3) -> bool;
	tilemap_size => mochi_tilemap_size(entity_id: u64, out_columns: *mut i32, out_rows: *mut i32);
	tile_at => mochi_tile_at(entity_id: u64, x: i32, y: i32) -> i32;
	set_tile => mochi_set_tile(entity_id: u64, x: i32, y: i32, tile: i32) -> bool;
	tile_has_tag => mochi_tile_has_tag(entity_id: u64, x: i32, y: i32, tag_ptr: *const u8, tag_len: usize) -> bool;
	cell_at => mochi_cell_at(entity_id: u64, point: *const CVec3, out_x: *mut i32, out_y: *mut i32) -> bool;
	cell_center => mochi_cell_center(entity_id: u64, x: i32, y: i32, out_pos: *mut CVec3) -> bool;
	timeline_play => mochi_timeline_play(entity_id: u64, path_ptr: *const u8, path_len: usize);
	timeline_pause => mochi_timeline_pause(entity_id: u64, paused: bool);
	timeline_seek => mochi_timeline_seek(entity_id: u64, time: f32);
	timeline_set_speed => mochi_timeline_set_speed(entity_id: u64, speed: f32);
	timeline_time => mochi_timeline_time(entity_id: u64) -> f32;
	timeline_finished => mochi_timeline_finished(entity_id: u64) -> bool;
	timeline_event_fired => mochi_timeline_event_fired(entity_id: u64, name_ptr: *const u8, name_len: usize) -> bool;
}


#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn vmt_matches_the_trait_in_mochi_qw() {
		let src = include_str!("mochi.qw");
		let body = src
			.split("trait Engine {")
			.nth(1)
			.and_then(|s| s.split('}').next())
			.expect("trait Engine in mochi.qw");
		let methods: Vec<&str> = body
			.lines()
			.filter_map(|l| l.trim().strip_prefix("fun "))
			.map(|l| l.split('(').next().unwrap())
			.collect();
		assert_eq!(methods, ENGINE_METHODS);
		assert_eq!(size_of::<EngineVmt>(), (3 + ENGINE_METHODS.len()) * size_of::<usize>());
	}
}
