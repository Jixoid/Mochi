// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


//! Undo history per user: everyone undoes only their own steps.


use std::collections::HashMap;
use std::time::{Duration, Instant};

use crate::UserId;
use crate::ops::{Op, Slot};


const MAX_STEPS: usize = 64;
/// Edits with the same merge key closer than this become one step (a slider drag).
const MERGE_WINDOW: Duration = Duration::from_millis(600);


pub(crate) struct Step {
	pub(crate) label: String,
	pub(crate) forward: Vec<Op>,
	/// Applied in order, undoes `forward`.
	pub(crate) inverse: Vec<Op>,
	pub(crate) merge: Option<String>,
	pub(crate) at: Instant,
}

impl Step {
	pub(crate) fn new(label: String, merge: Option<String>, at: Instant) -> Self {
		Self {
			label,
			forward: Vec::new(),
			inverse: Vec::new(),
			merge,
			at,
		}
	}

	/// Adds ops applied after the step's own; `inverse` undoes them.
	pub(crate) fn extend(&mut self, forward: Vec<Op>, mut inverse: Vec<Op>) {
		self.forward.extend(forward);
		inverse.append(&mut self.inverse);
		self.inverse = inverse;
	}
}


#[derive(Default)]
pub(crate) struct History {
	undo: HashMap<UserId, Vec<Step>>,
	redo: HashMap<UserId, Vec<Step>>,
}

impl History {
	pub(crate) fn record(&mut self, user: &UserId, step: Step) {
		self.redo.remove(user);
		let stack = self.undo.entry(user.clone()).or_default();
		if let Some(last) = stack.last_mut()
			&& step.merge.is_some()
			&& last.merge == step.merge
			&& step.at.duration_since(last.at) <= MERGE_WINDOW
		{
			last.at = step.at;
			last.extend(step.forward, step.inverse);
			return;
		}
		if stack.len() >= MAX_STEPS {
			stack.remove(0);
		}
		stack.push(step);
	}

	pub(crate) fn pop(&mut self, user: &UserId, redo: bool) -> Option<Step> {
		let stacks = if redo { &mut self.redo } else { &mut self.undo };
		stacks.get_mut(user)?.pop()
	}

	/// Puts a step undone (`to_redo`) or redone back on the other stack.
	pub(crate) fn push(&mut self, user: &UserId, mut step: Step, to_redo: bool) {
		step.merge = None;
		let stacks = if to_redo { &mut self.redo } else { &mut self.undo };
		stacks.entry(user.clone()).or_default().push(step);
	}
}


#[derive(PartialEq)]
enum Target<'a> {
	Entity(u64),
	Entry(&'a Slot, &'a str),
}

fn target(op: &Op) -> Target<'_> {
	match op {
		Op::Insert { entity, .. } => Target::Entity(entity.id.unwrap_or(0)),
		Op::Remove { id } | Op::Replace { id, .. } => Target::Entity(*id),
		Op::SetEntry { slot, component, .. } => Target::Entry(slot, component),
	}
}

/// The ops of `ops` whose effect is still visible after all of them ran: the last one per entity or component entry.
pub(crate) fn final_ops(ops: &[Op]) -> Vec<&Op> {
	let mut seen: Vec<Target> = Vec::new();
	let mut out = Vec::new();
	for op in ops.iter().rev() {
		let t = target(op);
		if !seen.contains(&t) {
			seen.push(t);
			out.push(op);
		}
	}
	out
}
