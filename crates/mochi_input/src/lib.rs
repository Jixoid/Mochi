// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


mod action;
#[cfg(not(target_os = "android"))]
mod gamepad;

pub use action::{ActionMap, Binding, PadInput};
#[cfg(not(target_os = "android"))]
pub use gamepad::Gamepads;
pub use winit;
use std::collections::HashSet;
use winit::event::{ElementState, Force, KeyEvent, MouseButton, Pen, PenPhase, Touch, TouchPhase, WindowEvent};
use winit::keyboard::{KeyCode, PhysicalKey};


#[derive(Debug, Clone, Copy)]
struct TouchStick {
	id: u64,
	origin: (f32, f32),
	current: (f32, f32),
}

#[derive(Debug, Clone, Copy)]
struct TouchLook {
	id: u64,
	last: (f32, f32),
}

/// A pen on the screen acts as a finger. One that hovers does nothing.
fn as_touch(pen: &Pen) -> Option<Touch> {
	let phase = match pen.phase {
		PenPhase::Started => TouchPhase::Started,
		PenPhase::Moved => TouchPhase::Moved,
		PenPhase::Ended => TouchPhase::Ended,
		PenPhase::Cancelled => TouchPhase::Cancelled,
		PenPhase::Hovered | PenPhase::Left | PenPhase::Buttons => return None,
	};
	let now = pen.samples.last()?;
	let force = Some(Force::Normalized(f64::from(now.pressure)));
	Some(Touch { device_id: pen.device_id, phase, location: now.location, force, id: u64::MAX })
}

#[derive(Default, Debug, Clone)]
pub struct Input {
	keys_down: HashSet<u32>,
	keys_just_pressed: HashSet<u32>,
	keys_just_released: HashSet<u32>,

	mouse_buttons_down: HashSet<u8>,
	mouse_buttons_just_pressed: HashSet<u8>,
	mouse_buttons_just_released: HashSet<u8>,

	mouse_position: (f32, f32),
	last_mouse_position: Option<(f32, f32)>,
	mouse_delta: (f32, f32),
	mouse_wheel_delta: f32,
	cursor_captured: bool,

	// Dual-zone touch controls (left half = movement stick, right half = look)
	viewport_size: (f32, f32),
	left_touch: Option<TouchStick>,
	right_touch: Option<TouchLook>,
	touch_move_axis: (f32, f32),
	touch_look_delta: (f32, f32),
	virtual_touch_keys: HashSet<u32>,

	/// How far each `PadInput` is pressed, from 0 to 1.
	pad: [f32; PadInput::COUNT],
	pad_just_pressed: [bool; PadInput::COUNT],

	actions: ActionMap,
	/// The actions that were down in the last frame.
	actions_were_down: HashSet<String>,
}

impl Input {
	pub fn new() -> Self {
		Self::default()
	}

	pub fn is_cursor_captured(&self) -> bool {
		self.cursor_captured
	}

	pub fn set_cursor_captured(&mut self, captured: bool) {
		self.cursor_captured = captured;
		if !captured {
			self.last_mouse_position = None;
		}
	}

	pub fn is_key_down(&self, keycode: u32) -> bool {
		self.keys_down.contains(&keycode)
	}

	pub fn is_key_just_pressed(&self, keycode: u32) -> bool {
		self.keys_just_pressed.contains(&keycode)
	}

	pub fn press_key_for_test(&mut self, keycode: u32) {
		self.keys_just_pressed.insert(keycode);
		self.keys_down.insert(keycode);
	}

	pub fn is_key_just_released(&self, keycode: u32) -> bool {
		self.keys_just_released.contains(&keycode)
	}

	pub fn is_mouse_button_down(&self, button: u8) -> bool {
		self.mouse_buttons_down.contains(&button)
	}

	pub fn is_mouse_button_just_pressed(&self, button: u8) -> bool {
		self.mouse_buttons_just_pressed.contains(&button)
	}

	pub fn is_mouse_button_just_released(&self, button: u8) -> bool {
		self.mouse_buttons_just_released.contains(&button)
	}

	pub fn mouse_position(&self) -> (f32, f32) {
		self.mouse_position
	}

	pub fn mouse_delta(&self) -> (f32, f32) {
		self.mouse_delta
	}

	pub fn mouse_wheel_delta(&self) -> f32 {
		self.mouse_wheel_delta
	}

	pub fn set_actions(&mut self, actions: ActionMap) {
		self.actions = actions;
	}

	pub fn has_action(&self, name: &str) -> bool {
		self.actions.0.contains_key(name)
	}

	/// Adds `binding` to an action, which is created if there is none.
	pub fn bind_action(&mut self, name: &str, binding: Binding) {
		let bindings = self.actions.0.entry(name.to_owned()).or_default();
		if !bindings.contains(&binding) {
			bindings.push(binding);
		}
	}

	/// Leaves an action without anything that drives it.
	pub fn clear_action(&mut self, name: &str) {
		if let Some(bindings) = self.actions.0.get_mut(name) {
			bindings.clear();
		}
	}

	/// How far an action is pressed, from 0 to 1: the strongest of its bindings.
	pub fn action_strength(&self, name: &str) -> f32 {
		self.bindings(name).map(|b| self.strength(b)).fold(0.0, f32::max)
	}

	pub fn is_action_down(&self, name: &str) -> bool {
		self.action_strength(name) >= action::PRESS_POINT
	}

	/// Whether an action went down in this frame. Another binding of an action that is already down does not count.
	pub fn is_action_just_pressed(&self, name: &str) -> bool {
		!self.actions_were_down.contains(name) && (self.is_action_down(name) || self.bindings(name).any(|b| self.just_pressed(b)))
	}

	/// Whether an action went up in this frame, also when it went down in the same one.
	pub fn is_action_just_released(&self, name: &str) -> bool {
		!self.is_action_down(name) && (self.actions_were_down.contains(name) || self.bindings(name).any(|b| self.just_pressed(b)))
	}

	fn bindings(&self, name: &str) -> impl Iterator<Item = Binding> + '_ {
		self.actions.0.get(name).into_iter().flatten().copied()
	}

	fn strength(&self, binding: Binding) -> f32 {
		let digital = |down| if down { 1.0 } else { 0.0 };
		match binding {
			Binding::Key(code) => digital(self.is_key_down(code)),
			Binding::Mouse(button) => digital(self.is_mouse_button_down(button)),
			Binding::WheelUp => digital(self.mouse_wheel_delta > 0.0),
			Binding::WheelDown => digital(self.mouse_wheel_delta < 0.0),
			Binding::Pad(input) => self.pad[input as usize],
		}
	}

	fn just_pressed(&self, binding: Binding) -> bool {
		match binding {
			Binding::Key(code) => self.is_key_just_pressed(code),
			Binding::Mouse(button) => self.is_mouse_button_just_pressed(button),
			Binding::WheelUp | Binding::WheelDown => false,
			Binding::Pad(input) => self.pad_just_pressed[input as usize],
		}
	}

	/// Tells how far a gamepad input is pressed, from 0 to 1.
	pub fn set_pad(&mut self, input: PadInput, value: f32) {
		let slot = &mut self.pad[input as usize];
		if *slot < action::PRESS_POINT && value >= action::PRESS_POINT {
			self.pad_just_pressed[input as usize] = true;
		}
		*slot = value;
	}

	/// Lets every gamepad input go, as when the gamepad is unplugged.
	pub fn release_pad(&mut self) {
		self.pad = Default::default();
	}

	pub fn set_viewport_size(&mut self, width: f32, height: f32) {
		if width > 0.0 && height > 0.0 {
			self.viewport_size = (width, height);
		}
	}

	/// Left-half virtual joystick axis `(right, forward)` normalized to `[-1.0, 1.0]`.
	pub fn touch_move_axis(&self) -> (f32, f32) {
		self.touch_move_axis
	}

	/// Right-half touch look delta `(dx, dy)` in pixels for the current frame.
	pub fn touch_look_delta(&self) -> (f32, f32) {
		self.touch_look_delta
	}

	/// Lets go of all keys and buttons, for when the window or viewport loses the keyboard.
	pub fn release_all(&mut self) {
		self.keys_just_released.extend(self.keys_down.drain());
		self.mouse_buttons_just_released.extend(self.mouse_buttons_down.drain());
		self.last_mouse_position = None;
	}

	pub fn reset_frame(&mut self) {
		let down = self.actions.0.keys().filter(|name| self.is_action_down(name)).cloned().collect();
		self.actions_were_down = down;
		self.pad_just_pressed = Default::default();
		self.keys_just_pressed.clear();
		self.keys_just_released.clear();
		self.mouse_buttons_just_pressed.clear();
		self.mouse_buttons_just_released.clear();
		self.mouse_delta = (0.0, 0.0);
		self.mouse_wheel_delta = 0.0;
		self.touch_look_delta = (0.0, 0.0);
	}

	pub fn handle_device_event(&mut self, event: &winit::event::DeviceEvent) {
		if let winit::event::DeviceEvent::MouseMotion { delta: (dx, dy) } = event
			&& self.cursor_captured
		{
			self.mouse_delta.0 += *dx as f32;
			self.mouse_delta.1 += *dy as f32;
		}
	}

	pub fn handle_window_event(&mut self, event: &WindowEvent) {
		match event {
			WindowEvent::KeyboardInput {
				event: KeyEvent {
					physical_key: PhysicalKey::Code(code),
					state,
					..
				},
				..
			} => {
				let keycode = keycode_to_u32(*code);
				match state {
					ElementState::Pressed => {
						if !self.keys_down.contains(&keycode) {
							self.keys_just_pressed.insert(keycode);
							self.keys_down.insert(keycode);
						}
					}
					ElementState::Released => {
						self.keys_down.remove(&keycode);
						self.keys_just_released.insert(keycode);
					}
				}
			}
			WindowEvent::CursorMoved { position, .. } => {
				let current = (position.x as f32, position.y as f32);
				if !self.cursor_captured {
					if let Some(last) = self.last_mouse_position {
						self.mouse_delta.0 += current.0 - last.0;
						self.mouse_delta.1 += current.1 - last.1;
					}
					self.last_mouse_position = Some(current);
				}
				self.mouse_position = current;
			}
			WindowEvent::CursorLeft { .. } => {
				if !self.cursor_captured {
					self.last_mouse_position = None;
				}
			}
			WindowEvent::MouseInput { state, button, .. } => {
				let btn_id = match button {
					MouseButton::Left => 0,
					MouseButton::Right => 1,
					MouseButton::Middle => 2,
					MouseButton::Back => 3,
					MouseButton::Forward => 4,
					MouseButton::Other(id) => 10 + *id as u8,
				};
				match state {
					ElementState::Pressed => {
						if !self.mouse_buttons_down.contains(&btn_id) {
							self.mouse_buttons_just_pressed.insert(btn_id);
							self.mouse_buttons_down.insert(btn_id);
						}
					}
					ElementState::Released => {
						self.mouse_buttons_down.remove(&btn_id);
						self.mouse_buttons_just_released.insert(btn_id);
					}
				}
			}
			WindowEvent::MouseWheel { delta, .. } => match delta {
				winit::event::MouseScrollDelta::LineDelta(_x, y) => {
					self.mouse_wheel_delta += *y;
				}
				winit::event::MouseScrollDelta::PixelDelta(pos) => {
					self.mouse_wheel_delta += (pos.y as f32) / 32.0;
				}
			},
			WindowEvent::Resized(size) => {
				self.set_viewport_size(size.width as f32, size.height as f32);
			}
			WindowEvent::Touch(touch) => {
				self.handle_touch(*touch);
			}
			WindowEvent::Pen(pen) => {
				if let Some(touch) = as_touch(pen) {
					self.handle_touch(touch);
				}
			}
			_ => {}
		}
	}

	fn handle_touch(&mut self, touch: Touch) {
		let pos = (touch.location.x as f32, touch.location.y as f32);
		let split_x = if self.viewport_size.0 > 0.0 {
			self.viewport_size.0 * 0.5
		} else {
			540.0
		};

		match touch.phase {
			TouchPhase::Started => {
				if pos.0 < split_x {
					if self.left_touch.is_none() {
						self.left_touch = Some(TouchStick {
							id: touch.id,
							origin: pos,
							current: pos,
						});
						self.update_left_stick_axis();
					}
				} else if self.right_touch.is_none() {
					self.right_touch = Some(TouchLook { id: touch.id, last: pos });
					if !self.mouse_buttons_down.contains(&1) {
						self.mouse_buttons_just_pressed.insert(1);
						self.mouse_buttons_down.insert(1);
					}
				}
			}
			TouchPhase::Moved => {
				if let Some(stick) = &mut self.left_touch
					&& stick.id == touch.id
				{
					stick.current = pos;
					self.update_left_stick_axis();
				} else if let Some(look) = &mut self.right_touch
					&& look.id == touch.id
				{
					let dx = pos.0 - look.last.0;
					let dy = pos.1 - look.last.1;
					look.last = pos;
					self.touch_look_delta.0 += dx;
					self.touch_look_delta.1 += dy;
					self.mouse_delta.0 += dx;
					self.mouse_delta.1 += dy;
				}
			}
			TouchPhase::Ended | TouchPhase::Cancelled => {
				if self.left_touch.is_some_and(|s| s.id == touch.id) {
					self.left_touch = None;
					self.touch_move_axis = (0.0, 0.0);
					self.sync_virtual_wasd_keys();
				} else if self.right_touch.is_some_and(|l| l.id == touch.id) {
					self.right_touch = None;
					if self.mouse_buttons_down.remove(&1) {
						self.mouse_buttons_just_released.insert(1);
					}
				}
			}
		}
	}

	fn update_left_stick_axis(&mut self) {
		let Some(stick) = self.left_touch else {
			self.touch_move_axis = (0.0, 0.0);
			self.sync_virtual_wasd_keys();
			return;
		};

		let min_dim = self.viewport_size.0.min(self.viewport_size.1);
		let radius = if min_dim > 0.0 {
			(min_dim * 0.14).clamp(48.0, 160.0)
		} else {
			100.0
		};

		let raw_x = (stick.current.0 - stick.origin.0) / radius;
		// Screen Y grows downward; dragging up moves forward (+1.0)
		let raw_y = (stick.origin.1 - stick.current.1) / radius;
		let mag = raw_x.hypot(raw_y);

		if mag < 0.12 {
			self.touch_move_axis = (0.0, 0.0);
		} else {
			let clamped_mag = mag.min(1.0);
			let scale = ((clamped_mag - 0.12) / (1.0 - 0.12)) / mag;
			self.touch_move_axis = (raw_x * scale, raw_y * scale);
		}

		self.sync_virtual_wasd_keys();
	}

	fn sync_virtual_wasd_keys(&mut self) {
		const KEY_W: u32 = 87;
		const KEY_S: u32 = 83;
		const KEY_A: u32 = 65;
		const KEY_D: u32 = 68;

		let (rx, fy) = self.touch_move_axis;
		let desired = [(KEY_W, fy > 0.2), (KEY_S, fy < -0.2), (KEY_D, rx > 0.2), (KEY_A, rx < -0.2)];

		for (key, active) in desired {
			if active {
				if self.virtual_touch_keys.insert(key) && self.keys_down.insert(key) {
					self.keys_just_pressed.insert(key);
				}
			} else if self.virtual_touch_keys.remove(&key) && self.keys_down.remove(&key) {
				self.keys_just_released.insert(key);
			}
		}
	}
}

pub fn keycode_to_u32(code: KeyCode) -> u32 {
	match code {
		KeyCode::KeyA => 65,
		KeyCode::KeyB => 66,
		KeyCode::KeyC => 67,
		KeyCode::KeyD => 68,
		KeyCode::KeyE => 69,
		KeyCode::KeyF => 70,
		KeyCode::KeyG => 71,
		KeyCode::KeyH => 72,
		KeyCode::KeyI => 73,
		KeyCode::KeyJ => 74,
		KeyCode::KeyK => 75,
		KeyCode::KeyL => 76,
		KeyCode::KeyM => 77,
		KeyCode::KeyN => 78,
		KeyCode::KeyO => 79,
		KeyCode::KeyP => 80,
		KeyCode::KeyQ => 81,
		KeyCode::KeyR => 82,
		KeyCode::KeyS => 83,
		KeyCode::KeyT => 84,
		KeyCode::KeyU => 85,
		KeyCode::KeyV => 86,
		KeyCode::KeyW => 87,
		KeyCode::KeyX => 88,
		KeyCode::KeyY => 89,
		KeyCode::KeyZ => 90,

		KeyCode::Digit0 => 48,
		KeyCode::Digit1 => 49,
		KeyCode::Digit2 => 50,
		KeyCode::Digit3 => 51,
		KeyCode::Digit4 => 52,
		KeyCode::Digit5 => 53,
		KeyCode::Digit6 => 54,
		KeyCode::Digit7 => 55,
		KeyCode::Digit8 => 56,
		KeyCode::Digit9 => 57,

		KeyCode::Space => 32,
		KeyCode::Escape => 27,
		KeyCode::Enter => 13,
		KeyCode::Tab => 9,
		KeyCode::Backspace => 8,
		KeyCode::ShiftLeft | KeyCode::ShiftRight => 16,
		KeyCode::ControlLeft | KeyCode::ControlRight => 17,
		KeyCode::AltLeft | KeyCode::AltRight => 18,

		KeyCode::ArrowUp => 38,
		KeyCode::ArrowDown => 40,
		KeyCode::ArrowLeft => 37,
		KeyCode::ArrowRight => 39,

		KeyCode::F1 => 112,
		KeyCode::F2 => 113,
		KeyCode::F3 => 114,
		KeyCode::F4 => 115,
		KeyCode::F5 => 116,
		KeyCode::F6 => 117,
		KeyCode::F7 => 118,
		KeyCode::F8 => 119,
		KeyCode::F9 => 120,
		KeyCode::F10 => 121,
		KeyCode::F11 => 122,
		KeyCode::F12 => 123,

		_ => 0,
	}
}
