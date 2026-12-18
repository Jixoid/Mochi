// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::fmt;

use crate::{TypeInfo, Value};


pub trait Reflect: Sized {
	fn type_info() -> TypeInfo;

	fn to_value(&self) -> Value;

	fn from_value(value: &Value) -> Result<Self, ReflectError>;

	/// Writes `value` into `self`. A struct value may list only some fields; the others are left unchanged.
	fn apply(&mut self, value: &Value) -> Result<(), ReflectError> {
		*self = Self::from_value(value)?;
		Ok(())
	}
}

pub fn get_path<T: Reflect>(target: &T, path: &str) -> Option<Value> {
	target.to_value().get_path(path).cloned()
}

pub fn set_path<T: Reflect>(target: &mut T, path: &str, value: Value) -> Result<(), ReflectError> {
	target.apply(&Value::at_path(path, value))
}


#[derive(Clone, Debug, PartialEq)]
pub enum ReflectError {
	TypeMismatch { expected: &'static str, found: &'static str },
	UnknownVariant { ty: &'static str, variant: String },
	OutOfRange { value: i64, min: i64, max: i64 },
	InField { field: String, source: Box<ReflectError> },
}

impl ReflectError {
	pub fn mismatch(expected: &'static str, found: &Value) -> Self {
		Self::TypeMismatch {
			expected,
			found: found.kind_name(),
		}
	}

	pub fn in_field(self, field: &str) -> Self {
		Self::InField {
			field: field.to_string(),
			source: Box::new(self),
		}
	}
}

impl fmt::Display for ReflectError {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		match self {
			Self::TypeMismatch { expected, found } => write!(f, "expected {expected}, found {found}"),
			Self::UnknownVariant { ty, variant } => write!(f, "`{variant}` is not a variant of {ty}"),
			Self::OutOfRange { value, min, max } => write!(f, "{value} is outside {min}..={max}"),
			Self::InField { field, source } => {
				write!(f, "{field}")?;
				let mut inner = source.as_ref();
				while let Self::InField { field, source } = inner {
					write!(f, ".{field}")?;
					inner = source;
				}
				write!(f, ": {inner}")
			}
		}
	}
}

impl std::error::Error for ReflectError {}
