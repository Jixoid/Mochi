// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


//! The window that offers components to add, by category.


use nimbus::core::UiTree;
use nimbus::ext::inspector::{PickerItem, SearchPicker};
use nimbus::math::Vec2;

use super::inspector::reflect_ui::{registry, title_case};


const SCENE: &str = "Scene Settings";
/// Categories in the order they are listed; others follow by name, and the settings of the scene come last.
const ORDER: [&str; 9] = ["Rendering", "Lights", "2D", "Physics", "Animation", "Audio", "Navigation", "Scripting", "General"];


/// Offers the components `names`; `on_choose` gets the name of the one to add.
pub fn open_component_picker(tree: &mut UiTree, names: &[&'static str], on_choose: impl Fn(&str) + 'static) {
	SearchPicker::new(items(names), on_choose).hint("Search components...").action("Add").size(Vec2::new(620.0, 470.0)).open(tree);
}

fn items(names: &[&'static str]) -> Vec<PickerItem> {
	let place = |category: &str| match ORDER.iter().position(|c| *c == category) {
		Some(i) => i,
		None if category == SCENE => usize::MAX,
		None => ORDER.len(),
	};
	let item = |info: &mochi::ecs::ComponentInfo| PickerItem {
		id: info.name().to_string(),
		title: title_case(info.name()),
		category: if info.is_scene_setting() { SCENE } else { info.category() }.to_string(),
		about: plain(info.about()),
		note: String::new(),
	};
	let mut items: Vec<_> = registry().iter().filter(|info| names.contains(&info.name())).map(item).collect();
	items.sort_by(|a, b| (place(&a.category), &a.category, &a.title).cmp(&(place(&b.category), &b.category, &b.title)));
	items
}

/// The first paragraph of a doc comment as plain text: `[`Sprite`](path)` becomes `Sprite`.
fn plain(doc: &str) -> String {
	let paragraph = doc.split("\n\n").next().unwrap_or_default();
	let mut out = String::with_capacity(paragraph.len());
	let mut chars = paragraph.chars().peekable();
	while let Some(c) = chars.next() {
		match c {
			'`' | '[' => {}
			']' if chars.peek() == Some(&'(') => while chars.next().is_some_and(|c| c != ')') {},
			']' => {}
			'\n' => out.push(' '),
			_ => out.push(c),
		}
	}
	out.split_whitespace().collect::<Vec<_>>().join(" ")
}


#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn every_component_has_a_category_and_a_description() {
		let names: Vec<_> = registry().iter().map(|info| info.name()).collect();
		let items = items(&names);
		assert_eq!(items[0].category, "Rendering");
		for item in &items {
			assert!(ORDER.contains(&item.category.as_str()) || item.category == SCENE, "{}: {}", item.id, item.category);
			assert!(!item.about.is_empty() && !item.about.contains(['`', '[']), "{}: {:?}", item.id, item.about);
		}
	}

	#[test]
	fn descriptions_are_plain() {
		assert_eq!(plain("On the [`Sprite`](crate::Sprite)\nof `it`.\n\nMore."), "On the Sprite of it.");
	}
}
