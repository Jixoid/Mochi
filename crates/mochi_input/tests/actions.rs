// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use mochi_input::{ActionMap, Binding, Input, PadInput};


const SPACE: u32 = 32;

fn input() -> Input {
	let map = r#"{
		"jump": ["Space", "Pad South"],
		"forward": ["W", "Pad LeftStick Up"],
		"zoom": ["Wheel Up"],
	}"#;
	let mut input = Input::new();
	input.set_actions(ron::from_str(map).unwrap());
	input
}

#[test]
fn bindings_are_read_and_written() {
	for text in [
		"Space", "A", "7", "F1", "F12", "Left", "Mouse Left", "Mouse Forward", "Wheel Down", "Pad South", "Pad L2", "Pad Up",
		"Pad RightStick Left",
	] {
		assert_eq!(text.parse::<Binding>().unwrap().to_string(), text);
	}
	assert_eq!("mouse left".parse::<Binding>(), Ok(Binding::Mouse(0)));
	assert_eq!("pad leftstick UP".parse::<Binding>(), Ok(Binding::Pad(PadInput::LeftStickUp)));
	for text in ["", "F0", "F13", "Spcae", "Mouse", "Mouse Up", "Wheel Left", "Pad Q", "Ç"] {
		assert!(text.parse::<Binding>().is_err(), "{text}");
	}
	let error = ron::from_str::<ActionMap>(r#"{ "jump": ["Spcae"] }"#).unwrap_err();
	assert!(error.to_string().contains("'Spcae' is no key"), "{error}");
}

#[test]
fn an_action_is_down_with_any_of_its_bindings() {
	let mut input = input();
	assert!(!input.is_action_down("jump"));

	input.set_pad(PadInput::South, 1.0);
	assert!(input.is_action_down("jump") && input.is_action_just_pressed("jump"));
	input.reset_frame();
	assert!(input.is_action_down("jump") && !input.is_action_just_pressed("jump"));

	// The second binding does not press an action that is down, and one of them keeps it down.
	input.press_key_for_test(SPACE);
	assert!(!input.is_action_just_pressed("jump"));
	input.reset_frame();
	input.set_pad(PadInput::South, 0.0);
	assert!(input.is_action_down("jump") && !input.is_action_just_released("jump"));
}

#[test]
fn a_press_shorter_than_a_frame_counts() {
	let mut input = input();
	input.set_pad(PadInput::South, 1.0);
	input.set_pad(PadInput::South, 0.0);
	assert!(!input.is_action_down("jump"));
	assert!(input.is_action_just_pressed("jump") && input.is_action_just_released("jump"));
	input.reset_frame();
	assert!(!input.is_action_just_pressed("jump") && !input.is_action_just_released("jump"));
}

#[test]
fn a_stick_presses_in_part() {
	let mut input = input();
	input.set_pad(PadInput::LeftStickUp, 0.25);
	assert_eq!(input.action_strength("forward"), 0.25);
	assert!(!input.is_action_down("forward"));
	input.set_pad(PadInput::LeftStickUp, 0.75);
	assert!(input.is_action_just_pressed("forward"));

	input.reset_frame();
	input.release_pad();
	assert_eq!(input.action_strength("forward"), 0.0);
	assert!(input.is_action_just_released("forward"));
}

#[test]
fn actions_can_be_bound_again() {
	let mut input = input();
	input.press_key_for_test(SPACE);
	input.clear_action("jump");
	assert!(input.has_action("jump") && !input.is_action_down("jump"));
	input.bind_action("jump", Binding::Mouse(1));
	input.bind_action("dash", Binding::Key(SPACE));
	assert!(input.is_action_down("dash"));
	assert!(!input.has_action("fly") && !input.is_action_down("fly"));
}
