// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın

//! Skeletal animation: rigs and clips, the clip player, animation graphs (`Animator`, `AnimatorState`), inverse kinematics, the per-entity
//! `Skeleton` pose they write, and timelines (`TimelinePlayer`) for the fields of any component.


mod animator;
mod ik;
mod player;
mod pose;
mod rig;
mod skeleton;
mod timeline;


pub use animator::*;
pub use ik::*;
pub use player::*;
pub use pose::*;
pub use rig::*;
pub use skeleton::{Skeleton, update_animations};
pub use timeline::*;


/// Registers the components defined in this crate.
pub fn register(registry: &mut mochi_ecs::ComponentRegistry) {
	registry.register::<Animator>();
	registry.register::<TimelinePlayer>();
}
