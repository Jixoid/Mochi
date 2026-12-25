// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use nimbus::core::UiTree;
use nimbus::theme::{DColor, MonetRole};
use nimbus::ui::{TreeItem, TreeView};

use super::scene::{Node, NodeSource};
use super::state::{EditorState, entity_badge_and_color, entity_display_name};


pub fn rebuild_hierarchy(tree: &mut UiTree, state: &Arc<Mutex<EditorState>>) {
	let (ids, scene_name, view, selected, all, badge) = {
		let mut guard = state.lock().unwrap();
		let Some(ids) = guard.ids else { return };
		let selected = guard.selected_index.map(|i| [vec![0, i], guard.selected_positions().to_vec()].concat());
		let all: Vec<_> = guard.multi_selection.iter().map(|p| [&[0], p.as_slice()].concat()).collect();
		(ids, guard.entry.title.clone(), guard.view(), selected, all, if guard.has_scene() { "Scene" } else { "No Scene" })
	};

	if let Some(tv) = tree.get_widget_mut::<TreeView>(ids.hierarchy_tree) {
		let mut expanded = HashSet::new();
		collect_expanded(&tv.items, &mut expanded);
		if let Some(path) = &selected {
			// Ancestors of the selection stay open so it is visible.
			for len in 2..path.len() {
				expanded.insert(item_id(&path[1..len]));
			}
		}
		let items = view.iter().enumerate().map(|(i, node)| item(node, &[i], &expanded)).collect();
		let root = TreeItem::new(scene_name)
			.with_id("root")
			.expanded(true)
			.badge(badge)
			.color(DColor::from(MonetRole::Primary))
			.children(items);
		tv.items = vec![root];
		tv.selection = if all.is_empty() { selected.iter().cloned().collect() } else { all };
		tv.selected = selected;
	}

	tree.needs_layout = true;
	tree.needs_redraw = true;
}

/// Tree item id of a hierarchy position: the scene entity index, then child positions (`"3/0/1"`).
fn item_id(positions: &[usize]) -> String {
	positions.iter().map(usize::to_string).collect::<Vec<_>>().join("/")
}

/// The hierarchy positions of a tree item id.
pub fn parse_item_id(id: &str) -> Option<Vec<usize>> {
	id.split('/').map(|p| p.parse().ok()).collect()
}

fn item(node: &Node, positions: &[usize], expanded: &HashSet<String>) -> TreeItem {
	let (badge, color) = entity_badge_and_color(&node.entity);
	let mut label = entity_display_name(&node.entity, *positions.last().unwrap_or(&0));
	if !node.overridden.is_empty() {
		label.push_str(" *");
	}
	let color = match node.source {
		NodeSource::Own(_) => color,
		NodeSource::Inner { .. } | NodeSource::ReadOnly => DColor::from(MonetRole::OnSurfaceVariant),
	};
	let id = item_id(positions);
	let children = node
		.children
		.iter()
		.enumerate()
		.map(|(i, c)| item(c, &[positions, &[i]].concat(), expanded))
		.collect();
	TreeItem::new(label)
		.expanded(expanded.contains(&id))
		.with_id(id)
		.badge(badge)
		.color(color)
		.children(children)
}

pub(super) fn collect_expanded(items: &[TreeItem], out: &mut HashSet<String>) {
	for item in items {
		if item.expanded {
			out.insert(item.id.clone());
		}
		collect_expanded(&item.children, out);
	}
}
