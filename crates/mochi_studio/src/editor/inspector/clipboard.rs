// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use std::mem::discriminant;
use std::sync::{Arc, Mutex};

use mochi_files::mscene_raw::{RawComponent, RawEntity};
use nimbus::core::{Anchor, ObjectID, TaskQueue, UiTree};
use nimbus::math::Color;
use nimbus::ui::{Button, ButtonVariant, HBox};

use super::super::console::push_console_log;
use super::super::hierarchy::rebuild_hierarchy;
use super::super::state::EditorState;
use super::super::viewport::{sync_gizmo_from_selection, update_header_and_status};
use super::rebuild_inspector;


/// Replaces components of the same kind and appends the rest. Scripts stack (an entity may run several),
/// so only an identical script path is skipped. Returns how many components were applied
pub fn paste_components(target: &mut RawEntity, comps: &[RawComponent]) -> usize {
	let mut applied = 0;
	for comp in comps {
		if let RawComponent::Script { path, .. } = comp {
			let duplicate = target
				.components
				.iter()
				.any(|c| matches!(c, RawComponent::Script { path: p, .. } if p == path));
			if !duplicate {
				target.components.push(comp.clone());
				applied += 1;
			}
			continue;
		}
		match target.components.iter_mut().find(|c| discriminant(*c) == discriminant(comp)) {
			Some(existing) => *existing = comp.clone(),
			None => target.components.push(comp.clone()),
		}
		applied += 1;
	}
	applied
}

pub fn build_clipboard_row(tree: &mut UiTree, parent: ObjectID, idx: usize, state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue) {
	let (own_count, clip_count) = {
		let guard = state.lock().unwrap();
		let own = guard.scene.entities.get(idx).map_or(0, |e| e.components.len());
		(own, guard.component_clipboard.len())
	};

	let row = tree.insert_child(parent, HBox::builder().spacing(8.0).color(Color::TRANSPARENT).build());
	tree.set_anchor(row, Some(Anchor::TopFill));

	{
		let state = Arc::clone(state);
		let tasks = tasks.clone();
		tree.insert_child(
			row,
			Button::builder()
				.text(format!("Bileşenleri Kopyala ({own_count})"))
				.font_size(12.0)
				.variant(ButtonVariant::Outlined)
				.on_click(move || {
					let count = {
						let mut guard = state.lock().unwrap();
						let comps = guard.scene.entities.get(idx).map(|e| e.components.clone()).unwrap_or_default();
						let n = comps.len();
						guard.component_clipboard = comps;
						n
					};
					let st = Arc::clone(&state);
					let tk = tasks.clone();
					tasks.push_tree(move |tree| {
						update_header_and_status(tree, &st, Some(format!("{count} bileşen panoya kopyalandı")));
						rebuild_inspector(tree, &st, &tk);
					});
				})
				.build(),
		);
	}

	if clip_count > 0 {
		let state = Arc::clone(state);
		let tasks = tasks.clone();
		tree.insert_child(
			row,
			Button::builder()
				.text(format!("Yapıştır ({clip_count})"))
				.font_size(12.0)
				.variant(ButtonVariant::Tonal)
				.on_click(move || {
					let applied = {
						let mut guard = state.lock().unwrap();
						let clip = guard.component_clipboard.clone();
						guard.record_undo("Bileşenleri Yapıştır");
						let applied = guard.scene.entities.get_mut(idx).map_or(0, |e| paste_components(e, &clip));
						if applied > 0 {
							guard.dirty = true;
							guard.reload_viewport_scene();
						}
						applied
					};
					let st = Arc::clone(&state);
					let tk = tasks.clone();
					tasks.push_tree(move |tree| {
						let msg = format!("{applied} bileşen yapıştırıldı");
						push_console_log(tree, &st, "ECS", &msg);
						update_header_and_status(tree, &st, Some(msg));
						rebuild_hierarchy(tree, &st);
						rebuild_inspector(tree, &st, &tk);
						sync_gizmo_from_selection(tree, &st);
					});
				})
				.build(),
		);
	}
}


#[cfg(test)]
mod tests {
	use super::*;

	fn script(path: &str) -> RawComponent {
		RawComponent::Script {
			path: path.into(),
			is_active: true,
		}
	}

	#[test]
	fn paste_replaces_same_kind_appends_new_and_stacks_scripts() {
		let mut target = RawEntity {
			components: vec![
				RawComponent::from_character_controller_desc(&Default::default()),
				script("scripts/a.qw"),
			],
			..Default::default()
		};
		let tall = mochi_files::mscene::CharacterControllerDesc {
			height: 2.5,
			..Default::default()
		};
		let clip = vec![
			RawComponent::from_character_controller_desc(&tall),
			script("scripts/a.qw"),
			script("scripts/b.qw"),
		];

		assert_eq!(paste_components(&mut target, &clip), 2);
		assert_eq!(target.components.len(), 3);
		let cc = target.components[0].to_character_controller_desc().unwrap();
		assert_eq!(cc.height, 2.5);
		assert!(matches!(&target.components[2], RawComponent::Script { path, .. } if path == "scripts/b.qw"));
	}
}
