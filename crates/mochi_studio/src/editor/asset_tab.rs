// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın
//! Tabs that edit one project file: undo, saving, and a mark for changes that are not saved.


use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use nimbus::core::{Anchor, ObjectID, TaskQueue, UiTree};
use nimbus::ext::dock::{DockArea, DockPane, DockZone};
use nimbus::math::Color;
use nimbus::ui::{Button, ButtonVariant, Dialog, HBox, Text, Toast, ToastKind};

use super::console::push_console_log;
use super::state::EditorState;


/// Takes a menu command, such as `FileSave` or `EditUndo`, and says whether it did it.
type Command = Arc<dyn Fn(&str) -> bool + Send + Sync>;

pub struct AssetTab {
	pub path: PathBuf,
	pub title: String,
	pub pane: ObjectID,
	command: Option<Command>,
	is_changed: Option<Arc<dyn Fn() -> bool + Send + Sync>>,
	/// Called when the tab is closed.
	pub on_close: Option<Box<dyn FnOnce() + Send>>,
}

impl EditorState {
	/// The commands of the asset tab in front, if one is.
	pub fn asset_command(&self) -> Option<Command> {
		let front = self.active_asset?;
		self.asset_tabs.iter().find(|t| t.pane == front)?.command.clone()
	}

	/// Notes which tab is in front. Other panels, such as the console, change nothing.
	pub fn asset_tab_activated(&mut self, title: &str) {
		let title = title.trim_end_matches(" *");
		if let Some(tab) = self.asset_tabs.iter().find(|t| t.title == title) {
			self.active_asset = Some(tab.pane);
		} else if self.open_scenes.iter().any(|t| title.starts_with(&t.entry.title)) {
			self.active_asset = None;
		}
	}

	/// Says what the menu commands do in a tab, and whether it has changes.
	pub fn bind_asset_tab(&mut self, pane: ObjectID, command: impl Fn(&str) -> bool + Send + Sync + 'static, is_changed: impl Fn() -> bool + Send + Sync + 'static) {
		if let Some(tab) = self.asset_tabs.iter_mut().find(|t| t.pane == pane) {
			tab.command = Some(Arc::new(command));
			tab.is_changed = Some(Arc::new(is_changed));
		}
	}

	pub fn path_of(&self, path: &Path) -> String {
		path.strip_prefix(&self.entry.project_dir).unwrap_or(path).to_string_lossy().replace('\\', "/")
	}
}

/// Puts a new pane into the group of `beside` and in front.
pub fn dock_beside(tree: &mut UiTree, dock_id: ObjectID, pane: ObjectID, beside: ObjectID) {
	let Some(dock) = tree.get_widget_mut::<DockArea>(dock_id) else { return };
	match dock.root.find_pane_path(beside) {
		Some(place) => _ = dock.root.dock_at(&place, pane, DockZone::Center),
		None => dock.dock_pane(pane, DockZone::Center),
	}
	dock.activate_pane(pane);
}

/// Opens a tab for `path` beside the scene, or shows the one it has. `None` if it was open already.
pub fn open_tab(tree: &mut UiTree, state: &Arc<Mutex<EditorState>>, path: &Path) -> Option<ObjectID> {
	let beside = state.lock().unwrap().ids?.welcome_pane;
	open_tab_beside(tree, state, path, beside)
}

/// [`open_tab`] with the pane whose group it joins.
pub fn open_tab_beside(tree: &mut UiTree, state: &Arc<Mutex<EditorState>>, path: &Path, beside: ObjectID) -> Option<ObjectID> {
	let (dock_id, open) = {
		let mut guard = state.lock().unwrap();
		let ids = guard.ids?;
		guard.asset_tabs.retain(|t| tree.get_widget::<DockPane>(t.pane).is_some());
		(ids.dock_area, guard.asset_tabs.iter().find(|t| t.path == path).map(|t| t.pane))
	};
	if let Some(pane) = open {
		state.lock().unwrap().active_asset = Some(pane);
		if let Some(dock) = tree.get_widget_mut::<DockArea>(dock_id) {
			dock.activate_pane(pane);
		}
		tree.needs_layout = true;
		return None;
	}
	let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
	let taken = state.lock().unwrap().asset_tabs.iter().any(|t| t.title == name);
	let title = if taken { state.lock().unwrap().path_of(path) } else { name };
	let pane = tree.insert_child(dock_id, DockPane::builder().title(&title).closable(true).slot(DockZone::Center).padding(8.0).build());
	dock_beside(tree, dock_id, pane, beside);
	let mut guard = state.lock().unwrap();
	guard.asset_tabs.push(AssetTab { path: path.to_path_buf(), title, pane, command: None, is_changed: None, on_close: None });
	guard.active_asset = Some(pane);
	tree.needs_layout = true;
	tree.needs_redraw = true;
	Some(pane)
}

/// Forgets a closed tab and asks what to do with its changes. False if `title` is not an asset tab.
pub fn tab_closed(tree: &mut UiTree, state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue, title: &str) -> bool {
	let title = title.trim_end_matches(" *");
	let mut tab = {
		let mut guard = state.lock().unwrap();
		let Some(i) = guard.asset_tabs.iter().position(|t| t.title == title) else { return false };
		let tab = guard.asset_tabs.remove(i);
		if guard.active_asset == Some(tab.pane) {
			guard.active_asset = None;
		}
		tab
	};
	tree.remove(tab.pane);
	if let Some(on_close) = tab.on_close.take() {
		on_close();
	}
	if tab.is_changed.is_some_and(|f| f())
		&& let Some(command) = tab.command
	{
		ask_to_save(tree, tasks, title, command);
	}
	true
}

fn ask_to_save(tree: &mut UiTree, tasks: &TaskQueue, title: &str, command: Command) {
	let Some(&root) = tree.roots.first() else { return };
	let dialog = tree.insert_overlay(root, Dialog::builder().title("Save Changes?").open(true).closable(false).width(420.0).build());
	tree.insert_child(dialog, Text::builder().text(format!("{title} was closed with changes that are not saved.")).build());
	let row = tree.insert_child(dialog, HBox::builder().spacing(8.0).color(Color::TRANSPARENT).build());
	for (text, variant, save) in [("Save", ButtonVariant::Filled, true), ("Discard", ButtonVariant::Outlined, false)] {
		let (tasks, command) = (tasks.clone(), Arc::clone(&command));
		let close = move || {
			if save {
				command("FileSave");
			}
			tasks.push_tree(move |tree| {
				tree.remove(dialog);
				tree.needs_layout = true;
			});
		};
		tree.insert_child(row, Button::builder().text(text).variant(variant).on_click(close).build());
	}
	tree.needs_layout = true;
}


const UNDO_STEPS: usize = 100;
/// Changes of one field that follow each other this fast are one step.
const MERGE_TIME: Duration = Duration::from_millis(900);

/// A value with its history.
struct History<T> {
	value: T,
	saved: T,
	undo: Vec<T>,
	redo: Vec<T>,
	last: Option<(String, Instant)>,
}

impl<T: Clone + PartialEq> History<T> {
	fn new(value: T) -> Self {
		Self { saved: value.clone(), value, undo: Vec::new(), redo: Vec::new(), last: None }
	}

	/// `field` names what changes; an empty one never joins the step before, and one that starts with `stroke`
	/// joins however long it takes. False if nothing changed.
	fn edit(&mut self, field: &str, change: impl FnOnce(&mut T)) -> bool {
		let before = self.value.clone();
		change(&mut self.value);
		if self.value == before {
			return false;
		}
		let joins = !field.is_empty() && self.last.as_ref().is_some_and(|(f, at)| f == field && (f.starts_with("stroke") || at.elapsed() < MERGE_TIME));
		if !joins {
			self.undo.push(before);
			if self.undo.len() > UNDO_STEPS {
				self.undo.remove(0);
			}
		}
		self.redo.clear();
		self.last = Some((field.to_string(), Instant::now()));
		true
	}

	fn step(&mut self, back: bool) -> bool {
		let (from, to) = if back { (&mut self.undo, &mut self.redo) } else { (&mut self.redo, &mut self.undo) };
		let Some(value) = from.pop() else { return false };
		to.push(std::mem::replace(&mut self.value, value));
		self.last = None;
		true
	}
}

/// Gets the value after each change, and whether the fields must show it again (after undo and the like).
type Listener<T> = Arc<dyn Fn(&mut UiTree, &T, bool) + Send + Sync>;

/// The open file of an [`AssetTab`]. Cloned handles are the same file.
pub struct FileEditor<T> {
	history: Arc<Mutex<History<T>>>,
	listener: Arc<Mutex<Option<Listener<T>>>>,
	more: Arc<Mutex<Option<Command>>>,
	pub state: Arc<Mutex<EditorState>>,
	pub tasks: TaskQueue,
	pub pane: ObjectID,
	pub path: PathBuf,
	to_file: fn(&T) -> Result<Vec<u8>, String>,
}

impl<T> Clone for FileEditor<T> {
	fn clone(&self) -> Self {
		Self {
			history: Arc::clone(&self.history),
			listener: Arc::clone(&self.listener),
			more: Arc::clone(&self.more),
			state: Arc::clone(&self.state),
			tasks: self.tasks.clone(),
			pane: self.pane,
			path: self.path.clone(),
			to_file: self.to_file,
		}
	}
}

impl<T: Clone + PartialEq + Send + 'static> FileEditor<T> {
	pub fn new(state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue, pane: ObjectID, path: &Path, value: T, to_file: fn(&T) -> Result<Vec<u8>, String>) -> Self {
		let editor = Self {
			history: Arc::new(Mutex::new(History::new(value))),
			listener: Arc::default(),
			more: Arc::default(),
			state: Arc::clone(state),
			tasks: tasks.clone(),
			pane,
			path: path.to_path_buf(),
			to_file,
		};
		if let Some(tab) = state.lock().unwrap().asset_tabs.iter_mut().find(|t| t.pane == pane) {
			let (runs, asks) = (editor.clone(), editor.clone());
			tab.command = Some(Arc::new(move |command| runs.run(command)));
			tab.is_changed = Some(Arc::new(move || asks.is_changed()));
		}
		let is_text = path.extension().is_some_and(|e| e == "ron");
		if is_text && std::fs::read_to_string(path).is_ok_and(|t| t.lines().any(|l| l.trim_start().starts_with("//"))) {
			let (state, text) = (Arc::clone(state), format!("{} has comments; saving it here drops them", editor.rel()));
			tasks.push_tree(move |tree| super::console::push_console_log(tree, &state, "WARN", &text));
		}
		editor
	}

	pub fn on_change(&self, listener: impl Fn(&mut UiTree, &T, bool) + Send + Sync + 'static) {
		*self.listener.lock().unwrap() = Some(Arc::new(listener));
	}

	/// Does more menu commands, such as `EditCopy`. It says whether it did one.
	pub fn on_command(&self, command: impl Fn(&str) -> bool + Send + Sync + 'static) {
		*self.more.lock().unwrap() = Some(Arc::new(command));
	}

	/// Menu commands go to this tab from now on.
	pub fn take_commands(&self) {
		self.state.lock().unwrap().active_asset = Some(self.pane);
	}

	pub fn get(&self) -> T {
		self.history.lock().unwrap().value.clone()
	}

	pub fn with<R>(&self, read: impl FnOnce(&T) -> R) -> R {
		read(&self.history.lock().unwrap().value)
	}

	pub fn project_dir(&self) -> PathBuf {
		self.state.lock().unwrap().entry.project_dir.clone()
	}

	/// The path in the project.
	pub fn rel(&self) -> String {
		self.state.lock().unwrap().path_of(&self.path)
	}

	/// Changes the value from one of its fields, which shows the new value already.
	pub fn edit(&self, field: &str, change: impl FnOnce(&mut T)) {
		if self.history.lock().unwrap().edit(field, change) {
			self.changed(false);
		}
	}

	/// Changes the value and shows all fields again.
	pub fn edit_all(&self, change: impl FnOnce(&mut T)) {
		if self.history.lock().unwrap().edit("", change) {
			self.changed(true);
		}
	}

	/// Calls the listener as after an edit.
	pub fn refresh(&self) {
		self.changed(true);
	}

	pub fn is_changed(&self) -> bool {
		let history = self.history.lock().unwrap();
		history.value != history.saved
	}

	fn changed(&self, all: bool) {
		self.take_commands();
		let this = self.clone();
		self.tasks.push_tree(move |tree| {
			let listener = this.listener.lock().unwrap().clone();
			if let Some(listener) = listener {
				listener(tree, &this.get(), all);
			}
			this.show_title(tree);
		});
	}

	fn show_title(&self, tree: &mut UiTree) {
		let title = self.state.lock().unwrap().asset_tabs.iter().find(|t| t.pane == self.pane).map(|t| t.title.clone());
		if let (Some(title), Some(pane)) = (title, tree.get_widget_mut::<DockPane>(self.pane)) {
			pane.title = if self.is_changed() { format!("{title} *") } else { title };
			tree.needs_redraw = true;
		}
	}

	fn run(&self, command: &str) -> bool {
		match command {
			"FileSave" => self.save(),
			"EditUndo" | "EditRedo" => {
				if self.history.lock().unwrap().step(command == "EditUndo") {
					self.changed(true);
				}
			}
			_ => {
				let more = self.more.lock().unwrap().clone();
				return more.is_some_and(|run| run(command));
			}
		}
		true
	}

	/// Writes the file and shows it in the open scene.
	pub fn save(&self) {
		let value = self.get();
		let written = (self.to_file)(&value).and_then(|bytes| {
			std::fs::write(&self.path, bytes).map_err(|e| format!("cannot write {}: {e}", self.path.display()))
		});
		if written.is_ok() {
			self.history.lock().unwrap().saved = value;
			self.state.lock().unwrap().reload_viewport_scene();
		}
		let this = self.clone();
		self.tasks.push_tree(move |tree| {
			let (kind, level, text) = match written {
				Ok(()) => (ToastKind::Success, "OK", format!("Saved {}", this.rel())),
				Err(e) => (ToastKind::Error, "ERR", e),
			};
			Toast::builder().title(if level == "OK" { "Saved" } else { "Save Error" }).message(text.clone()).kind(kind).show(tree);
			push_console_log(tree, &this.state, level, &text);
			this.show_title(tree);
		});
	}

	/// Writes the unsaved value where only previews look, and returns that file's path in the project.
	pub fn write_draft(&self) -> Option<String> {
		let bytes = self.with(|v| (self.to_file)(v)).ok()?;
		let rel = format!("target/studio/{}", self.rel());
		let path = self.project_dir().join(&rel);
		std::fs::create_dir_all(path.parent()?).ok()?;
		std::fs::write(path, bytes).ok()?;
		Some(rel)
	}
}

/// The source file of a value that is stored as RON.
pub fn ron_file<T: serde::Serialize>(value: &T) -> Result<Vec<u8>, String> {
	let style = ron::ser::PrettyConfig::default().indentor("\t".to_string()).compact_arrays(true);
	ron::ser::to_string_pretty(value, style).map(|t| (t + "\n").into_bytes()).map_err(|e| e.to_string())
}

/// A box that takes the room left in `parent`, and scrolls.
pub fn scroll_box(tree: &mut UiTree, parent: ObjectID) -> ObjectID {
	let list = nimbus::ui::VBox::builder().spacing(8.0).padding(4.0).scrollable(true).color(Color::TRANSPARENT).build();
	let id = tree.insert_child(parent, list);
	tree.set_anchor(id, Some(Anchor::Fill));
	id
}


#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn a_dragged_field_is_one_step() {
		let mut h = History::new(1);
		assert!(h.edit("size", |v| *v = 2) && h.edit("size", |v| *v = 3) && h.edit("other", |v| *v = 4));
		assert!(!h.edit("other", |v| *v = 4));
		assert!(h.step(true) && h.value == 3);
		assert!(h.step(true) && h.value == 1 && !h.step(true));
		assert!(h.step(false) && h.value == 3);
		assert!(h.edit("size", |v| *v = 9) && !h.step(false));
	}
}
