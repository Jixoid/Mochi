// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};


/// How far a stick or trigger must go to count as pressed.
pub(crate) const PRESS_POINT: f32 = 0.5;

const KEYS: &[(&str, u32)] = &[
	("Backspace", 8),
	("Tab", 9),
	("Enter", 13),
	("Shift", 16),
	("Ctrl", 17),
	("Alt", 18),
	("Escape", 27),
	("Space", 32),
	("Left", 37),
	("Up", 38),
	("Right", 39),
	("Down", 40),
];

const MOUSE: &[(&str, u8)] = &[("Left", 0), ("Right", 1), ("Middle", 2), ("Back", 3), ("Forward", 4)];

const PAD: [(&str, PadInput); PadInput::COUNT] = [
	("South", PadInput::South),
	("East", PadInput::East),
	("West", PadInput::West),
	("North", PadInput::North),
	("L1", PadInput::L1),
	("R1", PadInput::R1),
	("L2", PadInput::L2),
	("R2", PadInput::R2),
	("L3", PadInput::L3),
	("R3", PadInput::R3),
	("Select", PadInput::Select),
	("Start", PadInput::Start),
	("Up", PadInput::Up),
	("Down", PadInput::Down),
	("Left", PadInput::Left),
	("Right", PadInput::Right),
	("LeftStick Up", PadInput::LeftStickUp),
	("LeftStick Down", PadInput::LeftStickDown),
	("LeftStick Left", PadInput::LeftStickLeft),
	("LeftStick Right", PadInput::LeftStickRight),
	("RightStick Up", PadInput::RightStickUp),
	("RightStick Down", PadInput::RightStickDown),
	("RightStick Left", PadInput::RightStickLeft),
	("RightStick Right", PadInput::RightStickRight),
];


/// A button of a gamepad, or one direction of a stick. `South` is A on an Xbox pad and Cross on a PlayStation one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PadInput {
	South,
	East,
	West,
	North,
	L1,
	R1,
	L2,
	R2,
	L3,
	R3,
	Select,
	Start,
	Up,
	Down,
	Left,
	Right,
	LeftStickUp,
	LeftStickDown,
	LeftStickLeft,
	LeftStickRight,
	RightStickUp,
	RightStickDown,
	RightStickLeft,
	RightStickRight,
}

impl PadInput {
	pub const COUNT: usize = 24;
}

/// What drives an action. Its text is what `mochi.ron` and scripts write: `Space`, `Mouse Left`, `Wheel Up`,
/// `Pad South`, `Pad LeftStick Up`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub enum Binding {
	/// A key code of `keycode_to_u32`.
	Key(u32),
	Mouse(u8),
	WheelUp,
	WheelDown,
	Pad(PadInput),
}

impl fmt::Display for Binding {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		match *self {
			Self::Key(code @ (48..=57 | 65..=90)) => write!(f, "{}", code as u8 as char),
			Self::Key(code @ 112..=123) => write!(f, "F{}", code - 111),
			Self::Key(code) => f.write_str(KEYS.iter().find(|(_, c)| *c == code).map_or("?", |(name, _)| name)),
			Self::Mouse(button) => write!(f, "Mouse {}", MOUSE.iter().find(|(_, b)| *b == button).map_or("?", |(name, _)| name)),
			Self::WheelUp => f.write_str("Wheel Up"),
			Self::WheelDown => f.write_str("Wheel Down"),
			Self::Pad(input) => write!(f, "Pad {}", PAD[input as usize].0),
		}
	}
}

impl FromStr for Binding {
	type Err = String;

	/// Case does not matter.
	fn from_str(text: &str) -> Result<Self, String> {
		let text = text.trim();
		let unknown = || format!("'{text}' is no key, mouse button or gamepad input");
		let (device, name) = text.split_once(' ').unwrap_or(("", text));
		let is = |n: &str| n.eq_ignore_ascii_case(name.trim());

		match device.to_ascii_lowercase().as_str() {
			"" => key_code(name).map(Self::Key),
			"mouse" => MOUSE.iter().find(|(n, _)| is(n)).map(|(_, b)| Self::Mouse(*b)),
			"wheel" if is("Up") => Some(Self::WheelUp),
			"wheel" if is("Down") => Some(Self::WheelDown),
			"pad" => PAD.iter().find(|(n, _)| is(n)).map(|(_, input)| Self::Pad(*input)),
			_ => None,
		}
		.ok_or_else(unknown)
	}
}

impl TryFrom<String> for Binding {
	type Error = String;

	fn try_from(text: String) -> Result<Self, String> {
		text.parse()
	}
}

impl From<Binding> for String {
	fn from(binding: Binding) -> Self {
		binding.to_string()
	}
}

fn key_code(name: &str) -> Option<u32> {
	let name = name.to_ascii_uppercase();
	match name.as_bytes() {
		[c @ (b'0'..=b'9' | b'A'..=b'Z')] => Some(u32::from(*c)),
		[b'F', number @ ..] if !number.is_empty() => {
			let number: u32 = std::str::from_utf8(number).ok()?.parse().ok()?;
			(1..=12).contains(&number).then_some(111 + number)
		}
		_ => KEYS.iter().find(|(n, _)| n.eq_ignore_ascii_case(&name)).map(|(_, code)| *code),
	}
}


/// The actions of a game and what drives them: `input` in `mochi.ron`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ActionMap(pub BTreeMap<String, Vec<Binding>>);
