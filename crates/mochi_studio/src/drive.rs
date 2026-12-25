// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın
//! Plays a script of mouse and keyboard input into the editor window, to try Studio without a person or a screen.
//! `MOCHI_STUDIO_DRIVE` names the script; each line is one command:
//!
//! `wait MS`, `move X Y`, `click X Y [left|right|middle]`, `double X Y`, `drag X1 Y1 X2 Y2 [BUTTON]`, `scroll X Y DY`,
//! `key Ctrl+S`, `type TEXT`, `shot NAME` (creates `NAME.request` beside the script and waits until it is gone),
//! `tree` (prints the visible widgets), `quit`.


use std::path::PathBuf;
use std::time::Duration;

use nimbus::core::{ButtonState, InputEvent, MouseButton, TaskQueue, UiTree};
use nimbus::math::Vec2;


pub(crate) fn start(tasks: &TaskQueue) {
	let Some(script) = std::env::var_os("MOCHI_STUDIO_DRIVE").map(PathBuf::from) else { return };
	let text = std::fs::read_to_string(&script).unwrap_or_default();
	let tasks = tasks.clone();
	std::thread::spawn(move || {
		for line in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
			println!("[drive] {line}");
			run(line, &script, &tasks);
			std::thread::sleep(Duration::from_millis(60));
		}
	});
}

fn run(line: &str, script: &std::path::Path, tasks: &TaskQueue) {
	let (command, rest) = line.split_once(' ').unwrap_or((line, ""));
	let numbers: Vec<f32> = rest.split_whitespace().filter_map(|w| w.parse().ok()).collect();
	let at = |i: usize| Vec2::new(numbers.get(i).copied().unwrap_or(0.0), numbers.get(i + 1).copied().unwrap_or(0.0));
	let button = match rest.split_whitespace().last() {
		Some("right") => MouseButton::Right,
		Some("middle") => MouseButton::Middle,
		_ => MouseButton::Left,
	};
	let pause = |ms| std::thread::sleep(Duration::from_millis(ms));
	let press = move |state: ButtonState, p: Vec2<f32>| {
		tasks.push_tree(move |tree| {
			tree.dispatch_pointer_move(p);
			tree.dispatch_pointer_button(button, state, p);
			tree.needs_redraw = true;
		});
	};
	match command {
		"wait" => pause(numbers.first().copied().unwrap_or(100.0) as u64),
		"move" => {
			let p = at(0);
			tasks.push_tree(move |tree| {
				tree.dispatch_pointer_move(p);
				tree.needs_redraw = true;
			});
		}
		"click" | "double" => {
			for _ in 0..if command == "double" { 2 } else { 1 } {
				press(ButtonState::Pressed, at(0));
				pause(30);
				press(ButtonState::Released, at(0));
				pause(30);
			}
		}
		"drag" => {
			let (from, to) = (at(0), at(2));
			press(ButtonState::Pressed, from);
			for i in 1..=12 {
				let p = from + (to - from) * (i as f32 / 12.0);
				tasks.push_tree(move |tree| {
					tree.dispatch_pointer_move(p);
					tree.needs_redraw = true;
				});
				pause(25);
			}
			press(ButtonState::Released, to);
		}
		"scroll" => {
			let (p, dy) = (at(0), at(2).x);
			tasks.push_tree(move |tree| {
				tree.dispatch_pointer_scroll(p, Vec2::new(0.0, dy));
				tree.needs_redraw = true;
			});
		}
		"key" => {
			let keys: Vec<String> = rest.split('+').map(|k| if k == "Ctrl" { "Control".into() } else { k.to_string() }).collect();
			tasks.push_tree(move |tree| {
				for key in &keys {
					send_key(tree, key, true);
				}
				for key in keys.iter().rev() {
					send_key(tree, key, false);
				}
			});
		}
		"type" => {
			let text = rest.to_string();
			tasks.push_tree(move |tree| {
				for c in text.chars() {
					let key = if c == ' ' { "Space".to_string() } else { c.to_string() };
					tree.dispatch_key(&InputEvent::Key { key_name: key.clone(), text: Some(c.to_string()), pressed: true });
					tree.dispatch_key(&InputEvent::Key { key_name: key, text: None, pressed: false });
				}
				tree.needs_redraw = true;
			});
		}
		"shot" => {
			let request = script.with_file_name(format!("{rest}.request"));
			let _ = std::fs::write(&request, "");
			for _ in 0..200 {
				if !request.exists() {
					break;
				}
				pause(50);
			}
		}
		"tree" => tasks.push_tree(|tree| {
			for root in tree.roots.clone() {
				print_node(tree, root, 0);
			}
		}),
		"quit" => {
			tasks.push_window(|win| win.close());
		}
		_ => eprintln!("[drive] unknown command: {line}"),
	}
}

fn send_key(tree: &mut UiTree, key: &str, pressed: bool) {
	let text = (pressed && key.chars().count() == 1).then(|| key.to_string());
	tree.dispatch_key(&InputEvent::Key { key_name: key.to_string(), text, pressed });
	tree.needs_redraw = true;
}

fn print_node(tree: &UiTree, id: nimbus::core::ObjectID, depth: usize) {
	if !tree.is_visible(id) {
		return;
	}
	let b = tree.bounds(id);
	let what = if let Some(w) = tree.get_widget::<nimbus::ui::Button>(id) {
		format!("Button '{}'", w.label)
	} else if let Some(w) = tree.get_widget::<nimbus::ui::Text>(id) {
		format!("Text '{}'", w.text)
	} else {
		"-".to_string()
	};
	if what != "-" {
		println!("[tree] {:.0},{:.0} {:.0}x{:.0} {}{what}", b.x(), b.y(), b.width(), b.height(), " ".repeat(depth));
	}
	for child in tree.children(id).to_vec() {
		print_node(tree, child, depth + 1);
	}
}
