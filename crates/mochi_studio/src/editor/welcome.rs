// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın
//! The page in the middle before a scene is open: the start scene, recent files and new ones.


use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use nimbus::core::{Anchor, ObjectID, TaskQueue, UiTree};
use nimbus::math::Color;
use nimbus::theme::{DColor, MonetRole};
use nimbus::ui::{Button, ButtonVariant, Check, HBox, Text, VBox};
use serde::{Deserialize, Serialize};

use super::actions;
use super::files::{new_file, open_file};
use super::inspector::fields::insert_label;
use super::state::{EditorState, clear_children};


const MOST_RECENT: usize = 8;

/// What Studio remembers between runs about the files that were open.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Recent {
	/// Studio opens the last scene of a project instead of this page.
	pub open_last_scene: bool,
	/// Project paths by project folder, the newest first.
	files: BTreeMap<String, Vec<String>>,
}

impl Recent {
	fn path() -> PathBuf {
		crate::projects::studio_dirs(&std::env::temp_dir().join("mochi")).state().join("recent_files.ron")
	}

	pub fn load() -> Self {
		std::fs::read_to_string(Self::path()).ok().and_then(|t| ron::from_str(&t).ok()).unwrap_or_default()
	}

	pub fn change(change: impl FnOnce(&mut Self)) {
		let mut recent = Self::load();
		change(&mut recent);
		let path = Self::path();
		let _ = path.parent().map(std::fs::create_dir_all);
		if let Ok(text) = ron::ser::to_string_pretty(&recent, ron::ser::PrettyConfig::default()) {
			let _ = std::fs::write(path, text);
		}
	}

	fn add(&mut self, project: &Path, file: &str) {
		let files = self.files.entry(project.to_string_lossy().into_owned()).or_default();
		files.retain(|f| f != file);
		files.insert(0, file.to_string());
		files.truncate(MOST_RECENT);
	}

	/// The files that still exist.
	fn of(&self, project: &Path) -> Vec<String> {
		let files = self.files.get(project.to_string_lossy().as_ref());
		files.into_iter().flatten().filter(|f| project.join(f).is_file()).cloned().collect()
	}

	pub fn last_scene(&self, project: &Path) -> Option<PathBuf> {
		self.of(project).into_iter().find(|f| f.ends_with(".mscene.ron")).map(|f| project.join(f))
	}
}

/// Puts a file that was opened at the top of the list.
pub fn remember(state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue, file: &str) {
	let project = state.lock().unwrap().entry.project_dir.clone();
	Recent::change(|r| r.add(&project, file));
	let (state, own) = (Arc::clone(state), tasks.clone());
	tasks.push_tree(move |tree| refresh(tree, &state, &own));
}

pub fn refresh(tree: &mut UiTree, state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue) {
	let (page, name, project, start) = {
		let guard = state.lock().unwrap();
		let Some(ids) = guard.ids else { return };
		let start = guard.project_config.scene.start_scene.trim_start_matches("./").to_string();
		(ids.welcome_page, guard.project.title.clone(), guard.project.project_dir.clone(), start)
	};
	clear_children(tree, page);
	let recent = Recent::load();

	tree.insert_child(page, Text::builder().text(name).font_size(26.0).build());
	insert_label(tree, page, &project.to_string_lossy());

	let row = insert_row(tree, page);
	if project.join(&start).is_file() {
		let (st, tk) = (Arc::clone(state), tasks.clone());
		insert_button(tree, row, "Open the Start Scene", ButtonVariant::Filled, move || open_file(&st, &tk, &start));
	}
	for (text, id) in [("Go to Anything", "CommandPalette"), ("Project Settings", "ProjectSettings"), ("Shortcuts", "HelpShortcuts")] {
		let st = Arc::clone(state);
		insert_button(tree, row, text, ButtonVariant::Outlined, move || actions::run(&st, id));
	}

	insert_heading(tree, page, "New");
	let row = insert_row(tree, page);
	for (text, id) in [("Scene", "NewScene"), ("Script", "NewScript"), ("Material", "NewMaterial"), ("Surface Shader", "NewShader")] {
		let (st, tk) = (Arc::clone(state), tasks.clone());
		insert_button(tree, row, text, ButtonVariant::Tonal, move || new_file(&st, &tk, id));
	}

	insert_heading(tree, page, "Recent");
	let files = recent.of(&project);
	if files.is_empty() {
		insert_label(tree, page, "Files that you open are listed here.");
	}
	for file in files {
		let (st, tk, text) = (Arc::clone(state), tasks.clone(), file.clone());
		insert_button(tree, page, &text, ButtonVariant::Outlined, move || open_file(&st, &tk, &file));
	}

	let last = Check::builder().text("Open the last scene at start instead of this page").checked(recent.open_last_scene);
	tree.insert_child(page, last.on_changed(|on: bool| Recent::change(|r| r.open_last_scene = on)).build());
	tree.needs_layout = true;
	tree.needs_redraw = true;
}

fn insert_heading(tree: &mut UiTree, parent: ObjectID, text: &str) {
	tree.insert_child(parent, Text::builder().text(text).font_size(16.0).color(DColor::from(MonetRole::Primary)).build());
}

fn insert_row(tree: &mut UiTree, parent: ObjectID) -> ObjectID {
	tree.insert_child(parent, HBox::builder().spacing(8.0).color(Color::TRANSPARENT).build())
}

fn insert_button(tree: &mut UiTree, parent: ObjectID, text: &str, variant: ButtonVariant, run: impl Fn() + Send + Sync + 'static) {
	tree.insert_child(parent, Button::builder().text(text).variant(variant).on_click(run).build());
}

/// The empty page inside the pane in the middle.
pub fn insert_page(tree: &mut UiTree, pane: ObjectID) -> ObjectID {
	let page = VBox::builder().spacing(10.0).padding(32.0).scrollable(true).color(Color::TRANSPARENT).build();
	let page = tree.insert_child(pane, page);
	tree.set_anchor(page, Some(Anchor::Fill));
	page
}


#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn the_newest_file_comes_first_and_lost_ones_are_left_out() {
		let project = std::env::temp_dir().join(format!("mochi_recent_{}", std::process::id()));
		std::fs::create_dir_all(&project).unwrap();
		for name in ["a.mscene.ron", "b.qw"] {
			std::fs::write(project.join(name), "").unwrap();
		}
		let mut recent = Recent::default();
		for file in ["b.qw", "a.mscene.ron", "gone.qw", "b.qw"] {
			recent.add(&project, file);
		}
		assert_eq!(recent.of(&project), ["b.qw", "a.mscene.ron"]);
		assert_eq!(recent.last_scene(&project), Some(project.join("a.mscene.ron")));
		let _ = std::fs::remove_dir_all(project);
	}
}
