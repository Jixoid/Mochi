// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use mochi_ecs::Component;
use mochi_files::mshader::EntryPoint;
use mochi_reflect::Reflect;


/// A post effect's code, loaded by the asset manager from [`PostEffectSlot::effect`].
#[derive(Debug)]
pub struct PostEffectCode {
	pub effect: mochi_files::mpost::PostEffect,
	pub passes: Vec<PassCode>,
}

/// A pass's compiled shader, for each format there is code for.
#[derive(Debug)]
pub struct PassCode {
	pub spirv: Option<EntryPoint>,
	pub dxil: Option<EntryPoint>,
}

/// Shared [`PostEffectCode`]; compares by identity.
#[derive(Clone, Debug)]
pub struct LoadedPostEffect(pub std::sync::Arc<PostEffectCode>);

impl PartialEq for LoadedPostEffect {
	fn eq(&self, other: &Self) -> bool {
		std::sync::Arc::ptr_eq(&self.0, &other.0)
	}
}

/// A parameter value that differs from the effect's default. Up to four numbers, as the parameter's type uses them.
#[derive(Reflect, Clone, Debug, PartialEq, Default)]
pub struct PostParamValue {
	pub name: String,
	pub value: [f32; 4],
}

/// One effect in the post-process chain.
#[derive(Reflect, Clone, Debug, PartialEq)]
pub struct PostEffectSlot {
	#[reflect(asset = "post")]
	pub effect: String,
	pub enabled: bool,
	pub params: Vec<PostParamValue>,
	#[reflect(skip)]
	pub loaded: Option<LoadedPostEffect>,
}

impl Default for PostEffectSlot {
	fn default() -> Self {
		Self { effect: String::new(), enabled: true, params: Vec::new(), loaded: None }
	}
}

impl PostEffectSlot {
	/// The value of parameter `name`: the slot's override or the effect's default.
	pub fn param(&self, name: &str) -> Option<mochi_files::params::ParamValue> {
		let default = self.loaded.as_ref()?.0.effect.param(name)?.value;
		Some(self.params.iter().find(|p| p.name == name).map_or(default, |p| default.with_array(p.value)))
	}

	/// The parameter buffer contents: every parameter, in declaration order, tightly packed.
	pub fn param_bytes(&self) -> Vec<u8> {
		let mut out = Vec::new();
		if let Some(loaded) = &self.loaded {
			for p in &loaded.0.effect.params {
				self.param(&p.name).unwrap_or(p.value).write(&mut out);
			}
		}
		out
	}
}

/// The engine's bloom effect.
pub const ENGINE_BLOOM: &str = "engine://post/bloom.mpost.ron";
/// The engine's tonemapping effect (also used when a scene's list has none).
pub const ENGINE_TONEMAP: &str = "engine://post/tonemap.mpost.ron";

/// Scene-wide post-processing, on the `Environment` entity: the effects that run on the rendered image.
#[derive(Component, Debug, Clone, PartialEq)]
#[component(name = "PostProcess", scene_setting)]
pub struct PostProcessSettings {
	/// Effects in the order they run at each stage.
	pub effects: Vec<PostEffectSlot>,
}

impl PostProcessSettings {
	/// The enabled effects whose code is loaded.
	pub fn active_effects(&self) -> impl Iterator<Item = (&PostEffectSlot, &PostEffectCode)> {
		self.effects.iter().filter(|s| s.enabled).filter_map(|s| s.loaded.as_ref().map(|l| (s, l.0.as_ref())))
	}

	/// The slot of `effect`, named by its path or its file name without extensions (`bloom`).
	pub fn effect_mut(&mut self, effect: &str) -> Option<&mut PostEffectSlot> {
		self.effects.iter_mut().find(|s| s.effect == effect || effect_name(&s.effect) == effect)
	}
}

impl Default for PostProcessSettings {
	fn default() -> Self {
		let slot = |effect: &str| PostEffectSlot { effect: effect.to_string(), ..Default::default() };
		Self { effects: vec![slot(ENGINE_BLOOM), slot(ENGINE_TONEMAP)] }
	}
}

/// The file name of an effect path without folders and extensions: `post/glow.mpost.ron` -> `glow`.
pub fn effect_name(path: &str) -> &str {
	let file = path.rsplit('/').next().unwrap_or(path);
	file.split('.').next().unwrap_or(file)
}


/// Scene-wide exposure, on the `Environment` entity. Post effects get it with their push constants.
#[derive(Component, Debug, Clone, Copy, PartialEq)]
#[component(name = "Exposure", scene_setting)]
pub struct ExposureSettings {
	/// Multiplier on the scene's light (with auto exposure: on top of the adapted value).
	pub exposure: f32,
	/// Adapts exposure to the image's average brightness.
	pub auto: bool,
	pub min_ev: f32,
	pub max_ev: f32,
	/// Adaptation speed toward brighter and darker targets.
	pub speed_up: f32,
	pub speed_down: f32,
}

impl Default for ExposureSettings {
	fn default() -> Self {
		Self { exposure: 1.0, auto: false, min_ev: -4.0, max_ev: 8.0, speed_up: 3.0, speed_down: 1.0 }
	}
}


/// Screen-space ambient occlusion, on the `Environment` entity.
#[derive(Component, Debug, Clone, Copy, PartialEq)]
#[component(name = "AmbientOcclusion", scene_setting)]
pub struct AmbientOcclusionSettings {
	pub enabled: bool,
	pub radius: f32,
	pub bias: f32,
	pub intensity: f32,
}

impl Default for AmbientOcclusionSettings {
	fn default() -> Self {
		Self { enabled: true, radius: 0.5, bias: 0.025, intensity: 1.2 }
	}
}

/// Where the light comes from that surfaces throw at each other.
#[derive(Reflect, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(i32)]
pub enum GiMode {
	#[default]
	Off = 0,
	/// From the surfaces on the screen only. Cheap; what is not in the image gives no light.
	ScreenSpace = 1,
	/// From everything in a [`VoxelGiVolume`](crate::VoxelGiVolume), for rooms and small levels. Smooth and even.
	Voxel = 2,
	/// From everything around the camera, for worlds of any size.
	Sdf = 3,
}

impl GiMode {
	pub fn from_i32(mode: i32) -> Self {
		match mode {
			1 => Self::ScreenSpace,
			2 => Self::Voxel,
			3 => Self::Sdf,
			_ => Self::Off,
		}
	}
}

/// Light that surfaces throw at each other, on the `Environment` entity.
#[derive(Component, Debug, Clone, Copy, PartialEq)]
#[component(name = "GlobalIllumination", scene_setting)]
pub struct GlobalIlluminationSettings {
	pub mode: GiMode,
	/// 1 is as bright as the surfaces are.
	pub intensity: f32,
	/// How far away rays look for surfaces on the screen, in meters.
	pub radius: f32,
	/// The size of the finest cells of mode `Sdf` in meters. The cells reach 256 times as far from the camera; walls should
	/// be at least as thick as one.
	pub cell_size: f32,
	/// Smooth surfaces reflect the world around them, in the modes `Voxel` and `Sdf`.
	pub reflections: bool,
	/// Shows the cells and their light instead of the scene.
	pub show_cells: bool,
}

impl Default for GlobalIlluminationSettings {
	fn default() -> Self {
		Self {
			mode: GiMode::Off,
			intensity: 1.0,
			radius: 6.0,
			cell_size: 0.2,
			reflections: true,
			show_cells: false,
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
	/// Lights and their shadows show in the fog, and [`FogVolume`](crate::FogVolume)s add fog in places. Costs more.
	pub volumetric: bool,
	/// How far from the camera the fog is volumetric; behind it the plain height fog goes on.
	pub volume_distance: f32,
	/// How much of the light goes on in its direction: 0 turns it evenly to all sides, towards 1 lights glare when the
	/// camera looks at them, below 0 light comes back.
	#[reflect(range(-0.9, 0.9))]
	pub anisotropy: f32,
	/// How strongly lights show in volumetric fog, instead of `sun_scattering`.
	pub light_scattering: f32,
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
			volumetric: false,
			volume_distance: 64.0,
			anisotropy: 0.4,
			light_scattering: 1.0,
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
