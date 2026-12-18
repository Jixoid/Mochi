// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


//! Runtime reflection for engine data: components describe their fields ([`TypeInfo`]) and convert to and from a
//! dynamic [`Value`]. Studio builds inspectors from it, and scene/prefab files and prefab overrides store values.


pub mod binary;
mod impls;
mod info;
mod reflect;
pub mod text;
mod value;


pub use info::{EnumInfo, FieldAttrs, FieldInfo, StructInfo, TypeInfo, VariantInfo};
pub use mochi_reflect_derive::Reflect;
pub use reflect::{Reflect, ReflectError, get_path, set_path};
pub use value::Value;
