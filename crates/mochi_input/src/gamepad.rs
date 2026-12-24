// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use gilrs::{Axis, Button, EventType, Gilrs};
use mochi_except::{mochi_log, mochi_warn};

use crate::{Input, PadInput};


/// The gamepads of the system. All of them drive the same inputs.
pub struct Gamepads(Option<Gilrs>);

impl Gamepads {
	pub fn new() -> Self {
		Self(Gilrs::new().inspect_err(|e| mochi_warn!("Gamepads are not available: {e}")).ok())
	}

	/// Tells `input` what happened since the last call.
	pub fn poll(&mut self, input: &mut Input) {
		let Some(gilrs) = &mut self.0 else {
			return;
		};
		while let Some(event) = gilrs.next_event() {
			match event.event {
				EventType::ButtonChanged(button, value, _) => {
					if let Some(pad) = pad_button(button) {
						input.set_pad(pad, value);
					}
				}
				EventType::AxisChanged(axis, value, _) => {
					if let Some((less, more)) = stick_directions(axis) {
						input.set_pad(less, (-value).max(0.0));
						input.set_pad(more, value.max(0.0));
					}
				}
				EventType::Connected => mochi_log!("Gamepad connected: {}", gilrs.gamepad(event.id).name()),
				EventType::Disconnected => {
					mochi_log!("Gamepad disconnected");
					input.release_pad();
				}
				_ => {}
			}
		}
	}
}

impl Default for Gamepads {
	fn default() -> Self {
		Self::new()
	}
}

fn pad_button(button: Button) -> Option<PadInput> {
	Some(match button {
		Button::South => PadInput::South,
		Button::East => PadInput::East,
		Button::West => PadInput::West,
		Button::North => PadInput::North,
		Button::LeftTrigger => PadInput::L1,
		Button::RightTrigger => PadInput::R1,
		Button::LeftTrigger2 => PadInput::L2,
		Button::RightTrigger2 => PadInput::R2,
		Button::LeftThumb => PadInput::L3,
		Button::RightThumb => PadInput::R3,
		Button::Select => PadInput::Select,
		Button::Start => PadInput::Start,
		Button::DPadUp => PadInput::Up,
		Button::DPadDown => PadInput::Down,
		Button::DPadLeft => PadInput::Left,
		Button::DPadRight => PadInput::Right,
		_ => return None,
	})
}

/// What an axis presses below and above 0.
fn stick_directions(axis: Axis) -> Option<(PadInput, PadInput)> {
	Some(match axis {
		Axis::LeftStickX => (PadInput::LeftStickLeft, PadInput::LeftStickRight),
		Axis::LeftStickY => (PadInput::LeftStickDown, PadInput::LeftStickUp),
		Axis::RightStickX => (PadInput::RightStickLeft, PadInput::RightStickRight),
		Axis::RightStickY => (PadInput::RightStickDown, PadInput::RightStickUp),
		_ => return None,
	})
}
