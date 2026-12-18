// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın

//! Engine-side physics: the components that put entities into a `mochi_phi` physics world, and the kinematic
//! character controller.


mod character;
mod components;


pub use character::*;
pub use components::*;
pub use mochi_phi::{BodyDef, BodyHandle, BodyType, ColliderDef, ColliderHandle, ColliderShape, JointHandle, PhysicsMaterial, SpringJointDef};
