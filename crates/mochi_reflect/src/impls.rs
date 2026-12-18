// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use mochi_math::{Color, Quat, Transform, Vec2, Vec3, Vec4};

use crate::{FieldAttrs, FieldInfo, Reflect, ReflectError, StructInfo, TypeInfo, Value};


impl Reflect for bool {
	fn type_info() -> TypeInfo {
		TypeInfo::Bool
	}

	fn to_value(&self) -> Value {
		Value::Bool(*self)
	}

	fn from_value(value: &Value) -> Result<Self, ReflectError> {
		match value {
			Value::Bool(b) => Ok(*b),
			other => Err(ReflectError::mismatch("bool", other)),
		}
	}
}

macro_rules! reflect_int {
	($($t:ty),*) => {$(
		impl Reflect for $t {
			fn type_info() -> TypeInfo {
				TypeInfo::Int {
					min: i64::try_from(<$t>::MIN).unwrap_or(i64::MIN),
					max: i64::try_from(<$t>::MAX).unwrap_or(i64::MAX),
				}
			}

			fn to_value(&self) -> Value {
				Value::Int(i64::try_from(*self).unwrap_or(i64::MAX))
			}

			fn from_value(value: &Value) -> Result<Self, ReflectError> {
				let Value::Int(v) = value else {
					return Err(ReflectError::mismatch("int", value));
				};
				<$t>::try_from(*v).map_err(|_| {
					let TypeInfo::Int { min, max } = Self::type_info() else { unreachable!() };
					ReflectError::OutOfRange { value: *v, min, max }
				})
			}
		}
	)*};
}

reflect_int!(i8, i16, i32, i64, u8, u16, u32, u64, usize);

macro_rules! reflect_float {
	($($t:ty),*) => {$(
		impl Reflect for $t {
			fn type_info() -> TypeInfo {
				TypeInfo::Float
			}

			fn to_value(&self) -> Value {
				Value::Float(*self as f64)
			}

			fn from_value(value: &Value) -> Result<Self, ReflectError> {
				match value {
					Value::Float(v) => Ok(*v as $t),
					Value::Int(v) => Ok(*v as $t),
					other => Err(ReflectError::mismatch("float", other)),
				}
			}
		}
	)*};
}

reflect_float!(f32, f64);

impl Reflect for String {
	fn type_info() -> TypeInfo {
		TypeInfo::String
	}

	fn to_value(&self) -> Value {
		Value::String(self.clone())
	}

	fn from_value(value: &Value) -> Result<Self, ReflectError> {
		match value {
			Value::String(s) => Ok(s.clone()),
			other => Err(ReflectError::mismatch("string", other)),
		}
	}
}

impl<T: Reflect> Reflect for Option<T> {
	fn type_info() -> TypeInfo {
		TypeInfo::Option(Box::new(T::type_info()))
	}

	fn to_value(&self) -> Value {
		self.as_ref().map_or(Value::None, T::to_value)
	}

	fn from_value(value: &Value) -> Result<Self, ReflectError> {
		match value {
			Value::None => Ok(None),
			other => T::from_value(other).map(Some),
		}
	}

	fn apply(&mut self, value: &Value) -> Result<(), ReflectError> {
		match (value, self.as_mut()) {
			(Value::None, _) => *self = None,
			(value, Some(inner)) => inner.apply(value)?,
			(value, None) => *self = Some(T::from_value(value)?),
		}
		Ok(())
	}
}

impl<T: Reflect> Reflect for Vec<T> {
	fn type_info() -> TypeInfo {
		TypeInfo::List(Box::new(T::type_info()))
	}

	fn to_value(&self) -> Value {
		Value::List(self.iter().map(T::to_value).collect())
	}

	fn from_value(value: &Value) -> Result<Self, ReflectError> {
		let Value::List(items) = value else {
			return Err(ReflectError::mismatch("list", value));
		};
		items
			.iter()
			.enumerate()
			.map(|(i, v)| T::from_value(v).map_err(|e| e.in_field(&i.to_string())))
			.collect()
	}
}


macro_rules! reflect_array {
	($n:literal, $variant:ident, $info:ident) => {
		impl Reflect for [f32; $n] {
			fn type_info() -> TypeInfo {
				TypeInfo::$info
			}

			fn to_value(&self) -> Value {
				Value::$variant(*self)
			}

			fn from_value(value: &Value) -> Result<Self, ReflectError> {
				match value {
					Value::$variant(v) => Ok(*v),
					other => Err(ReflectError::mismatch(stringify!($info), other)),
				}
			}
		}
	};
}

reflect_array!(2, Vec2, Vec2);
reflect_array!(3, Vec3, Vec3);
reflect_array!(4, Vec4, Vec4);

impl Reflect for [f32; 8] {
	fn type_info() -> TypeInfo {
		TypeInfo::List(Box::new(TypeInfo::Float))
	}

	fn to_value(&self) -> Value {
		Value::List(self.iter().map(|v| Value::Float(f64::from(*v))).collect())
	}

	fn from_value(value: &Value) -> Result<Self, ReflectError> {
		let items = Vec::<f32>::from_value(value)?;
		let mut out = [0.0; 8];
		for (o, v) in out.iter_mut().zip(items) {
			*o = v;
		}
		Ok(out)
	}
}

impl Reflect for Vec2<f32> {
	fn type_info() -> TypeInfo {
		TypeInfo::Vec2
	}

	fn to_value(&self) -> Value {
		Value::Vec2([self.x, self.y])
	}

	fn from_value(value: &Value) -> Result<Self, ReflectError> {
		<[f32; 2]>::from_value(value).map(|[x, y]| Vec2::new(x, y))
	}
}

impl Reflect for Vec3<f32> {
	fn type_info() -> TypeInfo {
		TypeInfo::Vec3
	}

	fn to_value(&self) -> Value {
		Value::Vec3([self.x, self.y, self.z])
	}

	fn from_value(value: &Value) -> Result<Self, ReflectError> {
		<[f32; 3]>::from_value(value).map(|[x, y, z]| Vec3::new(x, y, z))
	}
}

impl Reflect for Vec4<f32> {
	fn type_info() -> TypeInfo {
		TypeInfo::Vec4
	}

	fn to_value(&self) -> Value {
		Value::Vec4([self.x, self.y, self.z, self.w])
	}

	fn from_value(value: &Value) -> Result<Self, ReflectError> {
		<[f32; 4]>::from_value(value).map(|[x, y, z, w]| Vec4::new(x, y, z, w))
	}
}

impl Reflect for Quat<f32> {
	fn type_info() -> TypeInfo {
		TypeInfo::Quat
	}

	fn to_value(&self) -> Value {
		Value::Vec4([self.x, self.y, self.z, self.w])
	}

	fn from_value(value: &Value) -> Result<Self, ReflectError> {
		<[f32; 4]>::from_value(value).map(|[x, y, z, w]| Quat { x, y, z, w })
	}
}

impl Reflect for Color<f32> {
	fn type_info() -> TypeInfo {
		TypeInfo::Color
	}

	fn to_value(&self) -> Value {
		Value::Vec4([self.r, self.g, self.b, self.a])
	}

	fn from_value(value: &Value) -> Result<Self, ReflectError> {
		<[f32; 4]>::from_value(value).map(|[r, g, b, a]| Color { r, g, b, a })
	}
}

impl Reflect for Transform<f32> {
	fn type_info() -> TypeInfo {
		let field = |name, ty| FieldInfo {
			name,
			ty,
			attrs: FieldAttrs::default(),
		};
		TypeInfo::Struct(StructInfo {
			name: "Transform",
			doc: None,
			fields: vec![
				field("translation", TypeInfo::Vec3),
				field("rotation", TypeInfo::Quat),
				field("scale", TypeInfo::Vec3),
			],
		})
	}

	fn to_value(&self) -> Value {
		Value::Struct(vec![
			("translation".into(), self.translation.to_value()),
			("rotation".into(), self.rotation.to_value()),
			("scale".into(), self.scale.to_value()),
		])
	}

	fn from_value(value: &Value) -> Result<Self, ReflectError> {
		let mut t = Transform::IDENTITY;
		t.apply(value)?;
		Ok(t)
	}

	fn apply(&mut self, value: &Value) -> Result<(), ReflectError> {
		let Value::Struct(entries) = value else {
			return Err(ReflectError::mismatch("struct", value));
		};
		for (name, value) in entries {
			match name.as_str() {
				"translation" => self.translation.apply(value).map_err(|e| e.in_field("translation"))?,
				"rotation" => self.rotation.apply(value).map_err(|e| e.in_field("rotation"))?,
				"scale" => self.scale.apply(value).map_err(|e| e.in_field("scale"))?,
				_ => {}
			}
		}
		Ok(())
	}
}
