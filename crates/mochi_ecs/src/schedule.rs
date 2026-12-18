// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın



use mochi_except::mochi_panic;


/// When a system runs in a frame. Stages run in this order; `FixedUpdate` runs zero or more times a frame, once per
/// fixed time step.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Stage {
	First,
	FixedUpdate,
	Update,
	PostUpdate,
	Last,
}

impl Stage {
	pub const ALL: [Stage; 5] = [Stage::First, Stage::FixedUpdate, Stage::Update, Stage::PostUpdate, Stage::Last];
}

/// Where [`Schedule::insert`] puts a system within its stage.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Order<'a> {
	Last,
	Before(&'a str),
	After(&'a str),
}

struct Entry<S: ?Sized> {
	stage: Stage,
	name: &'static str,
	enabled: bool,
	system: Box<S>,
}

/// Named systems in stages, run in insertion order. `S` is the system type the owner runs, such as
/// `dyn FnMut(&mut Frame)`; the owner calls each system in [`Schedule::run`].
pub struct Schedule<S: ?Sized> {
	entries: Vec<Entry<S>>,
}

impl<S: ?Sized> Default for Schedule<S> {
	fn default() -> Self {
		Self { entries: Vec::new() }
	}
}

impl<S: ?Sized> Schedule<S> {
	pub fn new() -> Self {
		Self::default()
	}

	/// Adds a system to the end of `stage`.
	pub fn add(&mut self, stage: Stage, name: &'static str, system: Box<S>) -> &mut Self {
		self.insert(stage, Order::Last, name, system)
	}

	/// Adds a system to `stage`. Names are unique; a duplicate, or an `order` naming a system that is not in `stage`,
	/// is a bug and panics.
	pub fn insert(&mut self, stage: Stage, order: Order<'_>, name: &'static str, system: Box<S>) -> &mut Self {
		if self.position(name).is_some() {
			mochi_panic!("Two systems are named `{name}`");
		}
		let at = match order {
			Order::Last => self.entries.iter().rposition(|e| e.stage == stage).map_or(self.entries.len(), |i| i + 1),
			Order::Before(other) => self.position_in(stage, other),
			Order::After(other) => self.position_in(stage, other) + 1,
		};
		self.entries.insert(at, Entry { stage, name, enabled: true, system });
		self
	}

	/// Takes a system out of the schedule.
	pub fn remove(&mut self, name: &str) -> Option<Box<S>> {
		self.position(name).map(|i| self.entries.remove(i).system)
	}

	/// Turns a system on or off; returns false when there is no such system.
	pub fn set_enabled(&mut self, name: &str, enabled: bool) -> bool {
		self.position(name).map(|i| self.entries[i].enabled = enabled).is_some()
	}

	pub fn is_enabled(&self, name: &str) -> bool {
		self.position(name).is_some_and(|i| self.entries[i].enabled)
	}

	/// The names of the systems of `stage`, in the order they run.
	pub fn names(&self, stage: Stage) -> impl Iterator<Item = &'static str> + '_ {
		self.entries.iter().filter(move |e| e.stage == stage).map(|e| e.name)
	}

	/// Calls `run` with every enabled system of `stage`, in order.
	pub fn run(&mut self, stage: Stage, mut run: impl FnMut(&'static str, &mut S)) {
		for entry in self.entries.iter_mut().filter(|e| e.stage == stage && e.enabled) {
			run(entry.name, &mut entry.system);
		}
	}

	fn position(&self, name: &str) -> Option<usize> {
		self.entries.iter().position(|e| e.name == name)
	}

	fn position_in(&self, stage: Stage, name: &str) -> usize {
		match self.position(name) {
			Some(i) if self.entries[i].stage == stage => i,
			_ => mochi_panic!("No system `{name}` in stage {stage:?}"),
		}
	}
}
