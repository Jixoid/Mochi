// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use mochi_ecs::Component;
use mochi_reflect::Reflect;


#[derive(Reflect, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(i32)]
pub enum Tonemapper {
	#[default]
	Aces = 0,
	Agx = 1,
	Reinhard = 2,
	Neutral = 3,
	None = 4,
}

impl Tonemapper {
	pub fn from_i32(val: i32) -> Self {
		match val {
			1 => Self::Agx,
			2 => Self::Reinhard,
			3 => Self::Neutral,
			4 => Self::None,
			_ => Self::Aces,
		}
	}

	pub fn to_i32(self) -> i32 {
		self as i32
	}

	pub fn to_u32(self) -> u32 {
		self as u32
	}
}

#[derive(Reflect, Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum PostProcessInjection {
	#[default]
	BeforeTonemap,
	AfterTonemap,
}

#[derive(Reflect, Clone, Debug, PartialEq)]
pub struct CustomPostProcessStage {
	pub name: String,
	#[reflect(asset = "shader")]
	pub shader_asset: String,
	pub injection: PostProcessInjection,
	pub enabled: bool,
	pub params: [f32; 8],
	/// Compiled shader, loaded from `shader_asset` by the asset manager.
	#[reflect(skip)]
	pub spirv: Option<std::sync::Arc<Vec<u8>>>,
	#[reflect(skip)]
	pub dxil: Option<std::sync::Arc<Vec<u8>>>,
}

impl Default for CustomPostProcessStage {
	fn default() -> Self {
		Self {
			name: "Custom Stage".to_string(),
			shader_asset: String::new(),
			injection: PostProcessInjection::BeforeTonemap,
			enabled: true,
			params: [0.0; 8],
			spirv: None,
			dxil: None,
		}
	}
}

/// Scene-wide post-processing, on the `Environment` entity.
#[derive(Component, Debug, Clone, PartialEq)]
#[component(name = "PostProcess", scene_setting)]
pub struct PostProcessSettings {
	pub tonemapper: Tonemapper,
	pub exposure: f32,
	pub bloom_enabled: bool,
	pub bloom_threshold: f32,
	pub bloom_soft_knee: f32,
	pub bloom_intensity: f32,
	pub bloom_radius: f32,
	pub contrast: f32,
	pub saturation: f32,
	pub temperature: f32,
	pub tint: f32,
	pub vignette_intensity: f32,
	pub vignette_smoothness: f32,
	pub ssao_enabled: bool,
	pub ssao_radius: f32,
	pub ssao_bias: f32,
	pub ssao_intensity: f32,
	pub auto_exposure_enabled: bool,
	pub auto_exposure_min_ev: f32,
	pub auto_exposure_max_ev: f32,
	pub auto_exposure_speed_up: f32,
	pub auto_exposure_speed_down: f32,
	pub motion_blur_enabled: bool,
	pub motion_blur_intensity: f32,
	pub dof_enabled: bool,
	pub dof_focus_distance: f32,
	pub dof_aperture: f32,
	pub dof_max_blur: f32,
	pub custom_stages: Vec<CustomPostProcessStage>,
}

impl PostProcessSettings {
	pub fn add_custom_stage(&mut self, stage: CustomPostProcessStage) {
		self.custom_stages.push(stage);
	}

	pub fn remove_custom_stage(&mut self, index: usize) -> Option<CustomPostProcessStage> {
		if index < self.custom_stages.len() {
			Some(self.custom_stages.remove(index))
		} else {
			None
		}
	}

	pub fn has_active_custom_stages(&self, injection: PostProcessInjection) -> bool {
		self.custom_stages.iter().any(|s| {
			s.enabled
				&& s.injection == injection
				&& (s.spirv.as_ref().is_some_and(|b| !b.is_empty()) || s.dxil.as_ref().is_some_and(|b| !b.is_empty()))
		})
	}
}

impl Default for PostProcessSettings {
	fn default() -> Self {
		Self {
			tonemapper: Tonemapper::Aces,
			exposure: 1.0,
			bloom_enabled: true,
			bloom_threshold: 1.0,
			bloom_soft_knee: 0.5,
			bloom_intensity: 0.04,
			bloom_radius: 1.0,
			contrast: 1.0,
			saturation: 1.0,
			temperature: 0.0,
			tint: 0.0,
			vignette_intensity: 0.0,
			vignette_smoothness: 0.5,
			ssao_enabled: true,
			ssao_radius: 0.5,
			ssao_bias: 0.025,
			ssao_intensity: 1.2,
			auto_exposure_enabled: false,
			auto_exposure_min_ev: -4.0,
			auto_exposure_max_ev: 8.0,
			auto_exposure_speed_up: 3.0,
			auto_exposure_speed_down: 1.0,
			motion_blur_enabled: false,
			motion_blur_intensity: 0.5,
			dof_enabled: false,
			dof_focus_distance: 10.0,
			dof_aperture: 0.15,
			dof_max_blur: 8.0,
			custom_stages: Vec::new(),
		}
	}
}


#[derive(Reflect, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(i32)]
pub enum SkyMode {
	SolidColor = 0,
	#[default]
	Procedural = 1,
	Hdri = 2,
}

impl SkyMode {
	pub fn from_i32(val: i32) -> Self {
		match val {
			0 => Self::SolidColor,
			2 => Self::Hdri,
			_ => Self::Procedural,
		}
	}

	pub fn to_i32(self) -> i32 {
		self as i32
	}
}

/// Scene-wide sky and image-based lighting, on the `Environment` entity.
#[derive(Component, Debug, Clone, PartialEq)]
#[component(name = "Sky", scene_setting)]
pub struct SkySettings {
	pub mode: SkyMode,
	#[reflect(asset = "texture")]
	pub hdri_path: String,
	pub ibl_intensity: f32,
	pub sky_intensity: f32,
	pub rotation_deg: f32,
	pub sync_with_directional_light: bool,
	pub sun_elevation_deg: f32,
	pub sun_azimuth_deg: f32,
	pub sun_intensity: f32,
	pub sun_size_deg: f32,
	pub rayleigh_scale: f32,
	pub mie_scale: f32,
	#[reflect(color)]
	pub ground_color: [f32; 3],
}

impl Default for SkySettings {
	fn default() -> Self {
		Self {
			mode: SkyMode::Procedural,
			hdri_path: String::new(),
			ibl_intensity: 1.0,
			sky_intensity: 1.0,
			rotation_deg: 0.0,
			sync_with_directional_light: true,
			sun_elevation_deg: 35.0,
			sun_azimuth_deg: 135.0,
			sun_intensity: 20.0,
			sun_size_deg: 1.5,
			rayleigh_scale: 1.0,
			mie_scale: 1.0,
			ground_color: [0.15, 0.14, 0.13],
		}
	}
}


/// Scene-wide height fog, on the `Environment` entity.
#[derive(Component, Debug, Clone, Copy, PartialEq)]
#[component(name = "Fog", scene_setting)]
pub struct FogSettings {
	pub enabled: bool,
	#[reflect(color)]
	pub color: [f32; 3],
	pub density: f32,
	pub height_falloff: f32,
	pub base_height: f32,
	pub start_distance: f32,
	pub max_opacity: f32,
	pub use_sky_color: bool,
	pub sun_scattering: f32,
}

impl Default for FogSettings {
	fn default() -> Self {
		Self {
			enabled: false,
			color: [0.55, 0.62, 0.72],
			density: 0.02,
			height_falloff: 0.2,
			base_height: 0.0,
			start_distance: 0.0,
			max_opacity: 1.0,
			use_sky_color: false,
			sun_scattering: 0.5,
		}
	}
}


/// Light added to every surface regardless of direction (RGB + intensity in `a`), on the `Environment` entity.
#[derive(Component, Copy, Clone, Debug, PartialEq)]
#[component(scene_setting)]
pub struct AmbientLight(pub [f32; 4]);

impl Default for AmbientLight {
	fn default() -> Self {
		Self([0.03, 0.03, 0.03, 1.0])
	}
}
