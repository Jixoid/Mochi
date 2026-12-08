// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use std::sync::{Arc, Mutex};

use mochi_files::mscene_raw::{RawComponent, RawEntity};
use nimbus::core::{ObjectID, TaskQueue, UiTree};

use crate::editor::state::EditorState;


#[derive(Clone, Debug, PartialEq)]
pub enum MultiFieldState<T> {
	Uniform(T),
	Mixed,
}

impl<T: PartialEq> MultiFieldState<T> {
	pub fn from_values(mut iter: impl Iterator<Item = T>) -> Option<Self> {
		let first = iter.next()?;
		for next in iter {
			if next != first {
				return Some(Self::Mixed);
			}
		}
		Some(Self::Uniform(first))
	}

	pub fn display_or_mixed(&self, format_val: impl FnOnce(&T) -> String) -> String {
		match self {
			Self::Uniform(v) => format_val(v),
			Self::Mixed => "—".to_string(),
		}
	}
}


pub trait ComponentInspector: Send + Sync {
	fn id(&self) -> &'static str;
	fn label(&self) -> &'static str;
	fn matches(&self, component: &RawComponent) -> bool;
	fn draw(
		&self,
		tree: &mut UiTree,
		parent: ObjectID,
		comp_index: usize,
		component: &RawComponent,
		state: &Arc<Mutex<EditorState>>,
		tasks: &TaskQueue,
	);
}


#[derive(Default)]
pub struct InspectorRegistry {
	inspectors: Vec<Box<dyn ComponentInspector>>,
}

impl InspectorRegistry {
	pub fn new() -> Self {
		Self { inspectors: Vec::new() }
	}

	pub fn register(&mut self, inspector: impl ComponentInspector + 'static) {
		self.inspectors.push(Box::new(inspector));
	}

	pub fn find_for(&self, component: &RawComponent) -> Option<&dyn ComponentInspector> {
		self.inspectors.iter().find(|i| i.matches(component)).map(|b| b.as_ref())
	}

	pub fn len(&self) -> usize {
		self.inspectors.len()
	}

	pub fn is_empty(&self) -> bool {
		self.inspectors.is_empty()
	}

	pub fn shared_component_labels(&self, selected: &[&RawEntity]) -> Vec<&'static str> {
		if selected.is_empty() {
			return Vec::new();
		}
		self
			.inspectors
			.iter()
			.filter(|insp| selected.iter().all(|e| e.components.iter().any(|c| insp.matches(c))))
			.map(|insp| insp.label())
			.collect()
	}
}


#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn multi_field_state_distinguishes_uniform_and_mixed() {
		let same = MultiFieldState::from_values([1.5f32, 1.5, 1.5].into_iter()).unwrap();
		assert_eq!(same, MultiFieldState::Uniform(1.5));
		assert_eq!(same.display_or_mixed(|v| format!("{v:.1}")), "1.5");

		let mixed = MultiFieldState::from_values([1.5f32, 2.0, 1.5].into_iter()).unwrap();
		assert_eq!(mixed, MultiFieldState::Mixed);
		assert_eq!(mixed.display_or_mixed(|v| format!("{v:.1}")), "—");
	}
}
