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
	/// Enum variant with named fields.
	Variant(String, Vec<(String, Value)>),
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
			Self::Enum(_) | Self::Variant(..) => "enum",
			Self::List(_) => "list",
			Self::Struct(_) => "struct",
		}
	}

	pub fn field(&self, name: &str) -> Option<&Value> {
		match self {
			Self::Struct(entries) | Self::Variant(_, entries) => entries.iter().find(|(n, _)| n == name).map(|(_, v)| v),
			_ => None,
		}
	}

	/// Looks up a dotted path such as `"material.friction"`; numeric segments index lists.
	pub fn get_path(&self, path: &str) -> Option<&Value> {
		let mut current = self;
		for segment in path.split('.').filter(|s| !s.is_empty()) {
			current = match current {
				Self::Struct(_) | Self::Variant(..) => current.field(segment)?,
				Self::List(items) => items.get(segment.parse::<usize>().ok()?)?,
				_ => return None,
			};
		}
		Some(current)
	}

	/// The parts of `self` that differ from `base`, or `None` when they are equal: struct fields and fields of the same
	/// enum variant are compared one by one, anything else as a whole. Floats are compared at `f32` precision.
	pub fn changes_from(&self, base: &Value) -> Option<Value> {
		let fields_changed = |fields: &[(String, Value)], base: &[(String, Value)]| -> Vec<(String, Value)> {
			fields
				.iter()
				.filter_map(|(name, v)| match base.iter().find(|(n, _)| n == name) {
					Some((_, b)) => v.changes_from(b).map(|c| (name.clone(), c)),
					None => Some((name.clone(), v.clone())),
				})
				.collect()
		};
		match (self, base) {
			(Self::Struct(fields), Self::Struct(base)) => {
				let changed = fields_changed(fields, base);
				(!changed.is_empty()).then_some(Self::Struct(changed))
			}
			(Self::Variant(name, fields), Self::Variant(base_name, base)) if name == base_name => {
				let changed = fields_changed(fields, base);
				(!changed.is_empty()).then(|| Self::Variant(name.clone(), changed))
			}
			(Self::Float(a), Self::Float(b)) => (*a as f32 != *b as f32).then_some(Self::Float(*a)),
			(a, b) => (a != b).then(|| a.clone()),
		}
	}

	/// `self` without what matches `default`, for writing files: applying the result to the default gives `self` back.
	pub fn minimal(&self, default: &Value) -> Value {
		match self.changes_from(default) {
			Some(changes) => changes,
			None if matches!(self, Self::Struct(_)) => Self::Struct(Vec::new()),
			None => self.clone(),
		}
	}

	/// `self` with `patch` applied the way `Reflect::apply` would: struct fields and fields of the same enum variant are
	/// patched one by one, anything else (another variant, lists, plain values) is replaced.
	pub fn patched(&self, patch: &Value) -> Value {
		let merge = |base: &[(String, Value)], patch: &[(String, Value)]| -> Vec<(String, Value)> {
			let mut out = base.to_vec();
			for (name, p) in patch {
				match out.iter_mut().find(|(n, _)| n == name) {
					Some((_, v)) => *v = v.patched(p),
					None => out.push((name.clone(), p.clone())),
				}
			}
			out
		};
		match (self, patch) {
			(Self::Struct(base), Self::Struct(fields)) => Self::Struct(merge(base, fields)),
			(Self::Variant(name, base), Self::Variant(patch_name, fields)) if name == patch_name => {
				Self::Variant(name.clone(), merge(base, fields))
			}
			(_, patch) => patch.clone(),
		}
	}

	/// Wraps `value` in nested partial structs, one per path segment, so applying the result changes only that field.
	pub fn at_path(path: &str, value: Value) -> Value {
		path
			.rsplit('.')
			.filter(|s| !s.is_empty())
			.fold(value, |inner, segment| Self::Struct(vec![(segment.to_string(), inner)]))
	}
}
