// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::fmt::Display;
use std::io::{IsTerminal, Write};
use std::sync::Mutex;
use std::time::Duration;

use owo_colors::OwoColorize;


const BAR_WIDTH: usize = 25;


/// Cargo-style build output: a `Compiling` line per job plus a live `Building [===>  ] n/m: ...` bar on terminals
pub(crate) struct Progress {
	state: Mutex<State>,
	tty: bool,
	width: usize,
}

struct State {
	total: usize,
	done: usize,
	errors: usize,
	active: Vec<String>,
	bar_drawn: bool,
}

impl Progress {
	pub(crate) fn new(total: usize) -> Self {
		let width = std::env::var("COLUMNS").ok().and_then(|c| c.parse().ok()).unwrap_or(80);
		Self {
			state: Mutex::new(State {
				total,
				done: 0,
				errors: 0,
				active: Vec::new(),
				bar_drawn: false,
			}),
			tty: std::io::stderr().is_terminal(),
			width,
		}
	}

	pub(crate) fn start(&self, name: &str) {
		self.start_as("Compiling", name);
	}

	pub(crate) fn start_as(&self, verb: &str, name: &str) {
		let mut st = self.state.lock().unwrap();
		self.clear(&mut st);
		eprintln!("{:>12} {name}", verb.green().bold());
		st.active.push(name.to_string());
		self.draw(&mut st);
	}

	pub(crate) fn finish(&self, name: &str) {
		let mut st = self.state.lock().unwrap();
		Self::retire(&mut st, name);
		self.draw(&mut st);
	}

	pub(crate) fn fail(&self, name: &str, err: impl Display) {
		let mut st = self.state.lock().unwrap();
		self.clear(&mut st);
		eprintln!("{}{} {err}", "error".red().bold(), ":".bright_black());
		st.errors += 1;
		Self::retire(&mut st, name);
		self.draw(&mut st);
	}

	/// Adds work discovered after the bar was created.
	pub(crate) fn extend(&self, n: usize) {
		self.state.lock().unwrap().total += n;
	}

	pub(crate) fn errors(&self) -> usize {
		self.state.lock().unwrap().errors
	}

	pub(crate) fn clear_bar(&self) {
		let mut st = self.state.lock().unwrap();
		self.clear(&mut st);
	}

	fn retire(st: &mut State, name: &str) {
		if let Some(i) = st.active.iter().position(|n| n == name) {
			st.active.remove(i);
		}
		st.done += 1;
	}

	fn clear(&self, st: &mut State) {
		if st.bar_drawn {
			eprint!("\r\x1b[K");
			st.bar_drawn = false;
		}
	}

	fn draw(&self, st: &mut State) {
		if !self.tty || st.total == 0 {
			return;
		}
		self.clear(st);

		let filled = BAR_WIDTH * st.done / st.total;
		let bar = if filled >= BAR_WIDTH {
			"=".repeat(BAR_WIDTH)
		} else {
			format!("{}>{}", "=".repeat(filled), " ".repeat(BAR_WIDTH - filled - 1))
		};
		let counter = format!("{}/{}", st.done, st.total);
		// Plain-text length of `    Building [bar] n/m: `; the line must not wrap or `\r` cannot redraw it.
		let prefix_len = 12 + 2 + BAR_WIDTH + 2 + counter.len() + 2;
		let names = truncate(&st.active.join(", "), self.width.saturating_sub(prefix_len + 1));

		eprint!("{:>12} [{bar}] {counter}: {names}", "Building".cyan().bold());
		let _ = std::io::stderr().flush();
		st.bar_drawn = true;
	}
}


fn truncate(s: &str, max: usize) -> String {
	if s.chars().count() <= max {
		return s.to_string();
	}
	let keep = max.saturating_sub(3);
	let mut out: String = s.chars().take(keep).collect();
	out.push_str("...");
	out
}

/// `0.42s`, `12.34s`, `1m 05s`, like cargo's `Finished` line.
pub(crate) fn format_elapsed(d: Duration) -> String {
	let secs = d.as_secs();
	if secs >= 60 {
		format!("{}m {:02}s", secs / 60, secs % 60)
	} else {
		format!("{:.2}s", d.as_secs_f64())
	}
}


#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn elapsed_and_truncate_formatting() {
		assert_eq!(format_elapsed(Duration::from_millis(420)), "0.42s");
		assert_eq!(format_elapsed(Duration::from_secs(65)), "1m 05s");
		assert_eq!(truncate("abcdef", 10), "abcdef");
		assert_eq!(truncate("abcdefghijkl", 8), "abcde...");
	}
}
