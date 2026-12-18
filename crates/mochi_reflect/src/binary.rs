// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


//! Compact, self-describing binary form of [`Value`] for cooked files: a tag byte per value, LEB128 lengths and
//! integers, little-endian floats.


use std::fmt;

use crate::Value;


#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecodeError {
	pub offset: usize,
	pub message: &'static str,
}

impl fmt::Display for DecodeError {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		write!(f, "invalid value data at byte {}: {}", self.offset, self.message)
	}
}

impl std::error::Error for DecodeError {}


const NONE: u8 = 0;
const FALSE: u8 = 1;
const TRUE: u8 = 2;
const INT: u8 = 3;
const FLOAT32: u8 = 4;
const FLOAT64: u8 = 5;
const STRING: u8 = 6;
const VEC2: u8 = 7;
const VEC3: u8 = 8;
const VEC4: u8 = 9;
const ENTITY: u8 = 10;
const ENUM: u8 = 11;
const VARIANT: u8 = 12;
const LIST: u8 = 13;
const STRUCT: u8 = 14;


pub fn encode(value: &Value, out: &mut Vec<u8>) {
	match value {
		Value::None => out.push(NONE),
		Value::Bool(b) => out.push(if *b { TRUE } else { FALSE }),
		Value::Int(i) => {
			out.push(INT);
			write_uleb(out, ((*i << 1) ^ (*i >> 63)) as u64);
		}
		Value::Float(f) => {
			let narrow = *f as f32;
			if f64::from(narrow) == *f || f.is_nan() {
				out.push(FLOAT32);
				out.extend_from_slice(&narrow.to_le_bytes());
			} else {
				out.push(FLOAT64);
				out.extend_from_slice(&f.to_le_bytes());
			}
		}
		Value::String(s) => {
			out.push(STRING);
			write_str(out, s);
		}
		Value::Vec2(v) => write_floats(out, VEC2, v),
		Value::Vec3(v) => write_floats(out, VEC3, v),
		Value::Vec4(v) => write_floats(out, VEC4, v),
		Value::Entity(id) => {
			out.push(ENTITY);
			out.extend_from_slice(&id.to_le_bytes());
		}
		Value::Enum(name) => {
			out.push(ENUM);
			write_str(out, name);
		}
		Value::Variant(name, fields) => {
			out.push(VARIANT);
			write_str(out, name);
			write_fields(out, fields);
		}
		Value::List(items) => {
			out.push(LIST);
			write_uleb(out, items.len() as u64);
			for v in items {
				encode(v, out);
			}
		}
		Value::Struct(fields) => {
			out.push(STRUCT);
			write_fields(out, fields);
		}
	}
}

pub fn to_bytes(value: &Value) -> Vec<u8> {
	let mut out = Vec::new();
	encode(value, &mut out);
	out
}

/// Decodes one value from the start of `data`; returns it and the number of bytes read.
pub fn decode(data: &[u8]) -> Result<(Value, usize), DecodeError> {
	let mut r = Reader { data, pos: 0 };
	let value = r.value(0)?;
	Ok((value, r.pos))
}


fn write_uleb(out: &mut Vec<u8>, mut v: u64) {
	loop {
		let byte = (v & 0x7f) as u8;
		v >>= 7;
		if v == 0 {
			out.push(byte);
			return;
		}
		out.push(byte | 0x80);
	}
}

fn write_str(out: &mut Vec<u8>, s: &str) {
	write_uleb(out, s.len() as u64);
	out.extend_from_slice(s.as_bytes());
}

fn write_floats(out: &mut Vec<u8>, tag: u8, v: &[f32]) {
	out.push(tag);
	for f in v {
		out.extend_from_slice(&f.to_le_bytes());
	}
}

fn write_fields(out: &mut Vec<u8>, fields: &[(String, Value)]) {
	write_uleb(out, fields.len() as u64);
	for (name, v) in fields {
		write_str(out, name);
		encode(v, out);
	}
}


/// Deeper nesting is rejected so corrupt data cannot overflow the stack.
const MAX_DEPTH: usize = 128;

struct Reader<'a> {
	data: &'a [u8],
	pos: usize,
}

impl Reader<'_> {
	fn error(&self, message: &'static str) -> DecodeError {
		DecodeError { offset: self.pos, message }
	}

	fn bytes(&mut self, n: usize) -> Result<&[u8], DecodeError> {
		let end = self.pos.checked_add(n).filter(|&e| e <= self.data.len()).ok_or_else(|| self.error("unexpected end"))?;
		let s = &self.data[self.pos..end];
		self.pos = end;
		Ok(s)
	}

	fn byte(&mut self) -> Result<u8, DecodeError> {
		Ok(self.bytes(1)?[0])
	}

	fn uleb(&mut self) -> Result<u64, DecodeError> {
		let mut v = 0u64;
		for shift in (0..64).step_by(7) {
			let b = self.byte()?;
			v |= u64::from(b & 0x7f) << shift;
			if b & 0x80 == 0 {
				return Ok(v);
			}
		}
		Err(self.error("integer too long"))
	}

	fn len(&mut self) -> Result<usize, DecodeError> {
		let n = self.uleb()?;
		usize::try_from(n).ok().filter(|&n| n <= self.data.len() - self.pos).ok_or_else(|| self.error("length too large"))
	}

	fn string(&mut self) -> Result<String, DecodeError> {
		let n = self.len()?;
		let at = self.pos;
		String::from_utf8(self.bytes(n)?.to_vec()).map_err(|_| DecodeError {
			offset: at,
			message: "invalid UTF-8",
		})
	}

	fn f32(&mut self) -> Result<f32, DecodeError> {
		Ok(f32::from_le_bytes(self.bytes(4)?.try_into().expect("4 bytes")))
	}

	fn floats<const N: usize>(&mut self) -> Result<[f32; N], DecodeError> {
		let mut out = [0.0; N];
		for v in &mut out {
			*v = self.f32()?;
		}
		Ok(out)
	}

	fn fields(&mut self, depth: usize) -> Result<Vec<(String, Value)>, DecodeError> {
		let n = self.len()?;
		let mut fields = Vec::with_capacity(n);
		for _ in 0..n {
			let name = self.string()?;
			fields.push((name, self.value(depth + 1)?));
		}
		Ok(fields)
	}

	fn value(&mut self, depth: usize) -> Result<Value, DecodeError> {
		if depth > MAX_DEPTH {
			return Err(self.error("nesting too deep"));
		}
		Ok(match self.byte()? {
			NONE => Value::None,
			FALSE => Value::Bool(false),
			TRUE => Value::Bool(true),
			INT => {
				let z = self.uleb()?;
				Value::Int(((z >> 1) as i64) ^ -((z & 1) as i64))
			}
			FLOAT32 => Value::Float(f64::from(self.f32()?)),
			FLOAT64 => Value::Float(f64::from_le_bytes(self.bytes(8)?.try_into().expect("8 bytes"))),
			STRING => Value::String(self.string()?),
			VEC2 => Value::Vec2(self.floats()?),
			VEC3 => Value::Vec3(self.floats()?),
			VEC4 => Value::Vec4(self.floats()?),
			ENTITY => Value::Entity(u64::from_le_bytes(self.bytes(8)?.try_into().expect("8 bytes"))),
			ENUM => Value::Enum(self.string()?),
			VARIANT => {
				let name = self.string()?;
				Value::Variant(name, self.fields(depth)?)
			}
			LIST => {
				let n = self.len()?;
				let mut items = Vec::with_capacity(n);
				for _ in 0..n {
					items.push(self.value(depth + 1)?);
				}
				Value::List(items)
			}
			STRUCT => Value::Struct(self.fields(depth)?),
			_ => {
				self.pos -= 1;
				return Err(self.error("unknown value tag"));
			}
		})
	}
}
