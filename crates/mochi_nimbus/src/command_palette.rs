// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use serde::{Deserialize, Serialize};


#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CommandCategory {
	Action,
	Scene,
	Asset,
	Entity,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PaletteCommand {
	pub id: String,
	pub title: String,
	pub category: CommandCategory,
	pub shortcut: Option<String>,
}

#[derive(Default, Clone, Debug)]
pub struct CommandPalette {
	commands: Vec<PaletteCommand>,
}

impl CommandPalette {
	pub fn new() -> Self {
		Self { commands: Vec::new() }
	}

	pub fn register(&mut self, cmd: PaletteCommand) {
		if let Some(existing) = self.commands.iter_mut().find(|c| c.id == cmd.id) {
			*existing = cmd;
		} else {
			self.commands.push(cmd);
		}
	}

	pub fn clear(&mut self) {
		self.commands.clear();
	}

	pub fn len(&self) -> usize {
		self.commands.len()
	}

	pub fn is_empty(&self) -> bool {
		self.commands.is_empty()
	}

	pub fn search(&self, query: &str) -> Vec<&PaletteCommand> {
		let q = query.trim().to_ascii_lowercase();
		if q.is_empty() {
			return self.commands.iter().collect();
		}

		let mut scored: Vec<(i32, &PaletteCommand)> = self
			.commands
			.iter()
			.filter_map(|cmd| fuzzy_score(&cmd.title.to_ascii_lowercase(), &q).map(|s| (s, cmd)))
			.collect();

		scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.title.cmp(&b.1.title)));
		scored.into_iter().map(|(_, c)| c).collect()
	}
}

fn fuzzy_score(haystack: &str, needle: &str) -> Option<i32> {
	if haystack == needle {
		return Some(1000);
	}
	if haystack.starts_with(needle) {
		return Some(500 - (haystack.len() as i32 - needle.len() as i32));
	}
	if let Some(pos) = haystack.find(needle) {
		return Some(300 - pos as i32);
	}

	let mut h_chars = haystack.chars().enumerate();
	let mut score = 0i32;
	let mut prev_idx: Option<usize> = None;

	for nc in needle.chars() {
		let found = h_chars.find(|&(_, hc)| hc == nc);
		let (idx, _) = found?;
		score += 10;
		if let Some(p) = prev_idx
			&& idx == p + 1
		{
			score += 15;
		}
		prev_idx = Some(idx);
	}
	Some(score)
}


#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn command_palette_ranks_exact_and_prefix_before_subsequence() {
		let mut pal = CommandPalette::new();
		pal.register(PaletteCommand {
			id: "scene.save".into(),
			title: "Save Scene".into(),
			category: CommandCategory::Action,
			shortcut: Some("Ctrl+S".into()),
		});
		pal.register(PaletteCommand {
			id: "asset.shader".into(),
			title: "Reload Shaders".into(),
			category: CommandCategory::Action,
			shortcut: None,
		});
		pal.register(PaletteCommand {
			id: "entity.sun".into(),
			title: "Sun Light".into(),
			category: CommandCategory::Entity,
			shortcut: None,
		});

		let res = pal.search("save");
		assert_eq!(res.len(), 1);
		assert_eq!(res[0].id, "scene.save");

		let sub = pal.search("ssc"); // matches "Save Scene"
		assert_eq!(sub.len(), 1);
		assert_eq!(sub[0].id, "scene.save");
	}
}
