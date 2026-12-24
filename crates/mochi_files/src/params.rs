// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın



use serde::{Deserialize, Serialize};


/// A parameter's type and default value.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq)]
pub enum ParamValue {
	Float(f32),
	Vec2([f32; 2]),
	Vec3([f32; 3]),
	Vec4([f32; 4]),
	/// Linear RGBA.
	Color([f32; 4]),
	Int(i32),
	Bool(bool),
}

impl ParamValue {
	/// Size in the parameter buffer (scalar layout: tightly packed in declaration order).
	pub fn size(self) -> usize {
		match self {
			Self::Float(_) | Self::Int(_) | Self::Bool(_) => 4,
			Self::Vec2(_) => 8,
			Self::Vec3(_) => 12,
			Self::Vec4(_) | Self::Color(_) => 16,
		}
	}

	/// The value as up to four floats (ints and bools as their numeric value).
	pub fn to_array(self) -> [f32; 4] {
		match self {
			Self::Float(x) => [x, 0.0, 0.0, 0.0],
			Self::Vec2([x, y]) => [x, y, 0.0, 0.0],
			Self::Vec3([x, y, z]) => [x, y, z, 0.0],
			Self::Vec4(v) | Self::Color(v) => v,
			Self::Int(i) => [i as f32, 0.0, 0.0, 0.0],
			Self::Bool(b) => [b as i32 as f32, 0.0, 0.0, 0.0],
		}
	}

	/// The same type with the value taken from `v` (see [`ParamValue::to_array`]).
	pub fn with_array(self, v: [f32; 4]) -> Self {
		match self {
			Self::Float(_) => Self::Float(v[0]),
			Self::Vec2(_) => Self::Vec2([v[0], v[1]]),
			Self::Vec3(_) => Self::Vec3([v[0], v[1], v[2]]),
			Self::Vec4(_) => Self::Vec4(v),
			Self::Color(_) => Self::Color(v),
			Self::Int(_) => Self::Int(v[0].round() as i32),
			Self::Bool(_) => Self::Bool(v[0] != 0.0),
		}
	}

	/// Appends the value's bytes as the shader reads them.
	pub fn write(self, out: &mut Vec<u8>) {
		match self {
			Self::Int(i) => out.extend_from_slice(&i.to_le_bytes()),
			Self::Bool(b) => out.extend_from_slice(&(b as u32).to_le_bytes()),
			_ => {
				let v = self.to_array();
				for x in &v[..self.size() / 4] {
					out.extend_from_slice(&x.to_le_bytes());
				}
			}
		}
	}
}

/// A named value of a post effect or a material that its shaders read.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ShaderParam {
	pub name: String,
	/// Type and default value.
	pub value: ParamValue,
	/// Slider range in the editor.
	#[serde(default)]
	pub range: Option<(f32, f32)>,
}

impl ShaderParam {
	pub fn check_names(params: &[Self]) -> Result<(), String> {
		for (i, p) in params.iter().enumerate() {
			if p.name.is_empty() || params[..i].iter().any(|q| q.name == p.name) {
				return Err(format!("parameter '{}' is unnamed or declared twice", p.name));
			}
		}
		Ok(())
	}

	/// The parameters as the shader reads them: in declaration order, tightly packed.
	pub fn bytes(params: &[Self]) -> Vec<u8> {
		let mut out = Vec::new();
		for p in params {
			p.value.write(&mut out);
		}
		out
	}
}


#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn param_bytes() {
		let mut out = Vec::new();
		for v in [ParamValue::Float(1.0), ParamValue::Vec3([1.0, 2.0, 3.0]), ParamValue::Int(-2), ParamValue::Bool(true)] {
			v.write(&mut out);
		}
		assert_eq!(out.len(), 4 + 12 + 4 + 4);
		assert_eq!(&out[16..20], &(-2i32).to_le_bytes());
		assert_eq!(ParamValue::Int(0).with_array([2.6, 0.0, 0.0, 0.0]), ParamValue::Int(3));
	}
}
