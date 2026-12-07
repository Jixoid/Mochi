// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with QW. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use std::sync::{Arc, Mutex};

use nimbus::core::{Anchor, UiTree};
use nimbus::math::Color;
use nimbus::theme::{DColor, MonetRole};
use nimbus::ui::Text;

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
		let module_tag = msg
			.split_whitespace()
			.find(|tok| tok.starts_with('@'))
			.map(|s| s.to_string());

		if let Some(last) = self.entries.last_mut()
			&& last.level == level
			&& last.message == msg
		{
			last.count += 1;
			return;
		}
		self.entries.push(ConsoleEntry {
			level: level.to_string(),
			module_tag,
			message: msg.to_string(),
			count: 1,
		});
	}

	pub fn filtered(&self) -> Vec<&ConsoleEntry> {
		let needle = self.search_query.trim().to_lowercase();
		self.entries
			.iter()
			.filter(|e| {
				if let Some(ref lvl) = self.level_filter
					&& !e.level.eq_ignore_ascii_case(lvl)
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


pub fn push_console_log(tree: &mut UiTree, state: &Arc<Mutex<EditorState>>, level: &str, msg: &str) {
	let Some(console_id) = state.lock().unwrap().ids.map(|i| i.console_log_list) else {
		return;
	};
	let color = match level {
		"OK" => DColor::from(Color::new(0.32, 0.78, 0.48, 1.0)),
		"ERR" => DColor::from(MonetRole::Error),
		"ECS" | "UI" | "UNDO" | "VFS" | "EXPORT" => DColor::from(MonetRole::Primary),
		_ => DColor::from(MonetRole::OnSurfaceVariant),
	};
	let txt_id = tree.insert_child(
		console_id,
		Text::builder()
			.text(format!("[{level}] {msg}"))
			.font_size(12.0)
			.color(color)
			.build(),
	);
	tree.set_anchor(txt_id, Some(Anchor::TopFill));
	tree.needs_layout = true;
	tree.needs_redraw = true;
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
