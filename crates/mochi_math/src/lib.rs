// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın

#![feature(const_trait_impl)]
#![feature(const_ops)]
#![feature(f16)]


mod aabb;
mod affine;
mod color;
mod degree;
mod ease;
mod euler;
mod frustum;
mod mat3x4;
mod mat4x4;
mod plane;
mod quat;
mod ray;
mod rect;
mod traits;
mod transform;
mod vec2;
mod vec3;
mod vec4;

pub use degree::*;
pub use traits::*;
pub use vec2::*;
pub use vec3::*;
pub use vec4::*;
pub use quat::*;
pub use mat3x4::*;
pub use mat4x4::*;
pub use affine::*;
pub use transform::*;
pub use euler::*;
pub use aabb::*;
pub use plane::*;
pub use ray::*;
pub use rect::*;
pub use frustum::*;
pub use color::*;
pub use ease::*;
