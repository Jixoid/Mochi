// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use mochi_ecs::Component;
use mochi_math::Vec3;
use mochi_reflect::Reflect;


#[derive(Reflect, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FogVolumeShape {
	#[default]
	Box,
	/// The ellipsoid that fits in the box.
	Ellipsoid,
}

/// Fog in one place: mist over a lake, smoke in a room, light around a lamp. The scene's fog must be volumetric
/// ([`FogSettings::volumetric`](crate::FogSettings)) for it to show.
#[derive(Component, Debug, Clone, Copy, PartialEq)]
#[component(category = "Rendering")]
pub struct FogVolume {
	pub shape: FogVolumeShape,
	/// Full size; the entity's scale applies too.
	pub size: Vec3<f32>,
	/// Added to the fog that is there. A negative density takes fog away, to keep a room clear.
	pub density: f32,
	#[reflect(color)]
	pub color: [f32; 3],
	/// Light that the fog gives off by itself.
	#[reflect(color)]
	pub emission: [f32; 3],
	pub emission_intensity: f32,
	/// The part of the way to the middle over which the fog fades in.
	#[reflect(range(0.0, 1.0))]
	pub edge_fade: f32,
	/// How fast the fog thins out per meter from the bottom up.
	pub height_falloff: f32,
	/// How much of the fog the noise takes away.
	#[reflect(range(0.0, 1.0))]
	pub noise_strength: f32,
	/// Size of the clouds in the noise, in meters.
	pub noise_size: f32,
	/// How the noise moves, in meters per second.
	pub wind: Vec3<f32>,
}

impl Default for FogVolume {
	fn default() -> Self {
		Self {
			shape: FogVolumeShape::Box,
			size: Vec3::new(4.0, 4.0, 4.0),
			density: 0.2,
			color: [1.0, 1.0, 1.0],
			emission: [0.0, 0.0, 0.0],
			emission_intensity: 1.0,
			edge_fade: 0.3,
			height_falloff: 0.0,
			noise_strength: 0.0,
			noise_size: 2.0,
			wind: Vec3::ZERO,
		}
	}
}
