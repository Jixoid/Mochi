// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın
//! Colours for source code from its words alone; a language server refines them.


use std::ops::Range;

use nimbus::math::Color;
use nimbus::ext::code::CodeSpan;


#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Language {
	Qw,
	Ron,
	Plain,
}

impl Language {
	pub fn of(path: &str) -> Self {
		match path.rsplit('.').next() {
			Some("qw") => Self::Qw,
			Some("ron") => Self::Ron,
			_ => Self::Plain,
		}
	}

	pub fn line_comment(self) -> &'static str {
		if self == Self::Plain { "" } else { "//" }
	}
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Token {
	Keyword,
	Type,
	Function,
	Field,
	Parameter,
	Constant,
	Module,
	Attribute,
	String,
	Number,
	Comment,
}

impl Token {
	pub fn color(self, is_dark: bool) -> Color<f32> {
		let (chroma, hue) = match self {
			Self::Keyword => (0.13, 330.0),
			Self::Type => (0.11, 85.0),
			Self::Function => (0.11, 250.0),
			Self::Field => (0.08, 200.0),
			Self::Parameter => (0.10, 45.0),
			Self::Constant | Self::Number => (0.12, 55.0),
			Self::Module => (0.08, 170.0),
			Self::Attribute => (0.10, 300.0),
			Self::String => (0.12, 140.0),
			Self::Comment => (0.015, 90.0),
		};
		let light = match (is_dark, self) {
			(true, Self::Comment) => 0.58,
			(true, _) => 0.80,
			(false, Self::Comment) => 0.56,
			(false, _) => 0.46,
		};
		Color::from_oklch(light, chroma, hue)
	}

	pub fn span(self, range: Range<usize>, is_dark: bool) -> CodeSpan {
		CodeSpan { range, color: self.color(is_dark).into(), is_text: matches!(self, Self::String | Self::Comment) }
	}
}

const QW_WORDS: &[&str] = &[
	"if", "else", "match", "loop", "while", "for", "in", "ret", "break", "continue", "as", "unsafe", "relaxed", "volatile", "unreachable",
	"fun", "prop", "task", "let", "var", "using", "type", "struct", "dyn", "trait", "enum", "variant", "flags", "impl", "generic", "mod",
	"use", "reqs", "move", "mut", "uniq", "self", "Self", "pub", "priv", "prot", "crate", "super",
];
const QW_TYPES: &[&str] = &[
	"i8", "i16", "i32", "i64", "i128", "isize", "u8", "u16", "u32", "u64", "u128", "usize", "f16", "f32", "f64", "bool", "char", "str", "never",
	"vec2", "vec3", "vec4", "mat3", "mat4",
];

/// The parts of `text` that have a colour, in order.
pub fn tokens(text: &str, language: Language) -> Vec<(Range<usize>, Token)> {
	if language == Language::Plain {
		return Vec::new();
	}
	let bytes = text.as_bytes();
	let mut found = Vec::new();
	let mut at = 0;
	while at < bytes.len() {
		let start = at;
		let token = match bytes[at] {
			b'/' if bytes[at..].starts_with(b"//") => {
				at = text[at..].find('\n').map_or(text.len(), |i| at + i);
				Some(Token::Comment)
			}
			b'/' if bytes[at..].starts_with(b"/*") => {
				at = block_comment_end(bytes, at);
				Some(Token::Comment)
			}
			b'"' => {
				at = quote_end(bytes, at);
				Some(Token::String)
			}
			b'\'' => {
				at = char_end(text, at);
				(at > start + 1).then_some(Token::String)
			}
			b'!' if language == Language::Qw && bytes.get(at + 1) == Some(&b'[') => {
				at = attribute_end(bytes, at + 1);
				Some(Token::Attribute)
			}
			b'0'..=b'9' => {
				at = number_end(bytes, at);
				Some(Token::Number)
			}
			b if is_word(b) => {
				at += bytes[at..].iter().take_while(|b| is_word(**b)).count();
				word_token(text, start..at, language)
			}
			_ => {
				at += 1;
				None
			}
		};
		if let Some(token) = token {
			found.push((start..at, token));
		}
	}
	found
}

pub fn spans(text: &str, language: Language, is_dark: bool) -> Vec<CodeSpan> {
	tokens(text, language).into_iter().map(|(range, token)| token.span(range, is_dark)).collect()
}

fn is_word(b: u8) -> bool {
	b.is_ascii_alphanumeric() || b == b'_' || b >= 0x80
}

fn word_token(text: &str, range: Range<usize>, language: Language) -> Option<Token> {
	let (word, after) = (&text[range.clone()], text[range.end..].trim_start_matches([' ', '\t']));
	if matches!(word, "true" | "false") {
		return Some(Token::Constant);
	}
	let is_upper = word.starts_with(|c: char| c.is_uppercase());
	if language == Language::Ron {
		return match after.as_bytes().first() {
			Some(b':') => Some(Token::Field),
			_ if is_upper => Some(Token::Type),
			_ => None,
		};
	}
	if QW_WORDS.contains(&word) {
		return Some(Token::Keyword);
	}
	if QW_TYPES.contains(&word) {
		return Some(Token::Type);
	}
	if after.starts_with('(') {
		return Some(Token::Function);
	}
	if after.starts_with("::") && !is_upper && !after.starts_with("::<") {
		return Some(Token::Module);
	}
	if is_upper {
		let is_constant = word.len() > 1 && !word.contains(|c: char| c.is_lowercase());
		return Some(if is_constant { Token::Constant } else { Token::Type });
	}
	text[..range.start].ends_with('.').then_some(Token::Field)
}

fn block_comment_end(bytes: &[u8], start: usize) -> usize {
	let (mut at, mut depth) = (start, 0);
	while at < bytes.len() {
		if bytes[at..].starts_with(b"/*") {
			(at, depth) = (at + 2, depth + 1);
		} else if bytes[at..].starts_with(b"*/") {
			(at, depth) = (at + 2, depth - 1);
			if depth == 0 {
				return at;
			}
		} else {
			at += 1;
		}
	}
	bytes.len()
}

fn quote_end(bytes: &[u8], start: usize) -> usize {
	let mut at = start + 1;
	while at < bytes.len() {
		match bytes[at] {
			b'\\' => at += 2,
			b'"' => return at + 1,
			_ => at += 1,
		}
	}
	bytes.len()
}

/// Behind a character such as `'a'` or `'\n'`; only the quote if it is none.
fn char_end(text: &str, start: usize) -> usize {
	let rest = &text[start + 1..];
	let mut chars = rest.char_indices();
	let escaped = rest.starts_with('\\');
	if escaped {
		let end = rest[1..].char_indices().skip(1).find(|(_, c)| matches!(c, '\'' | '\n'));
		return match end {
			Some((i, '\'')) => start + 1 + 1 + i + 1,
			_ => start + 1,
		};
	}
	chars.next();
	match chars.next() {
		Some((i, '\'')) => start + 1 + i + 1,
		_ => start + 1,
	}
}

fn attribute_end(bytes: &[u8], start: usize) -> usize {
	let (mut at, mut depth) = (start, 0);
	while at < bytes.len() {
		match bytes[at] {
			b'[' => depth += 1,
			b']' if depth == 1 => return at + 1,
			b']' => depth -= 1,
			b'"' => {
				at = quote_end(bytes, at);
				continue;
			}
			b'\n' => return at,
			_ => {}
		}
		at += 1;
	}
	bytes.len()
}

fn number_end(bytes: &[u8], start: usize) -> usize {
	let mut at = start;
	while at < bytes.len() {
		let after_dot = bytes.get(at + 1).is_some_and(u8::is_ascii_digit);
		if bytes[at].is_ascii_alphanumeric() || bytes[at] == b'_' || (bytes[at] == b'.' && after_dot) {
			at += 1;
		} else {
			break;
		}
	}
	at
}


#[cfg(test)]
mod tests {
	use super::*;

	fn shown(text: &str, language: Language) -> Vec<(&str, Token)> {
		tokens(text, language).into_iter().map(|(r, t)| (&text[r], t)).collect()
	}

	#[test]
	fn qw() {
		use Token::*;
		let text = "![C, export]\npub fun şu(a: f32) { a.b = MAX * 0.5; core::x(\"//\\\"\", '\\'', 'ğ'); } /* /* */ */ 0..4 // end";
		let expected = [
			("![C, export]", Attribute), ("pub", Keyword), ("fun", Keyword), ("şu", Function), ("f32", Type), ("b", Field), ("MAX", Constant),
			("0.5", Number), ("core", Module), ("x", Function), ("\"//\\\"\"", String), ("'\\''", String), ("'ğ'", String),
			("/* /* */ */", Comment), ("0", Number), ("4", Number), ("// end", Comment),
		];
		assert_eq!(shown(text, Language::Qw), expected);
	}

	#[test]
	fn ron_and_open_ends() {
		use Token::*;
		let text = "Tilemap(rows: [true, 1.5], name: \"a";
		let expected = [("Tilemap", Type), ("rows", Field), ("true", Constant), ("1.5", Number), ("name", Field), ("\"a", String)];
		assert_eq!(shown(text, Language::Ron), expected);
		for text in ["'", "'\\", "\"\\", "/*", "![", "![\"", "'ğ"] {
			assert!(tokens(text, Language::Qw).iter().all(|(r, _)| r.end <= text.len()), "{text}");
		}
		assert!(tokens("fun x", Language::Plain).is_empty());
	}
}
