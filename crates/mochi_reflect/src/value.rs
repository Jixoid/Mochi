// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


/// A reflected value. Structs keep their field names, so a partial struct (only some fields) can be applied on top of
/// an existing value.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
	None,
	Bool(bool),
	Int(i64),
	Float(f64),
	String(String),
	Vec2([f32; 2]),
	Vec3([f32; 3]),
	Vec4([f32; 4]),
	/// Stable entity id (`mochi_ecs::EntityId`).
	Entity(u64),
	/// Unit enum variant name.
	Enum(String),
	List(Vec<Value>),
	Struct(Vec<(String, Value)>),
}

impl Value {
	pub fn kind_name(&self) -> &'static str {
		match self {
			Self::None => "none",
			Self::Bool(_) => "bool",
			Self::Int(_) => "int",
			Self::Float(_) => "float",
			Self::String(_) => "string",
			Self::Vec2(_) => "vec2",
			Self::Vec3(_) => "vec3",
			Self::Vec4(_) => "vec4",
			Self::Entity(_) => "entity",
			Self::Enum(_) => "enum",
			Self::List(_) => "list",
			Self::Struct(_) => "struct",
		}
	}

	pub fn field(&self, name: &str) -> Option<&Value> {
		match self {
			Self::Struct(entries) => entries.iter().find(|(n, _)| n == name).map(|(_, v)| v),
			_ => None,
		}
	}

	/// Looks up a dotted path such as `"material.friction"`; numeric segments index lists.
	pub fn get_path(&self, path: &str) -> Option<&Value> {
		let mut current = self;
		for segment in path.split('.').filter(|s| !s.is_empty()) {
			current = match current {
				Self::Struct(_) => current.field(segment)?,
				Self::List(items) => items.get(segment.parse::<usize>().ok()?)?,
				_ => return None,
			};
		}
		Some(current)
	}

	/// Wraps `value` in nested partial structs, one per path segment, so applying the result changes only that field.
	pub fn at_path(path: &str, value: Value) -> Value {
		path
			.rsplit('.')
			.filter(|s| !s.is_empty())
			.fold(value, |inner, segment| Self::Struct(vec![(segment.to_string(), inner)]))
	}
}
