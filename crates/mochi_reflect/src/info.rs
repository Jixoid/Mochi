// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


#[derive(Clone, Debug, PartialEq)]
pub enum TypeInfo {
	Bool,
	Int {
		min: i64,
		max: i64,
	},
	Float,
	String,
	Vec2,
	Vec3,
	Vec4,
	/// Stored as `Value::Vec4` (`x, y, z, w`).
	Quat,
	/// Stored as `Value::Vec4` (`r, g, b, a`).
	Color,
	Entity,
	Enum(EnumInfo),
	Struct(StructInfo),
	List(Box<TypeInfo>),
	Option(Box<TypeInfo>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct StructInfo {
	pub name: &'static str,
	pub doc: Option<&'static str>,
	pub fields: Vec<FieldInfo>,
}

impl StructInfo {
	pub fn field(&self, name: &str) -> Option<&FieldInfo> {
		self.fields.iter().find(|f| f.name == name)
	}
}

#[derive(Clone, Debug, PartialEq)]
pub struct EnumInfo {
	pub name: &'static str,
	pub variants: Vec<VariantInfo>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct VariantInfo {
	pub name: &'static str,
	pub doc: Option<&'static str>,
	/// Empty for unit variants.
	pub fields: Vec<FieldInfo>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FieldInfo {
	pub name: &'static str,
	pub ty: TypeInfo,
	pub attrs: FieldAttrs,
}

impl FieldInfo {
	/// The `label` attribute, or the field name in title case (`cast_shadows` -> `Cast Shadows`).
	pub fn label(&self) -> String {
		if let Some(label) = self.attrs.label {
			return label.to_string();
		}
		self
			.name
			.split('_')
			.filter(|w| !w.is_empty())
			.map(|w| {
				let mut chars = w.chars();
				chars
					.next()
					.map(|c| c.to_uppercase().chain(chars).collect::<String>())
					.unwrap_or_default()
			})
			.collect::<Vec<_>>()
			.join(" ")
	}
}

/// Editor hints for a field, set with `#[reflect(...)]`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FieldAttrs {
	pub label: Option<&'static str>,
	pub doc: Option<&'static str>,
	pub range: Option<(f64, f64)>,
	pub step: Option<f64>,
	/// Edit a `Vec3`/`Vec4` as a color.
	pub color: bool,
	/// Stored and loaded, but not shown in the inspector.
	pub hidden: bool,
	/// The string is a project file path; `Some("")` allows any file, otherwise only this extension (`"mprefab"`).
	pub asset: Option<&'static str>,
}
