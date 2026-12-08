// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın

#![feature(const_trait_impl)]
#![feature(const_ops)]
#![feature(f16)]


mod aabb;
mod affine;
mod color;
mod degree;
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
