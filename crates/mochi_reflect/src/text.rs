// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


//! Text form of [`Value`], a subset of RON so files stay readable and familiar:
//!
//! - numbers (`1`, `-2.5`, `1e-3`), `true`/`false`, `"strings"`;
//! - `None` (and `Some(x)`, read as `x`), `Entity(123)` for entity ids;
//! - `Variant` for unit enum variants, `Variant(field: value, ...)` for variants with fields;
//! - `(a: 1, b: 2)` for structs, `(1.0, 2.0, 3.0)` for 2–4 component vectors, `[a, b]` for lists;
//! - `{ "key": value }` for maps with string keys, read as structs (component maps in scene files).
//!
//! Comments (`//`, `/* */`) and trailing commas are allowed.


use std::fmt::{self, Write};

use crate::Value;


#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextError {
	pub line: usize,
	pub column: usize,
	pub message: String,
}

impl fmt::Display for TextError {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		write!(f, "{}:{}: {}", self.line, self.column, self.message)
	}
}

impl std::error::Error for TextError {}


/// Writes `value` over several lines, indented with four spaces.
pub fn to_text(value: &Value) -> String {
	to_text_at(value, 0)
}

/// Like [`to_text`], for a value that starts on a line already indented `indent` levels.
pub fn to_text_at(value: &Value, indent: usize) -> String {
	let mut out = String::new();
	write_value(&mut out, value, indent);
	out
}

pub fn from_text(src: &str) -> Result<Value, TextError> {
	let mut p = Parser { src, pos: 0 };
	let value = p.value()?;
	p.skip_ws()?;
	if p.pos < src.len() {
		return Err(p.error("unexpected trailing input"));
	}
	Ok(value)
}

/// Writes a struct as a `{ "key": value }` map; used for maps whose keys are not identifiers.
pub fn map_to_text(entries: &[(String, Value)], indent: usize) -> String {
	let mut out = String::new();
	write_map(&mut out, entries, indent);
	out
}


fn pad(out: &mut String, indent: usize) {
	for _ in 0..indent {
		out.push_str("    ");
	}
}

fn write_float(out: &mut String, v: f64) {
	if !v.is_finite() {
		// RON has no literal for these; clamp so the file still parses.
		let _ = write!(out, "{:?}", if v.is_nan() { 0.0 } else { v.signum() * f64::from(f32::MAX) });
		return;
	}
	let narrow = v as f32;
	if f64::from(narrow) == v {
		let _ = write!(out, "{narrow:?}");
	} else {
		let _ = write!(out, "{v:?}");
	}
}

fn write_string(out: &mut String, s: &str) {
	out.push('"');
	for c in s.chars() {
		match c {
			'"' => out.push_str("\\\""),
			'\\' => out.push_str("\\\\"),
			'\n' => out.push_str("\\n"),
			'\r' => out.push_str("\\r"),
			'\t' => out.push_str("\\t"),
			c if c.is_control() => {
				let _ = write!(out, "\\u{{{:x}}}", c as u32);
			}
			c => out.push(c),
		}
	}
	out.push('"');
}

fn write_floats(out: &mut String, items: &[f32]) {
	out.push('(');
	for (i, v) in items.iter().enumerate() {
		if i > 0 {
			out.push_str(", ");
		}
		write_float(out, f64::from(*v));
	}
	out.push(')');
}

fn is_simple(value: &Value) -> bool {
	match value {
		Value::List(items) => items.is_empty(),
		Value::Struct(fields) | Value::Variant(_, fields) => fields.is_empty(),
		_ => true,
	}
}

/// Values printed on one line when they fit in this many characters.
const INLINE_WIDTH: usize = 80;

/// The value on a single line, if it is short enough.
fn inline(value: &Value) -> Option<String> {
	let fields_inline = |fields: &[(String, Value)]| -> Option<String> {
		let parts: Option<Vec<String>> = fields.iter().map(|(n, v)| Some(format!("{n}: {}", inline(v)?))).collect();
		Some(format!("({})", parts?.join(", ")))
	};
	let text = match value {
		Value::Struct(fields) if fields.iter().all(|(n, _)| is_ident(n)) => fields_inline(fields)?,
		Value::Struct(_) => return None,
		Value::Variant(name, fields) => format!("{name}{}", fields_inline(fields)?),
		Value::List(items) => {
			let parts: Option<Vec<String>> = items.iter().map(inline).collect();
			format!("[{}]", parts?.join(", "))
		}
		other => {
			let mut out = String::new();
			write_value(&mut out, other, 0);
			out
		}
	};
	(text.len() <= INLINE_WIDTH && !text.contains('\n')).then_some(text)
}

fn write_fields(out: &mut String, fields: &[(String, Value)], indent: usize) {
	if let Some(line) = fields.iter().all(|(n, _)| is_ident(n)).then(|| inline(&Value::Struct(fields.to_vec()))).flatten() {
		out.push_str(&line);
		return;
	}
	out.push('(');
	if fields.is_empty() {
		out.push(')');
		return;
	}
	out.push('\n');
	for (name, v) in fields {
		pad(out, indent + 1);
		out.push_str(name);
		out.push_str(": ");
		write_value(out, v, indent + 1);
		out.push_str(",\n");
	}
	pad(out, indent);
	out.push(')');
}

fn write_map(out: &mut String, entries: &[(String, Value)], indent: usize) {
	out.push('{');
	if entries.is_empty() {
		out.push('}');
		return;
	}
	out.push('\n');
	for (name, v) in entries {
		pad(out, indent + 1);
		write_string(out, name);
		out.push_str(": ");
		write_value(out, v, indent + 1);
		out.push_str(",\n");
	}
	pad(out, indent);
	out.push('}');
}

fn write_value(out: &mut String, value: &Value, indent: usize) {
	match value {
		Value::None => out.push_str("None"),
		Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
		Value::Int(i) => {
			let _ = write!(out, "{i}");
		}
		Value::Float(f) => write_float(out, *f),
		Value::String(s) => write_string(out, s),
		Value::Vec2(v) => write_floats(out, v),
		Value::Vec3(v) => write_floats(out, v),
		Value::Vec4(v) => write_floats(out, v),
		Value::Entity(id) => {
			let _ = write!(out, "Entity({id})");
		}
		Value::Enum(name) => out.push_str(name),
		Value::Variant(name, fields) => {
			out.push_str(name);
			write_fields(out, fields, indent);
		}
		Value::List(items) => {
			if let Some(line) = inline(value) {
				out.push_str(&line);
				return;
			}
			if items.iter().all(is_simple) && items.len() <= 8 {
				out.push('[');
				for (i, v) in items.iter().enumerate() {
					if i > 0 {
						out.push_str(", ");
					}
					write_value(out, v, indent);
				}
				out.push(']');
				return;
			}
			out.push_str("[\n");
			for v in items {
				pad(out, indent + 1);
				write_value(out, v, indent + 1);
				out.push_str(",\n");
			}
			pad(out, indent);
			out.push(']');
		}
		Value::Struct(fields) => {
			if fields.iter().all(|(n, _)| is_ident(n)) {
				write_fields(out, fields, indent);
			} else {
				write_map(out, fields, indent);
			}
		}
	}
}

fn is_ident(s: &str) -> bool {
	let mut chars = s.chars();
	chars.next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_') && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}


struct Parser<'a> {
	src: &'a str,
	pos: usize,
}

impl<'a> Parser<'a> {
	fn error(&self, message: impl Into<String>) -> TextError {
		let before = &self.src[..self.pos.min(self.src.len())];
		let line = before.matches('\n').count() + 1;
		let column = before.rfind('\n').map_or(before.len(), |i| before.len() - i - 1) + 1;
		TextError {
			line,
			column,
			message: message.into(),
		}
	}

	fn rest(&self) -> &'a str {
		&self.src[self.pos..]
	}

	fn peek(&self) -> Option<char> {
		self.rest().chars().next()
	}

	fn skip_ws(&mut self) -> Result<(), TextError> {
		loop {
			let rest = self.rest();
			let trimmed = rest.trim_start();
			self.pos += rest.len() - trimmed.len();
			if trimmed.starts_with("//") {
				self.pos += trimmed.find('\n').unwrap_or(trimmed.len());
			} else if trimmed.starts_with("/*") {
				let Some(end) = trimmed.find("*/") else {
					return Err(self.error("unterminated comment"));
				};
				self.pos += end + 2;
			} else {
				return Ok(());
			}
		}
	}

	fn eat(&mut self, c: char) -> Result<bool, TextError> {
		self.skip_ws()?;
		if self.peek() == Some(c) {
			self.pos += c.len_utf8();
			Ok(true)
		} else {
			Ok(false)
		}
	}

	fn expect(&mut self, c: char) -> Result<(), TextError> {
		if self.eat(c)? { Ok(()) } else { Err(self.error(format!("expected `{c}`"))) }
	}

	fn ident(&mut self) -> Option<&'a str> {
		let rest = self.rest();
		let len = rest.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).unwrap_or(rest.len());
		if len == 0 || rest.starts_with(|c: char| c.is_ascii_digit()) {
			return None;
		}
		let start = self.pos;
		self.pos += len;
		Some(&self.src[start..start + len])
	}

	fn value(&mut self) -> Result<Value, TextError> {
		self.skip_ws()?;
		match self.peek() {
			None => Err(self.error("unexpected end of input")),
			Some('"') => self.string().map(Value::String),
			Some('[') => self.list(),
			Some('{') => self.map(),
			Some('(') => self.tuple_or_struct(),
			Some(c) if c == '-' || c == '+' || c == '.' || c.is_ascii_digit() => self.number(),
			Some(_) => {
				let start = self.pos;
				let Some(name) = self.ident().map(str::to_string) else {
					return Err(self.error("unexpected character"));
				};
				match name.as_str() {
					"true" => return Ok(Value::Bool(true)),
					"false" => return Ok(Value::Bool(false)),
					"None" => return Ok(Value::None),
					"inf" | "NaN" => {
						self.pos = start;
						return Err(self.error("non-finite numbers are not supported"));
					}
					_ => {}
				}
				self.skip_ws()?;
				if self.peek() != Some('(') {
					return Ok(Value::Enum(name));
				}
				match name.as_str() {
					"Some" => {
						self.expect('(')?;
						let inner = self.value()?;
						self.eat(',')?;
						self.expect(')')?;
						Ok(inner)
					}
					"Entity" => {
						self.expect('(')?;
						self.skip_ws()?;
						let at = self.pos;
						let digits = self.rest().find(|c: char| !c.is_ascii_digit()).unwrap_or(self.rest().len());
						let id = self.rest()[..digits].parse::<u64>().map_err(|_| {
							self.pos = at;
							self.error("expected an entity id")
						});
						let id = id?;
						self.pos += digits;
						self.expect(')')?;
						Ok(Value::Entity(id))
					}
					_ => match self.tuple_or_struct()? {
						Value::Struct(fields) => Ok(Value::Variant(name, fields)),
						_ => Err(self.error(format!("variant `{name}` must have named fields"))),
					},
				}
			}
		}
	}

	fn number(&mut self) -> Result<Value, TextError> {
		let rest = self.rest();
		let len = rest
			.char_indices()
			.find(|&(i, c)| {
				!(c.is_ascii_digit()
					|| c == '.' || c == '_'
					|| c == 'e' || c == 'E'
					|| ((c == '-' || c == '+') && (i == 0 || matches!(rest.as_bytes()[i - 1], b'e' | b'E'))))
			})
			.map_or(rest.len(), |(i, _)| i);
		let text: String = rest[..len].chars().filter(|&c| c != '_').collect();
		let value = if text.contains(['.', 'e', 'E']) {
			text.parse::<f64>().map(Value::Float).ok()
		} else {
			text.parse::<i64>().map(Value::Int).ok()
		};
		let Some(value) = value else {
			return Err(self.error(format!("invalid number `{text}`")));
		};
		self.pos += len;
		Ok(value)
	}

	fn string(&mut self) -> Result<String, TextError> {
		self.expect('"')?;
		let mut out = String::new();
		loop {
			let Some(c) = self.peek() else {
				return Err(self.error("unterminated string"));
			};
			self.pos += c.len_utf8();
			match c {
				'"' => return Ok(out),
				'\\' => {
					let Some(e) = self.peek() else {
						return Err(self.error("unterminated string"));
					};
					self.pos += e.len_utf8();
					match e {
						'n' => out.push('\n'),
						'r' => out.push('\r'),
						't' => out.push('\t'),
						'0' => out.push('\0'),
						'"' | '\\' | '\'' => out.push(e),
						'u' => {
							self.expect('{')?;
							let end = self.rest().find('}').ok_or_else(|| self.error("unterminated escape"))?;
							let code = u32::from_str_radix(&self.rest()[..end], 16).ok().and_then(char::from_u32);
							let Some(code) = code else {
								return Err(self.error("invalid unicode escape"));
							};
							out.push(code);
							self.pos += end + 1;
						}
						_ => return Err(self.error(format!("unknown escape `\\{e}`"))),
					}
				}
				c => out.push(c),
			}
		}
	}

	fn list(&mut self) -> Result<Value, TextError> {
		self.expect('[')?;
		let mut items = Vec::new();
		while !self.eat(']')? {
			items.push(self.value()?);
			if !self.eat(',')? {
				self.expect(']')?;
				break;
			}
		}
		Ok(Value::List(items))
	}

	fn map(&mut self) -> Result<Value, TextError> {
		self.expect('{')?;
		let mut fields = Vec::new();
		while !self.eat('}')? {
			self.skip_ws()?;
			let key = if self.peek() == Some('"') {
				self.string()?
			} else {
				self.ident().map(str::to_string).ok_or_else(|| self.error("expected a key"))?
			};
			self.expect(':')?;
			fields.push((key, self.value()?));
			if !self.eat(',')? {
				self.expect('}')?;
				break;
			}
		}
		Ok(Value::Struct(fields))
	}

	/// `(a: 1)` is a struct, `(1, 2, 3)` a vector (or a list when not all numbers), `()` an empty struct.
	fn tuple_or_struct(&mut self) -> Result<Value, TextError> {
		self.expect('(')?;
		self.skip_ws()?;
		let save = self.pos;
		let named = self.ident().is_some() && {
			let named = self.eat(':')?;
			self.pos = save;
			named
		};
		self.pos = save;

		if named {
			let mut fields = Vec::new();
			while !self.eat(')')? {
				self.skip_ws()?;
				let name = self.ident().map(str::to_string).ok_or_else(|| self.error("expected a field name"))?;
				self.expect(':')?;
				fields.push((name, self.value()?));
				if !self.eat(',')? {
					self.expect(')')?;
					break;
				}
			}
			return Ok(Value::Struct(fields));
		}

		let mut items = Vec::new();
		while !self.eat(')')? {
			items.push(self.value()?);
			if !self.eat(',')? {
				self.expect(')')?;
				break;
			}
		}
		let numbers: Option<Vec<f32>> = items
			.iter()
			.map(|v| match v {
				Value::Float(f) => Some(*f as f32),
				Value::Int(i) => Some(*i as f32),
				_ => None,
			})
			.collect();
		Ok(match (numbers, items.len()) {
			(_, 0) => Value::Struct(Vec::new()),
			(Some(n), 2) => Value::Vec2([n[0], n[1]]),
			(Some(n), 3) => Value::Vec3([n[0], n[1], n[2]]),
			(Some(n), 4) => Value::Vec4([n[0], n[1], n[2], n[3]]),
			_ => Value::List(items),
		})
	}
}
