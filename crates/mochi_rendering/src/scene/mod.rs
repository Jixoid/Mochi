// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın

//! Scene-side rendering data: the components that make an entity visible, and the scene environment.


mod components;
mod emitter;
mod fog_volume;
mod voxel_gi_volume;
mod mesh;
mod settings;
mod skin;
mod sprite;
mod sub_viewport;
mod sprite_animator;
mod tilemap;


pub use components::*;
pub use emitter::*;
pub use fog_volume::*;
pub use voxel_gi_volume::*;
pub use mesh::*;
pub use settings::*;
pub use mochi_files::primitive::MeshSource;
pub(crate) use skin::SkinCache;
pub use sprite::*;
pub use sub_viewport::*;
pub use sprite_animator::*;
pub use tilemap::*;


/// Registers the scene components defined in this crate.
pub fn register(registry: &mut mochi_ecs::ComponentRegistry) {
	registry.register::<Model>();
	registry.register::<Camera>();
	registry.register::<SubViewport>();
	registry.register::<DirectionalLight>();
	registry.register::<PointLight>();
	registry.register::<SpotLight>();
	registry.register::<ParticleEmitter>();
	registry.register::<Sprite>();
	registry.register::<LitSprite>();
	registry.register::<SpriteAnimator>();
	registry.register::<Tilemap>();
	registry.register::<PostProcessSettings>();
	registry.register::<ExposureSettings>();
	registry.register::<AmbientOcclusionSettings>();
	registry.register::<GlobalIlluminationSettings>();
	registry.register::<VoxelGiVolume>();
	registry.register::<SkySettings>();
	registry.register::<FogSettings>();
	registry.register::<FogVolume>();
	registry.register::<AmbientLight>();
}
