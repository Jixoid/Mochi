// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın

//! # Mochi Physics Hardware/Backend Interface (PHI)
//!
//! Abstract, backend-agnostic 3D physics interfaces, components, and math abstractions for the Mochi Engine.
//! Designed to support multiple pluggable backends such as Rapier3D.


pub mod body;
pub mod collider;
pub mod error;
pub mod joint;
pub mod ray;
pub mod traits;
pub mod world;

pub use body::*;
pub use collider::*;
pub use error::*;
pub use joint::*;
pub use ray::*;
pub use traits::*;
pub use world::*;
