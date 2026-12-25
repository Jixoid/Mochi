// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::sync::{Arc, Mutex};

use mochi::except::LogType;
use nimbus::core::{Anchor, TaskQueue, UiTree};
use nimbus::math::Color;
use nimbus::theme::{DColor, MonetRole};
use nimbus::ui::{Text, VBox};

use super::state::EditorState;


#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConsoleEntry {
	pub level: String,
	pub module_tag: Option<String>,
	pub message: String,
	pub count: usize,
}

#[derive(Default, Debug)]
pub struct ConsoleBuffer {
	pub entries: Vec<ConsoleEntry>,
	pub level_filter: Option<String>,
	pub tag_filter: Option<String>,
	pub search_query: String,
}

impl ConsoleBuffer {
	pub fn push(&mut self, level: &str, msg: &str) {
		let module_tag = msg.split_whitespace().find(|tok| tok.starts_with('@')).map(|s| s.to_string());

		if let Some(last) = self.entries.last_mut()
			&& last.level == level
			&& last.message == msg
		{
			last.count += 1;
			return;
		}
		if self.entries.len() >= KEPT {
			self.entries.drain(..KEPT / 4);
		}
		self.entries.push(ConsoleEntry {
			level: if level == "ERROR" { "ERR" } else { level }.to_string(),
			module_tag,
			message: msg.to_string(),
			count: 1,
		});
	}

	pub fn filtered(&self) -> Vec<&ConsoleEntry> {
		let needle = self.search_query.trim().to_lowercase();
		self
			.entries
			.iter()
			.filter(|e| {
				if let Some(ref lvl) = self.level_filter
					&& !e.level.eq_ignore_ascii_case(lvl)
					&& !(lvl == "WARN" && e.level == "ERR")
				{
					return false;
				}
				if let Some(ref tag) = self.tag_filter
					&& e.module_tag.as_deref() != Some(tag.as_str())
				{
					return false;
				}
				needle.is_empty() || e.message.to_lowercase().contains(&needle)
			})
			.collect()
	}

	pub fn format_entry(e: &ConsoleEntry) -> String {
		if e.count > 1 {
			format!("[{}] {} (x{})", e.level, e.message, e.count)
		} else {
			format!("[{}] {}", e.level, e.message)
		}
	}
}



const KEPT: usize = 2000;
const SHOWN: usize = 300;

pub fn push_console_log(tree: &mut UiTree, state: &Arc<Mutex<EditorState>>, level: &str, msg: &str) {
	state.lock().unwrap().console.push(level, msg);
	refresh_console(tree, state);
}

/// Shows the newest messages that pass the filter.
pub fn refresh_console(tree: &mut UiTree, state: &Arc<Mutex<EditorState>>) {
	let (list, lines) = {
		let guard = state.lock().unwrap();
		let Some(ids) = guard.ids else { return };
		let filtered = guard.console.filtered();
		let from = filtered.len().saturating_sub(SHOWN);
		let line = |e: &&ConsoleEntry| (e.level.clone(), ConsoleBuffer::format_entry(e));
		(ids.console_log_list, filtered[from..].iter().map(line).collect::<Vec<_>>())
	};
	let follow = tree.get_widget::<VBox>(list).is_none_or(|l| l.scroll.target_offset() >= l.scroll.max_offset() - 24.0);
	super::state::clear_children(tree, list);
	for (level, text) in lines {
		let color = match level.as_str() {
			"OK" => DColor::from(Color::new(0.32, 0.78, 0.48, 1.0)),
			"ERR" => DColor::from(MonetRole::Error),
			"WARN" => DColor::from(Color::new(0.95, 0.74, 0.32, 1.0)),
			"INFO" => DColor::from(MonetRole::OnSurface),
			_ => DColor::from(MonetRole::OnSurfaceVariant),
		};
		let line = tree.insert_child(list, Text::builder().text(text).font_size(12.0).color(color).build());
		tree.set_anchor(line, Some(Anchor::TopFill));
	}
	// Past the end: the list stops at its last line.
	if follow && let Some(list) = tree.get_widget_mut::<VBox>(list) {
		list.scroll.snap_to(1.0e9);
	}
	tree.needs_layout = true;
	tree.needs_redraw = true;
}

/// Shows what the engine logs from now on (from `Display` up) in the console too.
pub fn forward_engine_log(state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue) {
	let (state, tasks) = (Arc::downgrade(state), tasks.clone());
	mochi::except::set_log_sink(move |kind, tag, message| {
		let level = match kind {
			LogType::Verbose | LogType::Log => return,
			LogType::Display => "INFO",
			LogType::Warning => "WARN",
			LogType::Error | LogType::Panic => "ERR",
		};
		let (state, text) = (state.clone(), format!("@{tag} {message}"));
		tasks.push_tree(move |tree| {
			if let Some(state) = state.upgrade() {
				push_console_log(tree, &state, level, &text);
			}
		});
	});
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn console_buffer_groups_duplicates_and_filters_by_tag() {
		let mut buf = ConsoleBuffer::default();
		buf.push("WARN", "@RENDER frame drop");
		buf.push("WARN", "@RENDER frame drop");
		buf.push("ERR", "@SCRIPT missing symbol");
		assert_eq!(buf.entries.len(), 2);
		assert_eq!(buf.entries[0].count, 2);
		assert_eq!(ConsoleBuffer::format_entry(&buf.entries[0]), "[WARN] @RENDER frame drop (x2)");

		buf.tag_filter = Some("@SCRIPT".to_string());
		let filtered = buf.filtered();
		assert_eq!(filtered.len(), 1);
		assert_eq!(filtered[0].level, "ERR");
	}
}
