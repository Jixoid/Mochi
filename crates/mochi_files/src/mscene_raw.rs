// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::collections::HashMap;
use std::fs;
use std::path::{Component as PathComponent, Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::mscene::{
	AudioAttenuation, AudioListenerDesc, AudioSourceDesc, BodyType, NavAgentDesc, NavLinkDesc, NavObstacleShape, CharacterControllerDesc, ColliderShape, Component, CustomPostProcessStageDesc, EntityRecord, FogSettings, JointKind,
	MSceneWriter, ParticleBlendMode, ParticleEmitterDesc, ParticleSimulationSpace, PostProcessSettings, SceneSettings, SkyMode, SkySettings,
	Tonemapper, Transform,
};


fn default_true() -> bool {
	true
}

fn default_false() -> bool {
	false
}

fn default_fov() -> f32 {
	60.0
}

fn default_near() -> f32 {
	0.1
}

fn default_far() -> f32 {
	1000.0
}

fn default_clear_color() -> [f32; 4] {
	[0.04, 0.05, 0.08, 1.0]
}

fn default_mass() -> f32 {
	1.0
}

fn default_linear_damping() -> f32 {
	0.05
}

fn default_angular_damping() -> f32 {
	0.1
}

fn default_one() -> f32 {
	1.0
}

fn default_friction() -> f32 {
	0.4
}

fn default_translation() -> [f32; 3] {
	[0.0, 0.0, 0.0]
}

fn default_rotation() -> [f32; 4] {
	[0.0, 0.0, 0.0, 1.0]
}

fn default_scale() -> [f32; 3] {
	[1.0, 1.0, 1.0]
}

fn default_gravity() -> [f32; 3] {
	[0.0, -9.81, 0.0]
}

fn default_ambient() -> [f32; 4] {
	[0.03, 0.03, 0.03, 1.0]
}

fn default_cc_height() -> f32 {
	CharacterControllerDesc::default().height
}

fn default_cc_radius() -> f32 {
	CharacterControllerDesc::default().radius
}

fn default_cc_max_slope() -> f32 {
	CharacterControllerDesc::default().max_slope_deg
}

fn default_cc_step_height() -> f32 {
	CharacterControllerDesc::default().step_height
}

fn default_cc_skin_width() -> f32 {
	CharacterControllerDesc::default().skin_width
}

fn d_agent() -> NavAgentDesc {
	NavAgentDesc::default()
}
fn default_agent_radius() -> f32 {
	d_agent().radius
}
fn default_agent_height() -> f32 {
	d_agent().height
}
fn default_agent_speed() -> f32 {
	d_agent().max_speed
}
fn default_agent_accel() -> f32 {
	d_agent().max_acceleration
}
fn default_agent_separation() -> f32 {
	d_agent().separation_weight
}
fn default_agent_quality() -> u8 {
	d_agent().avoidance_quality
}
fn default_agent_stopping() -> f32 {
	d_agent().stopping_distance
}

fn default_link_end() -> [f32; 3] {
	NavLinkDesc::default().end
}
fn default_link_radius() -> f32 {
	NavLinkDesc::default().radius
}

fn default_audio_bus() -> String {
	AudioSourceDesc::default().bus
}

fn default_audio_min_distance() -> f32 {
	AudioSourceDesc::default().min_distance
}

fn default_audio_max_distance() -> f32 {
	AudioSourceDesc::default().max_distance
}

fn default_particle_duration() -> f32 {
	ParticleEmitterDesc::default().duration
}

fn default_particle_max() -> u32 {
	ParticleEmitterDesc::default().max_particles
}

fn default_particle_rate() -> f32 {
	ParticleEmitterDesc::default().spawn_rate
}

fn default_particle_range() -> [f32; 2] {
	ParticleEmitterDesc::default().lifetime
}

fn default_particle_spread() -> f32 {
	ParticleEmitterDesc::default().spread_angle_deg
}

fn default_particle_start_size() -> f32 {
	ParticleEmitterDesc::default().start_size
}

fn default_particle_end_size() -> f32 {
	ParticleEmitterDesc::default().end_size
}

fn default_particle_start_color() -> [f32; 4] {
	ParticleEmitterDesc::default().start_color
}

fn default_particle_end_color() -> [f32; 4] {
	ParticleEmitterDesc::default().end_color
}

fn default_particle_soft_fade() -> f32 {
	ParticleEmitterDesc::default().soft_fade_distance
}


#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct RawTransform {
	#[serde(default = "default_translation")]
	pub translation: [f32; 3],
	#[serde(default = "default_rotation")]
	pub rotation: [f32; 4],
	#[serde(default = "default_scale")]
	pub scale: [f32; 3],
}

impl Default for RawTransform {
	fn default() -> Self {
		Self {
			translation: default_translation(),
			rotation: default_rotation(),
			scale: default_scale(),
		}
	}
}

impl From<&RawTransform> for Transform {
	fn from(t: &RawTransform) -> Self {
		Self {
			translation: t.translation,
			rotation: t.rotation,
			scale: t.scale,
		}
	}
}

fn default_half() -> f32 {
	0.5
}

fn default_bloom_intensity() -> f32 {
	0.04
}

fn default_ssao_bias() -> f32 {
	0.025
}

fn default_ssao_intensity() -> f32 {
	1.2
}

fn default_auto_exposure_min_ev() -> f32 {
	PostProcessSettings::default().auto_exposure_min_ev
}

fn default_auto_exposure_max_ev() -> f32 {
	PostProcessSettings::default().auto_exposure_max_ev
}

fn default_auto_exposure_speed_up() -> f32 {
	PostProcessSettings::default().auto_exposure_speed_up
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct RawPostProcessSettings {
	#[serde(default)]
	pub tonemapper: Tonemapper,
	#[serde(default = "default_one")]
	pub exposure: f32,
	#[serde(default = "default_true")]
	pub bloom_enabled: bool,
	#[serde(default = "default_one")]
	pub bloom_threshold: f32,
	#[serde(default = "default_half")]
	pub bloom_soft_knee: f32,
	#[serde(default = "default_bloom_intensity")]
	pub bloom_intensity: f32,
	#[serde(default = "default_one")]
	pub bloom_radius: f32,
	#[serde(default = "default_one")]
	pub contrast: f32,
	#[serde(default = "default_one")]
	pub saturation: f32,
	#[serde(default)]
	pub temperature: f32,
	#[serde(default)]
	pub tint: f32,
	#[serde(default)]
	pub vignette_intensity: f32,
	#[serde(default = "default_half")]
	pub vignette_smoothness: f32,
	#[serde(default = "default_true")]
	pub ssao_enabled: bool,
	#[serde(default = "default_half")]
	pub ssao_radius: f32,
	#[serde(default = "default_ssao_bias")]
	pub ssao_bias: f32,
	#[serde(default = "default_ssao_intensity")]
	pub ssao_intensity: f32,
	#[serde(default)]
	pub auto_exposure_enabled: bool,
	#[serde(default = "default_auto_exposure_min_ev")]
	pub auto_exposure_min_ev: f32,
	#[serde(default = "default_auto_exposure_max_ev")]
	pub auto_exposure_max_ev: f32,
	#[serde(default = "default_auto_exposure_speed_up")]
	pub auto_exposure_speed_up: f32,
	#[serde(default = "default_one")]
	pub auto_exposure_speed_down: f32,
	#[serde(default = "default_false")]
	pub motion_blur_enabled: bool,
	#[serde(default = "default_half")]
	pub motion_blur_intensity: f32,
	#[serde(default = "default_false")]
	pub dof_enabled: bool,
	#[serde(default = "default_dof_focus")]
	pub dof_focus_distance: f32,
	#[serde(default = "default_dof_aperture")]
	pub dof_aperture: f32,
	#[serde(default = "default_dof_max_blur")]
	pub dof_max_blur: f32,
	#[serde(default)]
	pub custom_stages: Vec<CustomPostProcessStageDesc>,
}

fn default_dof_focus() -> f32 {
	10.0
}

fn default_dof_aperture() -> f32 {
	0.15
}

fn default_dof_max_blur() -> f32 {
	8.0
}

impl Default for RawPostProcessSettings {
	fn default() -> Self {
		let d = PostProcessSettings::default();
		Self {
			tonemapper: d.tonemapper,
			exposure: d.exposure,
			bloom_enabled: d.bloom_enabled,
			bloom_threshold: d.bloom_threshold,
			bloom_soft_knee: d.bloom_soft_knee,
			bloom_intensity: d.bloom_intensity,
			bloom_radius: d.bloom_radius,
			contrast: d.contrast,
			saturation: d.saturation,
			temperature: d.temperature,
			tint: d.tint,
			vignette_intensity: d.vignette_intensity,
			vignette_smoothness: d.vignette_smoothness,
			ssao_enabled: d.ssao_enabled,
			ssao_radius: d.ssao_radius,
			ssao_bias: d.ssao_bias,
			ssao_intensity: d.ssao_intensity,
			auto_exposure_enabled: d.auto_exposure_enabled,
			auto_exposure_min_ev: d.auto_exposure_min_ev,
			auto_exposure_max_ev: d.auto_exposure_max_ev,
			auto_exposure_speed_up: d.auto_exposure_speed_up,
			auto_exposure_speed_down: d.auto_exposure_speed_down,
			motion_blur_enabled: d.motion_blur_enabled,
			motion_blur_intensity: d.motion_blur_intensity,
			dof_enabled: d.dof_enabled,
			dof_focus_distance: d.dof_focus_distance,
			dof_aperture: d.dof_aperture,
			dof_max_blur: d.dof_max_blur,
			custom_stages: d.custom_stages,
		}
	}
}

impl From<&RawPostProcessSettings> for PostProcessSettings {
	fn from(p: &RawPostProcessSettings) -> Self {
		Self {
			tonemapper: p.tonemapper,
			exposure: p.exposure,
			bloom_enabled: p.bloom_enabled,
			bloom_threshold: p.bloom_threshold,
			bloom_soft_knee: p.bloom_soft_knee,
			bloom_intensity: p.bloom_intensity,
			bloom_radius: p.bloom_radius,
			contrast: p.contrast,
			saturation: p.saturation,
			temperature: p.temperature,
			tint: p.tint,
			vignette_intensity: p.vignette_intensity,
			vignette_smoothness: p.vignette_smoothness,
			ssao_enabled: p.ssao_enabled,
			ssao_radius: p.ssao_radius,
			ssao_bias: p.ssao_bias,
			ssao_intensity: p.ssao_intensity,
			auto_exposure_enabled: p.auto_exposure_enabled,
			auto_exposure_min_ev: p.auto_exposure_min_ev,
			auto_exposure_max_ev: p.auto_exposure_max_ev,
			auto_exposure_speed_up: p.auto_exposure_speed_up,
			auto_exposure_speed_down: p.auto_exposure_speed_down,
			motion_blur_enabled: p.motion_blur_enabled,
			motion_blur_intensity: p.motion_blur_intensity,
			dof_enabled: p.dof_enabled,
			dof_focus_distance: p.dof_focus_distance,
			dof_aperture: p.dof_aperture,
			dof_max_blur: p.dof_max_blur,
			custom_stages: p.custom_stages.clone(),
		}
	}
}

fn default_sun_elevation() -> f32 {
	35.0
}

fn default_sun_azimuth() -> f32 {
	135.0
}

fn default_sun_intensity() -> f32 {
	20.0
}

fn default_sun_size() -> f32 {
	1.5
}

fn default_ground_color() -> [f32; 3] {
	[0.15, 0.14, 0.13]
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct RawSkySettings {
	#[serde(default)]
	pub mode: SkyMode,
	#[serde(default)]
	pub hdri_path: String,
	#[serde(default = "default_one")]
	pub ibl_intensity: f32,
	#[serde(default = "default_one")]
	pub sky_intensity: f32,
	#[serde(default)]
	pub rotation_deg: f32,
	#[serde(default = "default_true")]
	pub sync_with_directional_light: bool,
	#[serde(default = "default_sun_elevation")]
	pub sun_elevation_deg: f32,
	#[serde(default = "default_sun_azimuth")]
	pub sun_azimuth_deg: f32,
	#[serde(default = "default_sun_intensity")]
	pub sun_intensity: f32,
	#[serde(default = "default_sun_size")]
	pub sun_size_deg: f32,
	#[serde(default = "default_one")]
	pub rayleigh_scale: f32,
	#[serde(default = "default_one")]
	pub mie_scale: f32,
	#[serde(default = "default_ground_color")]
	pub ground_color: [f32; 3],
}

impl Default for RawSkySettings {
	fn default() -> Self {
		let d = SkySettings::default();
		Self {
			mode: d.mode,
			hdri_path: d.hdri_path,
			ibl_intensity: d.ibl_intensity,
			sky_intensity: d.sky_intensity,
			rotation_deg: d.rotation_deg,
			sync_with_directional_light: d.sync_with_directional_light,
			sun_elevation_deg: d.sun_elevation_deg,
			sun_azimuth_deg: d.sun_azimuth_deg,
			sun_intensity: d.sun_intensity,
			sun_size_deg: d.sun_size_deg,
			rayleigh_scale: d.rayleigh_scale,
			mie_scale: d.mie_scale,
			ground_color: d.ground_color,
		}
	}
}

impl From<&RawSkySettings> for SkySettings {
	fn from(s: &RawSkySettings) -> Self {
		Self {
			mode: s.mode,
			hdri_path: s.hdri_path.clone(),
			ibl_intensity: s.ibl_intensity,
			sky_intensity: s.sky_intensity,
			rotation_deg: s.rotation_deg,
			sync_with_directional_light: s.sync_with_directional_light,
			sun_elevation_deg: s.sun_elevation_deg,
			sun_azimuth_deg: s.sun_azimuth_deg,
			sun_intensity: s.sun_intensity,
			sun_size_deg: s.sun_size_deg,
			rayleigh_scale: s.rayleigh_scale,
			mie_scale: s.mie_scale,
			ground_color: s.ground_color,
		}
	}
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct RawSceneSettings {
	#[serde(default = "default_gravity")]
	pub gravity: [f32; 3],
	#[serde(default = "default_ambient")]
	pub ambient_color: [f32; 4],
	#[serde(default)]
	pub post_process: RawPostProcessSettings,
	#[serde(default)]
	pub sky: RawSkySettings,
	#[serde(default)]
	pub fog: FogSettings,
	/// `Some(())` (all defaults) or `Some((agent_radius: 0.5, ...))` enables navmesh baking.
	#[serde(default)]
	pub navigation: Option<crate::mnav::NavSettings>,
}

impl Default for RawSceneSettings {
	fn default() -> Self {
		Self {
			gravity: default_gravity(),
			ambient_color: default_ambient(),
			post_process: RawPostProcessSettings::default(),
			sky: RawSkySettings::default(),
			fog: FogSettings::default(),
			navigation: None,
		}
	}
}

impl From<&RawSceneSettings> for SceneSettings {
	fn from(s: &RawSceneSettings) -> Self {
		Self {
			gravity: s.gravity,
			ambient_color: s.ambient_color,
			post_process: PostProcessSettings::from(&s.post_process),
			sky: SkySettings::from(&s.sky),
			fog: s.fog,
			navigation: s.navigation.clone(),
		}
	}
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub enum RawComponent {
	Camera {
		#[serde(default = "default_fov")]
		fov_deg: f32,
		#[serde(default = "default_near")]
		near: f32,
		#[serde(default = "default_far")]
		far: f32,
		#[serde(default = "default_true")]
		is_active: bool,
		#[serde(default = "default_clear_color")]
		clear_color: [f32; 4],
	},
	DirectionalLight {
		color: [f32; 3],
		intensity: f32,
		direction: [f32; 3],
		#[serde(default = "default_true")]
		cast_shadows: bool,
	},
	PointLight {
		color: [f32; 3],
		intensity: f32,
		radius: f32,
		#[serde(default)]
		cast_shadows: bool,
	},
	SpotLight {
		color: [f32; 3],
		intensity: f32,
		radius: f32,
		inner_cone_angle_deg: f32,
		outer_cone_angle_deg: f32,
		#[serde(default = "default_true")]
		cast_shadows: bool,
	},
	Mesh {
		asset: String,
		#[serde(default = "default_true")]
		is_visible: bool,
		#[serde(default = "default_true")]
		cast_shadows: bool,
		#[serde(default)]
		material_override: Option<String>,
	},
	Script {
		path: String,
		#[serde(default = "default_true")]
		is_active: bool,
	},
	RigidBody {
		#[serde(default)]
		body_type: BodyType,
		#[serde(default = "default_mass")]
		mass: f32,
		#[serde(default = "default_linear_damping")]
		linear_damping: f32,
		#[serde(default = "default_angular_damping")]
		angular_damping: f32,
		#[serde(default = "default_one")]
		gravity_scale: f32,
		#[serde(default)]
		use_ccd: bool,
	},
	Collider {
		shape: ColliderShape,
		#[serde(default = "default_friction")]
		friction: f32,
		#[serde(default)]
		restitution: f32,
		#[serde(default)]
		is_trigger: bool,
	},
	Joint {
		target_entity: String,
		#[serde(default)]
		local_anchor_a: [f32; 3],
		#[serde(default)]
		local_anchor_b: [f32; 3],
		kind: JointKind,
	},
	CharacterController {
		#[serde(default = "default_cc_height")]
		height: f32,
		#[serde(default = "default_cc_radius")]
		radius: f32,
		#[serde(default = "default_cc_max_slope")]
		max_slope_deg: f32,
		#[serde(default = "default_cc_step_height")]
		step_height: f32,
		#[serde(default = "default_cc_skin_width")]
		skin_width: f32,
	},
	ParticleEmitter {
		#[serde(default = "default_true")]
		autoplay: bool,
		#[serde(default = "default_true")]
		looping: bool,
		#[serde(default = "default_particle_duration")]
		duration: f32,
		#[serde(default = "default_particle_max")]
		max_particles: u32,
		#[serde(default = "default_particle_rate")]
		spawn_rate: f32,
		#[serde(default)]
		burst_count: u32,
		/// `(min, max)` seconds
		#[serde(default = "default_particle_range")]
		lifetime: [f32; 2],
		/// `(min, max)` units per second
		#[serde(default = "default_particle_range")]
		speed: [f32; 2],
		#[serde(default = "default_particle_spread")]
		spread_angle_deg: f32,
		#[serde(default)]
		emit_radius: f32,
		#[serde(default)]
		gravity_scale: f32,
		#[serde(default)]
		drag: f32,
		#[serde(default = "default_particle_start_size")]
		start_size: f32,
		#[serde(default = "default_particle_end_size")]
		end_size: f32,
		#[serde(default = "default_particle_start_color")]
		start_color: [f32; 4],
		#[serde(default = "default_particle_end_color")]
		end_color: [f32; 4],
		#[serde(default = "default_one")]
		intensity: f32,
		#[serde(default)]
		blend_mode: ParticleBlendMode,
		#[serde(default)]
		simulation_space: ParticleSimulationSpace,
		#[serde(default = "default_particle_soft_fade")]
		soft_fade_distance: f32,
		/// Project-relative texture asset (`.masset.ron`, e.g. `File("smoke.png")`); empty = procedural soft disc
		#[serde(default)]
		texture: String,
		#[serde(default)]
		seed: u32,
	},
	AudioSource {
		/// Project-relative audio file (`.wav`, `.ogg`, `.flac`, `.mp3`)
		#[serde(default)]
		clip: String,
		#[serde(default = "default_audio_bus")]
		bus: String,
		#[serde(default = "default_one")]
		volume: f32,
		#[serde(default = "default_one")]
		pitch: f32,
		#[serde(default)]
		looping: bool,
		#[serde(default = "default_true")]
		autoplay: bool,
		#[serde(default = "default_true")]
		spatial: bool,
		#[serde(default)]
		attenuation: AudioAttenuation,
		#[serde(default = "default_audio_min_distance")]
		min_distance: f32,
		#[serde(default = "default_audio_max_distance")]
		max_distance: f32,
		#[serde(default = "default_one")]
		doppler: f32,
		#[serde(default)]
		stream: bool,
	},
	AudioListener {
		#[serde(default = "default_true")]
		active: bool,
	},
	Animator {
		/// Project-relative animation graph (`.manimgraph.ron`)
		graph: String,
	},
	NavAgent {
		#[serde(default = "default_agent_radius")]
		radius: f32,
		#[serde(default = "default_agent_height")]
		height: f32,
		#[serde(default = "default_agent_speed")]
		max_speed: f32,
		#[serde(default = "default_agent_accel")]
		max_acceleration: f32,
		#[serde(default = "default_agent_separation")]
		separation_weight: f32,
		#[serde(default = "default_agent_quality")]
		avoidance_quality: u8,
		#[serde(default = "default_agent_stopping")]
		stopping_distance: f32,
		#[serde(default = "default_true")]
		face_movement: bool,
	},
	NavObstacle {
		#[serde(default)]
		shape: NavObstacleShape,
	},
	NavLink {
		/// End point in the entity's local space; the start is the entity's position
		#[serde(default = "default_link_end")]
		end: [f32; 3],
		#[serde(default = "default_link_radius")]
		radius: f32,
		#[serde(default = "default_true")]
		bidirectional: bool,
	},
}

impl RawComponent {
	pub fn from_character_controller_desc(d: &CharacterControllerDesc) -> Self {
		Self::CharacterController {
			height: d.height,
			radius: d.radius,
			max_slope_deg: d.max_slope_deg,
			step_height: d.step_height,
			skin_width: d.skin_width,
		}
	}

	pub fn to_character_controller_desc(&self) -> Option<CharacterControllerDesc> {
		let Self::CharacterController {
			height,
			radius,
			max_slope_deg,
			step_height,
			skin_width,
		} = self
		else {
			return None;
		};
		Some(CharacterControllerDesc {
			height: *height,
			radius: *radius,
			max_slope_deg: *max_slope_deg,
			step_height: *step_height,
			skin_width: *skin_width,
		})
	}
}

impl RawComponent {
	pub fn from_audio_source_desc(d: &AudioSourceDesc) -> Self {
		Self::AudioSource {
			clip: d.clip.clone(),
			bus: d.bus.clone(),
			volume: d.volume,
			pitch: d.pitch,
			looping: d.looping,
			autoplay: d.autoplay,
			spatial: d.spatial,
			attenuation: d.attenuation,
			min_distance: d.min_distance,
			max_distance: d.max_distance,
			doppler: d.doppler,
			stream: d.stream,
		}
	}

	/// Audio source settings (`clip` is the raw, un-normalized path).
	pub fn to_audio_source_desc(&self) -> Option<AudioSourceDesc> {
		let Self::AudioSource {
			clip,
			bus,
			volume,
			pitch,
			looping,
			autoplay,
			spatial,
			attenuation,
			min_distance,
			max_distance,
			doppler,
			stream,
		} = self
		else {
			return None;
		};
		Some(AudioSourceDesc {
			clip: clip.clone(),
			bus: bus.clone(),
			volume: *volume,
			pitch: *pitch,
			looping: *looping,
			autoplay: *autoplay,
			spatial: *spatial,
			attenuation: *attenuation,
			min_distance: *min_distance,
			max_distance: *max_distance,
			doppler: *doppler,
			stream: *stream,
		})
	}

	pub fn from_nav_agent_desc(d: &NavAgentDesc) -> Self {
		Self::NavAgent {
			radius: d.radius,
			height: d.height,
			max_speed: d.max_speed,
			max_acceleration: d.max_acceleration,
			separation_weight: d.separation_weight,
			avoidance_quality: d.avoidance_quality,
			stopping_distance: d.stopping_distance,
			face_movement: d.face_movement,
		}
	}

	pub fn to_nav_agent_desc(&self) -> Option<NavAgentDesc> {
		match *self {
			Self::NavAgent {
				radius,
				height,
				max_speed,
				max_acceleration,
				separation_weight,
				avoidance_quality,
				stopping_distance,
				face_movement,
			} => Some(NavAgentDesc {
				radius,
				height,
				max_speed,
				max_acceleration,
				separation_weight,
				avoidance_quality,
				stopping_distance,
				face_movement,
			}),
			_ => None,
		}
	}

	pub fn from_audio_listener_desc(d: &AudioListenerDesc) -> Self {
		Self::AudioListener { active: d.active }
	}

	pub fn to_audio_listener_desc(&self) -> Option<AudioListenerDesc> {
		match self {
			Self::AudioListener { active } => Some(AudioListenerDesc { active: *active }),
			_ => None,
		}
	}
}

impl RawComponent {
	/// Default particle emitter (same values as an empty `ParticleEmitter()` in RON).
	pub fn default_particle_emitter() -> Self {
		Self::from_particle_desc(ParticleEmitterDesc::default())
	}

	/// Builds a `ParticleEmitter` component from emitter settings (`texture` is kept as a raw project path).
	pub fn from_particle_desc(d: ParticleEmitterDesc) -> Self {
		Self::ParticleEmitter {
			autoplay: d.autoplay,
			looping: d.looping,
			duration: d.duration,
			max_particles: d.max_particles,
			spawn_rate: d.spawn_rate,
			burst_count: d.burst_count,
			lifetime: d.lifetime,
			speed: d.speed,
			spread_angle_deg: d.spread_angle_deg,
			emit_radius: d.emit_radius,
			gravity_scale: d.gravity_scale,
			drag: d.drag,
			start_size: d.start_size,
			end_size: d.end_size,
			start_color: d.start_color,
			end_color: d.end_color,
			intensity: d.intensity,
			blend_mode: d.blend_mode,
			simulation_space: d.simulation_space,
			soft_fade_distance: d.soft_fade_distance,
			texture: d.texture,
			seed: d.seed,
		}
	}

	/// Emitter settings of a `ParticleEmitter` component (`texture` is the raw, un-normalized path).
	pub fn to_particle_desc(&self) -> Option<ParticleEmitterDesc> {
		let Self::ParticleEmitter {
			autoplay,
			looping,
			duration,
			max_particles,
			spawn_rate,
			burst_count,
			lifetime,
			speed,
			spread_angle_deg,
			emit_radius,
			gravity_scale,
			drag,
			start_size,
			end_size,
			start_color,
			end_color,
			intensity,
			blend_mode,
			simulation_space,
			soft_fade_distance,
			texture,
			seed,
		} = self
		else {
			return None;
		};
		Some(ParticleEmitterDesc {
			autoplay: *autoplay,
			looping: *looping,
			duration: *duration,
			max_particles: *max_particles,
			spawn_rate: *spawn_rate,
			burst_count: *burst_count,
			lifetime: *lifetime,
			speed: *speed,
			spread_angle_deg: *spread_angle_deg,
			emit_radius: *emit_radius,
			gravity_scale: *gravity_scale,
			drag: *drag,
			start_size: *start_size,
			end_size: *end_size,
			start_color: *start_color,
			end_color: *end_color,
			intensity: *intensity,
			blend_mode: *blend_mode,
			simulation_space: *simulation_space,
			soft_fade_distance: *soft_fade_distance,
			texture: texture.clone(),
			seed: *seed,
		})
	}
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct RawEntity {
	#[serde(default)]
	pub name: String,
	#[serde(default)]
	pub transform: RawTransform,
	#[serde(default)]
	pub components: Vec<RawComponent>,
	#[serde(default)]
	pub children: Vec<RawEntity>,
}

/// İnsan tarafından yazılan `.mscene.ron` sahne tanımı.
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct RawScene {
	pub name: String,
	#[serde(default)]
	pub settings: RawSceneSettings,
	#[serde(default)]
	pub entities: Vec<RawEntity>,
}


#[derive(Debug)]
pub enum RawSceneError {
	PathOutsideProject(String),
	NotFound(String),
	UnknownTargetEntity(String),
	Io(std::io::Error),
	Ron(ron::error::SpannedError),
}

impl std::fmt::Display for RawSceneError {
	fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		match self {
			Self::PathOutsideProject(p) => write!(f, "scene path escapes project directory: '{p}'"),
			Self::NotFound(p) => write!(f, "scene file not found: '{p}'"),
			Self::UnknownTargetEntity(name) => write!(f, "joint references unknown entity: '{name}'"),
			Self::Io(e) => write!(f, "scene IO error: {e}"),
			Self::Ron(e) => write!(f, "invalid .mscene.ron: {e}"),
		}
	}
}

impl std::error::Error for RawSceneError {}

impl From<std::io::Error> for RawSceneError {
	fn from(e: std::io::Error) -> Self {
		Self::Io(e)
	}
}


impl RawScene {
	pub fn compile_file(project_dir: impl AsRef<Path>, ron_path: impl AsRef<Path>) -> Result<Vec<u8>, RawSceneError> {
		let canon_root = canonicalize_project_dir(project_dir.as_ref())?;
		let ron_path = ron_path.as_ref();

		let resolved_ron = if ron_path.is_absolute() {
			let canon = fs::canonicalize(ron_path)?;
			if !canon.starts_with(&canon_root) {
				return Err(RawSceneError::PathOutsideProject(ron_path.display().to_string()));
			}
			canon
		} else {
			resolve_existing_in_project(&canon_root, &canon_root, &ron_path.to_string_lossy())?
		};

		let base_dir = resolved_ron.parent().unwrap_or(&canon_root);
		let ron_src = fs::read_to_string(&resolved_ron)?;
		compile_str_with_root(&canon_root, base_dir, &ron_src)
	}

	pub fn compile_str(project_dir: impl AsRef<Path>, base_dir: impl AsRef<Path>, ron_src: &str) -> Result<Vec<u8>, RawSceneError> {
		let canon_root = canonicalize_project_dir(project_dir.as_ref())?;
		let canon_base = fs::canonicalize(base_dir.as_ref())?;
		if !canon_base.starts_with(&canon_root) {
			return Err(RawSceneError::PathOutsideProject(base_dir.as_ref().display().to_string()));
		}
		compile_str_with_root(&canon_root, &canon_base, ron_src)
	}

	pub fn compile(&self, project_dir: impl AsRef<Path>, base_dir: impl AsRef<Path>) -> Result<Vec<u8>, RawSceneError> {
		let canon_root = canonicalize_project_dir(project_dir.as_ref())?;
		let canon_base = fs::canonicalize(base_dir.as_ref())?;
		if !canon_base.starts_with(&canon_root) {
			return Err(RawSceneError::PathOutsideProject(base_dir.as_ref().display().to_string()));
		}
		compile_raw_with_root(&canon_root, &canon_base, self)
	}
}


fn compile_str_with_root(canon_root: &Path, canon_base: &Path, ron_src: &str) -> Result<Vec<u8>, RawSceneError> {
	let raw: RawScene = ron::from_str(ron_src).map_err(RawSceneError::Ron)?;
	compile_raw_with_root(canon_root, canon_base, &raw)
}

fn compile_raw_with_root(canon_root: &Path, canon_base: &Path, raw: &RawScene) -> Result<Vec<u8>, RawSceneError> {
	// Children ağacını düzleştir ve entity isim -> indeks haritası oluştur
	let mut flat: Vec<(Option<u32>, &RawEntity)> = Vec::new();
	let mut name_to_id: HashMap<&str, u32> = HashMap::new();

	fn flatten<'a>(
		nodes: &'a [RawEntity],
		parent: Option<u32>,
		flat: &mut Vec<(Option<u32>, &'a RawEntity)>,
		name_to_id: &mut HashMap<&'a str, u32>,
	) {
		for node in nodes {
			let id = flat.len() as u32;
			flat.push((parent, node));
			if !node.name.is_empty() {
				name_to_id.entry(node.name.as_str()).or_insert(id);
			}
			flatten(&node.children, Some(id), flat, name_to_id);
		}
	}

	flatten(&raw.entities, None, &mut flat, &mut name_to_id);

	// Bileşenleri çöz, yolları proje içine doğrula ve MSceneWriter'a yaz
	let mut writer = MSceneWriter::new(&raw.name);
	writer.set_settings(SceneSettings::from(&raw.settings));

	for (parent, raw_entity) in flat {
		let mut components = Vec::with_capacity(raw_entity.components.len());
		for raw_comp in &raw_entity.components {
			let comp = match raw_comp {
				RawComponent::Camera {
					fov_deg,
					near,
					far,
					is_active,
					clear_color,
				} => Component::Camera {
					fov_deg: *fov_deg,
					near: *near,
					far: *far,
					is_active: *is_active,
					clear_color: *clear_color,
				},
				RawComponent::DirectionalLight {
					color,
					intensity,
					direction,
					cast_shadows,
				} => Component::DirectionalLight {
					color: *color,
					intensity: *intensity,
					direction: *direction,
					cast_shadows: *cast_shadows,
				},
				RawComponent::PointLight {
					color,
					intensity,
					radius,
					cast_shadows,
				} => Component::PointLight {
					color: *color,
					intensity: *intensity,
					radius: *radius,
					cast_shadows: *cast_shadows,
				},
				RawComponent::SpotLight {
					color,
					intensity,
					radius,
					inner_cone_angle_deg,
					outer_cone_angle_deg,
					cast_shadows,
				} => Component::SpotLight {
					color: *color,
					intensity: *intensity,
					radius: *radius,
					inner_cone_angle_deg: *inner_cone_angle_deg,
					outer_cone_angle_deg: *outer_cone_angle_deg,
					cast_shadows: *cast_shadows,
				},
				RawComponent::Mesh {
					asset,
					is_visible,
					cast_shadows,
					material_override,
				} => {
					let normalized = normalize_project_ref(canon_root, canon_base, asset)?;
					let cooked_path = normalized
						.strip_suffix(".masset.ron")
						.map(|stem| format!("{stem}.masset"))
						.unwrap_or(normalized);
					let asset_id = writer.intern_asset(cooked_path);
					let mat_override_id = match material_override {
						Some(mat_ref) if !mat_ref.is_empty() => {
							let norm_mat = normalize_project_ref(canon_root, canon_base, mat_ref)?;
							let cooked_mat = norm_mat
								.strip_suffix(".masset.ron")
								.map(|stem| format!("{stem}.masset"))
								.unwrap_or(norm_mat);
							Some(writer.intern_asset(cooked_mat))
						}
						_ => None,
					};
					Component::MeshRenderer {
						asset_id,
						is_visible: *is_visible,
						cast_shadows: *cast_shadows,
						material_override: mat_override_id,
					}
				}
				RawComponent::Script { path, is_active } => {
					let normalized = normalize_project_ref(canon_root, canon_base, path)?;
					let script_id = writer.intern_script(normalized);
					Component::Script {
						script_id,
						is_active: *is_active,
					}
				}
				RawComponent::RigidBody {
					body_type,
					mass,
					linear_damping,
					angular_damping,
					gravity_scale,
					use_ccd,
				} => Component::RigidBody {
					body_type: *body_type,
					mass: *mass,
					linear_damping: *linear_damping,
					angular_damping: *angular_damping,
					gravity_scale: *gravity_scale,
					use_ccd: *use_ccd,
				},
				RawComponent::Collider {
					shape,
					friction,
					restitution,
					is_trigger,
				} => Component::Collider {
					shape: *shape,
					friction: *friction,
					restitution: *restitution,
					is_trigger: *is_trigger,
				},
				RawComponent::Joint {
					target_entity,
					local_anchor_a,
					local_anchor_b,
					kind,
				} => {
					let target_id = *name_to_id
						.get(target_entity.as_str())
						.ok_or_else(|| RawSceneError::UnknownTargetEntity(target_entity.clone()))?;
					Component::Joint {
						target_entity: target_id,
						local_anchor_a: *local_anchor_a,
						local_anchor_b: *local_anchor_b,
						kind: *kind,
					}
				}
				RawComponent::CharacterController { .. } => {
					Component::CharacterController(raw_comp.to_character_controller_desc().expect("CharacterController variant"))
				}
				RawComponent::ParticleEmitter { .. } => {
					let mut desc = raw_comp.to_particle_desc().expect("ParticleEmitter variant");
					if !desc.texture.is_empty() {
						let normalized = normalize_project_ref(canon_root, canon_base, &desc.texture)?;
						desc.texture = normalized
							.strip_suffix(".masset.ron")
							.map(|stem| format!("{stem}.masset"))
							.unwrap_or(normalized);
					}
					Component::ParticleEmitter(desc)
				}
				RawComponent::AudioSource { .. } => {
					let mut desc = raw_comp.to_audio_source_desc().expect("AudioSource variant");
					if !desc.clip.is_empty() {
						desc.clip = normalize_project_ref(canon_root, canon_base, &desc.clip)?;
					}
					Component::AudioSource(desc)
				}
				RawComponent::AudioListener { .. } => {
					Component::AudioListener(raw_comp.to_audio_listener_desc().expect("AudioListener variant"))
				}
				RawComponent::NavAgent { .. } => Component::NavAgent(raw_comp.to_nav_agent_desc().expect("NavAgent variant")),
				RawComponent::NavObstacle { shape } => Component::NavObstacle(*shape),
				RawComponent::NavLink {
					end,
					radius,
					bidirectional,
				} => Component::NavLink(NavLinkDesc {
					end: *end,
					radius: *radius,
					bidirectional: *bidirectional,
				}),
				RawComponent::Animator { graph } if graph.is_empty() => Component::Animator { graph: String::new() },
				RawComponent::Animator { graph } => {
					let normalized = normalize_project_ref(canon_root, canon_base, graph)?;
					Component::Animator {
						graph: normalized.strip_suffix(".ron").map(str::to_string).unwrap_or(normalized),
					}
				}
			};
			components.push(comp);
		}

		writer.add_entity(EntityRecord {
			name: raw_entity.name.clone(),
			parent,
			transform: Transform::from(&raw_entity.transform),
			components,
		});
	}

	Ok(writer.save())
}


// Internal

fn canonicalize_project_dir(project_dir: &Path) -> Result<PathBuf, RawSceneError> {
	fs::canonicalize(project_dir).map_err(|_| RawSceneError::NotFound(project_dir.display().to_string()))
}

fn ensure_relative_path(rel: &str) -> Result<&Path, RawSceneError> {
	let p = Path::new(rel);
	if p.is_absolute()
		|| p
			.components()
			.any(|c| matches!(c, PathComponent::Prefix(_) | PathComponent::RootDir))
	{
		return Err(RawSceneError::PathOutsideProject(rel.to_string()));
	}
	Ok(p)
}

fn resolve_existing_in_project(canon_root: &Path, base_dir: &Path, rel: &str) -> Result<PathBuf, RawSceneError> {
	let rel_path = ensure_relative_path(rel)?;
	let candidates = [base_dir.join(rel_path), canon_root.join(rel_path)];
	let mut escaped = false;

	for cand in &candidates {
		if let Ok(canon) = fs::canonicalize(cand) {
			if canon.starts_with(canon_root) {
				return Ok(canon);
			}
			escaped = true;
		}
	}

	if escaped || normalize_lexical(canon_root, base_dir, rel_path).is_none() {
		return Err(RawSceneError::PathOutsideProject(rel.to_string()));
	}
	Err(RawSceneError::NotFound(rel.to_string()))
}

fn normalize_project_ref(canon_root: &Path, base_dir: &Path, rel: &str) -> Result<String, RawSceneError> {
	let rel_path = ensure_relative_path(rel)?;

	// Önce proje kökü, sonra sahne klasörü bazlı fiziksel dosya kontrolü
	for cand in [canon_root.join(rel_path), base_dir.join(rel_path)] {
		if let Ok(canon) = fs::canonicalize(&cand) {
			if !canon.starts_with(canon_root) {
				return Err(RawSceneError::PathOutsideProject(rel.to_string()));
			}
			let stripped = canon
				.strip_prefix(canon_root)
				.map_err(|_| RawSceneError::PathOutsideProject(rel.to_string()))?;
			return Ok(to_posix(stripped));
		}
	}

	// Dosya henüz diskte üretilmemiş olabilir mantıksal sınır kontrolü yap
	let normalized = normalize_lexical(canon_root, canon_root, rel_path).ok_or_else(|| RawSceneError::PathOutsideProject(rel.to_string()))?;
	let stripped = normalized
		.strip_prefix(canon_root)
		.map_err(|_| RawSceneError::PathOutsideProject(rel.to_string()))?;
	Ok(to_posix(stripped))
}

fn normalize_lexical(canon_root: &Path, base_dir: &Path, rel_path: &Path) -> Option<PathBuf> {
	let mut acc = base_dir.to_path_buf();
	for comp in rel_path.components() {
		match comp {
			PathComponent::CurDir => {}
			PathComponent::ParentDir => {
				if !acc.pop() {
					return None;
				}
			}
			PathComponent::Normal(seg) => acc.push(seg),
			PathComponent::RootDir | PathComponent::Prefix(_) => return None,
		}
	}
	if acc.starts_with(canon_root) { Some(acc) } else { None }
}

fn to_posix(path: &Path) -> String {
	path
		.components()
		.filter_map(|c| match c {
			PathComponent::Normal(s) => Some(s.to_string_lossy().into_owned()),
			_ => None,
		})
		.collect::<Vec<_>>()
		.join("/")
}
