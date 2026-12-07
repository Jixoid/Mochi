// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with QW. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use std::path::Path;


#[derive(Clone, Debug, PartialEq)]
pub enum ReflectedValue {
	Float(f32),
	Int(i64),
	Bool(bool),
	String(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct ReflectedProperty {
	pub name: String,
	pub type_name: String,
	pub is_mutable: bool,
	pub default_value: ReflectedValue,
}

pub fn reflect_qw_properties(source: &str) -> Vec<ReflectedProperty> {
	let mut props = Vec::new();
	let mut brace_depth: usize = 0;

	for raw_line in source.lines() {
		// Strip single-line comments before tracking braces / parsing
		let code = raw_line.split("//").next().unwrap_or("").trim();
		let depth_before = brace_depth;

		for ch in code.chars() {
			match ch {
				'{' => brace_depth += 1,
				'}' => brace_depth = brace_depth.saturating_sub(1),
				_ => {}
			}
		}

		// Only reflect top-level declarations (outside `fun ... { ... }` bodies)
		if depth_before != 0 || code.is_empty() {
			continue;
		}

		let line = code.trim_end_matches(';').trim();
		let after_vis = line.strip_prefix("pub ").map(str::trim_start).unwrap_or(line);

		let (is_mutable, rest) = if let Some(r) = after_vis.strip_prefix("var ") {
			(true, r.trim())
		} else if let Some(r) = after_vis.strip_prefix("let ") {
			(false, r.trim())
		} else {
			continue;
		};

		let Some((lhs, rhs)) = rest.split_once('=') else { continue };
		let Some((name_part, type_part)) = lhs.split_once(':') else { continue };
		let name = name_part.trim();
		let type_name = type_part.trim();
		let val_str = rhs.trim();
		if name.is_empty() || type_name.is_empty() {
			continue;
		}

		let default_value = match type_name {
			"f32" | "f64" => match val_str.parse::<f32>() {
				Ok(v) => ReflectedValue::Float(v),
				Err(_) => continue,
			},
			"i32" | "i64" | "u32" | "u64" => match val_str.parse::<i64>() {
				Ok(v) => ReflectedValue::Int(v),
				Err(_) => continue,
			},
			"bool" => match val_str {
				"true" => ReflectedValue::Bool(true),
				"false" => ReflectedValue::Bool(false),
				_ => continue,
			},
			"string" => {
				let unquoted = val_str
					.strip_prefix('"')
					.and_then(|s| s.strip_suffix('"'))
					.unwrap_or(val_str);
				ReflectedValue::String(unquoted.to_string())
			}
			_ => continue,
		};

		props.push(ReflectedProperty {
			name: name.to_string(),
			type_name: type_name.to_string(),
			is_mutable,
			default_value,
		});
	}
	props
}

pub fn reflect_qw_file(path: &Path) -> Vec<ReflectedProperty> {
	let Ok(src) = std::fs::read_to_string(path) else {
		return Vec::new();
	};
	reflect_qw_properties(&src)
}


#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn reflects_top_level_qw_let_and_var_properties() {
		let src = r#"
			use mochi::*;

			pub var move_speed: f32 = 6.5;
			var max_jumps: i32 = 2;
			pub let can_sprint: bool = true;
			let tag: string = "Hero";

			![C, export]
			pub fun on_update(entity: u64, dt: f32) {
				var local_speed: f32 = 1.0;
				let local_flag: bool = false;
			}
		"#;
		let props = reflect_qw_properties(src);
		assert_eq!(props.len(), 4);
		assert_eq!(props[0].name, "move_speed");
		assert!(props[0].is_mutable);
		assert_eq!(props[0].default_value, ReflectedValue::Float(6.5));
		assert_eq!(props[1].name, "max_jumps");
		assert!(props[1].is_mutable);
		assert_eq!(props[1].default_value, ReflectedValue::Int(2));
		assert_eq!(props[2].name, "can_sprint");
		assert!(!props[2].is_mutable);
		assert_eq!(props[2].default_value, ReflectedValue::Bool(true));
		assert_eq!(props[3].name, "tag");
		assert!(!props[3].is_mutable);
		assert_eq!(props[3].default_value, ReflectedValue::String("Hero".into()));
	}
}
