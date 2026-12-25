// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use mochi_ecs::Component;
use mochi_math::Vec3;


/// The place that `GlobalIllumination` lights in mode `Voxel`: a box along the axes of the world around its entity. With
/// more of them the one nearest to the camera counts.
#[derive(Component, Debug, Clone, Copy, PartialEq)]
#[component(category = "Rendering")]
pub struct VoxelGiVolume {
	/// Full size; the entity's scale applies too.
	pub size: Vec3<f32>,
	/// Cells along the longest side. Walls should be at least as thick as a cell.
	#[reflect(range(16, 160))]
	pub resolution: u32,
}

impl Default for VoxelGiVolume {
	fn default() -> Self {
		Self { size: Vec3::new(16.0, 8.0, 16.0), resolution: 96 }
	}
}
