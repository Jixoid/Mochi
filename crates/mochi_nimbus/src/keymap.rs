// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};


#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct KeyCombo {
	pub ctrl: bool,
	pub shift: bool,
	pub alt: bool,
	pub key: String,
}

impl KeyCombo {
	pub fn new(ctrl: bool, shift: bool, alt: bool, key: impl Into<String>) -> Self {
		Self {
			ctrl,
			shift,
			alt,
			key: key.into().to_ascii_uppercase(),
		}
	}

	pub fn display(&self) -> String {
		let mut parts = Vec::new();
		if self.ctrl {
			parts.push("Ctrl");
		}
		if self.shift {
			parts.push("Shift");
		}
		if self.alt {
			parts.push("Alt");
		}
		parts.push(&self.key);
		parts.join("+")
	}
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Keymap {
	pub bindings: BTreeMap<String, KeyCombo>,
}

impl Default for Keymap {
	fn default() -> Self {
		let mut bindings = BTreeMap::new();
		bindings.insert("studio.command_palette".into(), KeyCombo::new(true, false, false, "K"));
		bindings.insert("scene.save".into(), KeyCombo::new(true, false, false, "S"));
		bindings.insert("edit.undo".into(), KeyCombo::new(true, false, false, "Z"));
		bindings.insert("edit.redo".into(), KeyCombo::new(true, false, false, "Y"));
		bindings.insert("edit.duplicate".into(), KeyCombo::new(true, false, false, "D"));
		bindings.insert("edit.delete".into(), KeyCombo::new(false, false, false, "DELETE"));
		bindings.insert("gizmo.translate".into(), KeyCombo::new(false, false, false, "W"));
		bindings.insert("gizmo.rotate".into(), KeyCombo::new(false, false, false, "E"));
		bindings.insert("gizmo.scale".into(), KeyCombo::new(false, false, false, "R"));
		bindings.insert("viewport.focus".into(), KeyCombo::new(false, false, false, "F"));
		bindings.insert("pie.toggle".into(), KeyCombo::new(false, false, false, "F5"));
		Self { bindings }
	}
}

impl Keymap {
	pub fn bind(&mut self, action_id: impl Into<String>, combo: KeyCombo) {
		self.bindings.insert(action_id.into(), combo);
	}

	pub fn action_for(&self, combo: &KeyCombo) -> Option<&str> {
		self.bindings.iter().find(|(_, c)| *c == combo).map(|(k, _)| k.as_str())
	}

	pub fn shortcut_label(&self, action_id: &str) -> Option<String> {
		self.bindings.get(action_id).map(KeyCombo::display)
	}

	pub fn conflicts(&self) -> Vec<(String, String, KeyCombo)> {
		let mut by_combo: BTreeMap<&KeyCombo, Vec<&str>> = BTreeMap::new();
		for (action, combo) in &self.bindings {
			by_combo.entry(combo).or_default().push(action.as_str());
		}
		let mut out = Vec::new();
		for (combo, actions) in by_combo {
			if actions.len() > 1 {
				for i in 0..actions.len() {
					for j in (i + 1)..actions.len() {
						out.push((actions[i].to_string(), actions[j].to_string(), combo.clone()));
					}
				}
			}
		}
		out
	}

	pub fn save_ron(&self, path: &Path) -> Result<(), String> {
		let txt = ron::ser::to_string_pretty(self, ron::ser::PrettyConfig::default()).map_err(|e| format!("{e}"))?;
		if let Some(parent) = path.parent() {
			std::fs::create_dir_all(parent).map_err(|e| format!("{e}"))?;
		}
		std::fs::write(path, txt).map_err(|e| format!("{e}"))
	}

	pub fn load_ron(path: &Path) -> Result<Self, String> {
		let txt = std::fs::read_to_string(path).map_err(|e| format!("{e}"))?;
		ron::from_str(&txt).map_err(|e| format!("{e}"))
	}
}


#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn default_keymap_has_no_conflicts_and_detects_duplicates() {
		let mut km = Keymap::default();
		assert!(km.conflicts().is_empty());
		assert_eq!(km.shortcut_label("studio.command_palette").as_deref(), Some("Ctrl+K"));
		assert_eq!(km.action_for(&KeyCombo::new(true, false, false, "s")), Some("scene.save"));

		km.bind("custom.action", KeyCombo::new(true, false, false, "S"));
		assert_eq!(km.conflicts().len(), 1);
	}
}
