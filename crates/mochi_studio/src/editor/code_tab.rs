// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın
//! Source files as text, in a tab beside the scene.


use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use mochi_nimbus::AssetKind;
use nimbus::core::{Anchor, ObjectID, TaskQueue, UiTree};
use nimbus::ext::dock::DockPane;
use nimbus::math::Color;
use nimbus::theme::MonetRole;
use nimbus::ext::code::{CodeEditor, CodeMark, CodeRequest, MarkKind};
use nimbus::ui::{Button, ButtonVariant, Check, Edit, HBox, Text, Toast, ToastKind, VBox};

use super::asset_tab::open_tab;
use super::commands::refuse;
use super::console::push_console_log;
use super::code_qw;
use super::highlight::{self, Language};
use super::lsp::Lines;
use super::sheet::soft_color;
use super::state::EditorState;


/// A tab with the text of a file. Clones are the same tab.
#[derive(Clone)]
pub struct CodeTab {
	pub path: PathBuf,
	pub pane: ObjectID,
	pub editor: ObjectID,
	pub language: Language,
	pub doc: Arc<Mutex<Doc>>,
	find: FindBar,
}

pub struct Doc {
	pub text: String,
	/// Grows with every change.
	pub version: i32,
	saved: String,
	/// The file has Windows line breaks; the editor does not.
	is_crlf: bool,
	/// The time of the file when it was read or written here.
	disk: Option<SystemTime>,
	match_case: bool,
}

#[derive(Copy, Clone)]
struct FindBar {
	bar: ObjectID,
	query: ObjectID,
	with: ObjectID,
	count: ObjectID,
	replace_row: ObjectID,
}

/// The line and the column of a place, both from 0; a column counts UTF-16 units.
pub type Place = (u32, u32);

fn read(path: &Path) -> Result<Doc, String> {
	let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
	let is_crlf = text.contains("\r\n");
	let text = if is_crlf { text.replace("\r\n", "\n") } else { text };
	Ok(Doc { saved: text.clone(), text, version: 0, is_crlf, disk: disk_time(path), match_case: false })
}

fn disk_time(path: &Path) -> Option<SystemTime> {
	std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

/// Opens `path` as text, or shows its tab, and goes to `place`.
pub fn open_code_tab(tree: &mut UiTree, state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue, path: PathBuf, place: Option<Place>) {
	let doc = match read(&path) {
		Ok(doc) => doc,
		Err(e) => return refuse(state, tasks, format!("Cannot open {}: {e}", path.display())),
	};
	let Some(pane) = open_tab(tree, state, &path) else {
		let open = find_tab(state, |t| t.path == path);
		return match open {
			Some(tab) => tab.show(tree, place),
			None => refuse(state, tasks, format!("{} is open in its own editor; close that tab first", path.display())),
		};
	};
	let language = Language::of(&path.to_string_lossy());
	let page = tree.insert_child(pane, VBox::builder().spacing(4.0).color(Color::TRANSPARENT).build());
	tree.set_anchor(page, Some(Anchor::Fill));
	let doc = Arc::new(Mutex::new(doc));
	let find = insert_find_bar(tree, page, state, tasks);

	let text = doc.lock().unwrap().text.clone();
	let is_library = !path.starts_with(&state.lock().unwrap().entry.project_dir);
	let (st, tk, shared) = (Arc::clone(state), tasks.clone(), Arc::clone(&doc));
	let changed = move |text: String| {
		{
			let mut doc = shared.lock().unwrap();
			doc.text = text;
			doc.version += 1;
		}
		if let Some(tab) = find_tab(&st, |t| t.pane == pane) {
			code_qw::changed(&st, &tab);
		}
		let st = Arc::clone(&st);
		tk.push_tree(move |tree| {
			if let Some(tab) = find_tab(&st, |t| t.pane == pane) {
				st.lock().unwrap().active_asset = Some(pane);
				tab.changed(tree, &st);
			}
		});
	};
	let (st, tk) = (Arc::clone(state), tasks.clone());
	let asked = move |request| {
		let (st, own) = (Arc::clone(&st), tk.clone());
		tk.push_tree(move |tree| {
			if let Some(tab) = find_tab(&st, |t| t.pane == pane) {
				tab.request(tree, &st, &own, request);
			}
		});
	};
	let editor = CodeEditor::builder().text(text).line_comment(language.line_comment()).on_changed(changed).on_request(asked).read_only(is_library);
	// Together the color of the index in the Project Settings.
	let ground = tree.insert_child(page, VBox::builder().color(MonetRole::SurfaceContainerHigh).build());
	tree.set_anchor(ground, Some(Anchor::Fill));
	let editor = tree.insert_child(ground, editor.color(soft_color()).build());
	tree.set_anchor(editor, Some(Anchor::Fill));

	let tab = CodeTab { path, pane, editor, language, doc, find };
	{
		let mut guard = state.lock().unwrap();
		let (st, tk, own) = (Arc::clone(state), tasks.clone(), tab.clone());
		let run = move |command: &str| own.run(&st, &tk, command);
		let doc = Arc::clone(&tab.doc);
		let is_changed = move || {
			let doc = doc.lock().unwrap();
			doc.text != doc.saved
		};
		guard.bind_asset_tab(pane, run, is_changed);
		guard.code_tabs.retain(|t| tree.get_widget::<DockPane>(t.pane).is_some());
		guard.code_tabs.push(tab.clone());
		let (st, own) = (Arc::clone(state), tab.clone());
		if let Some(open) = guard.asset_tabs.iter_mut().find(|t| t.pane == pane) {
			open.on_close = Some(Box::new(move || code_qw::closed(&st, &own)));
		}
	}
	tab.colour(tree, state);
	code_qw::opened(state, tasks, &tab);
	tab.show(tree, place);
}

pub fn find_tab(state: &Arc<Mutex<EditorState>>, is_it: impl Fn(&CodeTab) -> bool) -> Option<CodeTab> {
	let guard = state.lock().unwrap();
	let is_open = |t: &&CodeTab| guard.asset_tabs.iter().any(|a| a.pane == t.pane);
	guard.code_tabs.iter().filter(is_open).find(|t| is_it(t)).cloned()
}

/// Colours all tabs again, after another theme.
pub fn recolour(tree: &mut UiTree, state: &Arc<Mutex<EditorState>>) {
	let tabs = state.lock().unwrap().code_tabs.clone();
	for tab in tabs {
		tab.colour(tree, state);
	}
}

/// Takes over files that another program changed. Text that is not saved here stays.
pub fn check_disk(state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue) {
	let tabs = state.lock().unwrap().code_tabs.clone();
	for tab in tabs {
		let time = disk_time(&tab.path);
		if time.is_none() || tab.doc.lock().unwrap().disk == time {
			continue;
		}
		let Ok(new) = read(&tab.path) else { continue };
		let mut doc = tab.doc.lock().unwrap();
		doc.disk = time;
		if new.text == doc.saved {
			continue;
		}
		let is_kept = doc.text != doc.saved;
		doc.saved = new.text.clone();
		drop(doc);
		let st = Arc::clone(state);
		tasks.push_tree(move |tree| {
			let rel = st.lock().unwrap().path_of(&tab.path);
			if is_kept {
				let text = format!("{rel} changed on disk; saving here replaces that");
				push_console_log(tree, &st, "WARN", &text);
				return;
			}
			if let Some(editor) = tree.get_widget_mut::<CodeEditor>(tab.editor) {
				editor.replace_text(&new.text);
			}
			tab.changed(tree, &st);
		});
	}
}

impl CodeTab {
	fn show(&self, tree: &mut UiTree, place: Option<Place>) {
		if let (Some((line, column)), Some(editor)) = (place, tree.get_widget_mut::<CodeEditor>(self.editor)) {
			let at = Lines::new(editor.text()).offset(line as usize, column as usize);
			editor.select(at..at);
		}
		tree.set_focus(Some(self.editor));
		tree.needs_layout = true;
		tree.needs_redraw = true;
	}

	fn colour(&self, tree: &mut UiTree, state: &Arc<Mutex<EditorState>>) {
		let is_dark = is_dark(state);
		let doc = self.doc.lock().unwrap();
		let spans = highlight::spans(&doc.text, self.language, is_dark);
		let Some(editor) = tree.get_widget_mut::<CodeEditor>(self.editor) else { return };
		editor.set_spans(spans);
		if self.language == Language::Ron {
			editor.set_marks(ron_marks(&self.path, &doc.text));
		}
		tree.needs_redraw = true;
	}

	fn changed(&self, tree: &mut UiTree, state: &Arc<Mutex<EditorState>>) {
		self.colour(tree, state);
		self.show_title(tree, state);
		self.show_matches(tree);
	}

	fn show_title(&self, tree: &mut UiTree, state: &Arc<Mutex<EditorState>>) {
		let title = state.lock().unwrap().asset_tabs.iter().find(|t| t.pane == self.pane).map(|t| t.title.clone());
		let is_changed = {
			let doc = self.doc.lock().unwrap();
			doc.text != doc.saved
		};
		if let (Some(title), Some(pane)) = (title, tree.get_widget_mut::<DockPane>(self.pane)) {
			pane.title = if is_changed { format!("{title} *") } else { title };
			tree.needs_redraw = true;
		}
	}

	pub fn run(&self, state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue, command: &str) -> bool {
		if command == "FileSave" {
			self.save(state, tasks);
			return true;
		}
		let known = ["EditUndo", "EditRedo", "EditCut", "EditCopy", "EditPaste", "EditSelectAll"];
		let Some(command) = known.into_iter().find(|c| *c == command) else { return false };
		let tab = self.clone();
		tasks.push_tree(move |tree| {
			let pasted = if command == "EditPaste" { tree.clipboard_text() } else { None };
			let Some(editor) = tree.get_widget_mut::<CodeEditor>(tab.editor) else { return };
			let selected = editor.selected_text().to_string();
			_ = match command {
				"EditUndo" => editor.undo(),
				"EditRedo" => editor.redo(),
				"EditCut" => !selected.is_empty() && editor.insert(""),
				"EditPaste" => pasted.is_some_and(|text| editor.insert(&text.replace("\r\n", "\n"))),
				"EditSelectAll" => {
					editor.select_all();
					true
				}
				_ => true,
			};
			if matches!(command, "EditCut" | "EditCopy") && !selected.is_empty() {
				tree.set_clipboard_text(selected);
			}
			tree.needs_layout = true;
			tree.needs_redraw = true;
		});
		true
	}

	fn save(&self, state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue) {
		let allowed = state.lock().unwrap().session.local_files();
		let written = allowed.and_then(|()| {
			let mut doc = self.doc.lock().unwrap();
			let text = if doc.is_crlf { doc.text.replace('\n', "\r\n") } else { doc.text.clone() };
			std::fs::write(&self.path, text).map_err(|e| format!("cannot write {}: {e}", self.path.display()))?;
			doc.saved = doc.text.clone();
			doc.disk = disk_time(&self.path);
			Ok(())
		});
		let is_project = self.path == state.lock().unwrap().entry.project_dir.join("mochi.ron");
		if written.is_ok() {
			let mut guard = state.lock().unwrap();
			if is_project && let Ok(config) = mochi::project::ProjectConfig::from_ron_str(&self.doc.lock().unwrap().text) {
				guard.project_config = config;
			}
			// A script does not show in the viewport.
			if AssetKind::from_path(&self.path) != AssetKind::Script && !guard.is_playing {
				guard.reload_viewport_scene();
			}
		}
		let (tab, state) = (self.clone(), Arc::clone(state));
		tasks.push_tree(move |tree| {
			let rel = state.lock().unwrap().path_of(&tab.path);
			match written {
				Ok(()) => super::viewport::update_header_and_status(tree, &state, Some(format!("Saved {rel}"))),
				Err(e) => {
					Toast::builder().title("Save Error").message(e.clone()).kind(ToastKind::Error).show(tree);
					push_console_log(tree, &state, "ERR", &e);
				}
			}
			tab.show_title(tree, &state);
		});
	}

	fn request(&self, tree: &mut UiTree, state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue, request: CodeRequest) {
		if let CodeRequest::Find { replace } = request {
			return self.open_find(tree, replace);
		}
		code_qw::request(tree, state, tasks, self, request);
	}

	fn open_find(&self, tree: &mut UiTree, replace: bool) {
		let selected = tree.get_widget::<CodeEditor>(self.editor).map(|e| e.selected_text().to_string());
		let selected = selected.filter(|s| !s.is_empty() && !s.contains('\n'));
		if let (Some(text), Some(query)) = (selected, tree.get_widget_mut::<Edit>(self.find.query)) {
			query.set_text(text);
		}
		tree.set_visible(self.find.bar, true);
		tree.set_visible(self.find.replace_row, replace);
		tree.set_focus(Some(self.find.query));
		self.search(tree);
	}

	fn close_find(&self, tree: &mut UiTree) {
		tree.set_visible(self.find.bar, false);
		if let Some(editor) = tree.get_widget_mut::<CodeEditor>(self.editor) {
			editor.set_find("", false);
		}
		tree.set_focus(Some(self.editor));
		tree.needs_layout = true;
	}

	/// Marks what the bar asks for and shows the match at the caret.
	fn search(&self, tree: &mut UiTree) {
		let match_case = self.doc.lock().unwrap().match_case;
		let query = tree.get_widget::<Edit>(self.find.query).map(|e| e.text().to_string()).unwrap_or_default();
		if let Some(editor) = tree.get_widget_mut::<CodeEditor>(self.editor) {
			editor.set_find(&query, match_case);
			editor.find_step(true, true);
		}
		self.show_matches(tree);
	}

	fn show_matches(&self, tree: &mut UiTree) {
		let Some((at, count)) = tree.get_widget::<CodeEditor>(self.editor).map(|e| e.find_state()) else { return };
		if let Some(text) = tree.get_widget_mut::<Text>(self.find.count) {
			text.text = if count == 0 { "No matches".into() } else { format!("{at} of {count}") };
		}
		tree.needs_layout = true;
		tree.needs_redraw = true;
	}
}

/// The bar above the text, hidden until something is looked for.
fn insert_find_bar(tree: &mut UiTree, page: ObjectID, state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue) -> FindBar {
	let bar = tree.insert_child(page, VBox::builder().spacing(4.0).color(Color::TRANSPARENT).build());
	let row = |tree: &mut UiTree| tree.insert_child(bar, HBox::builder().spacing(6.0).color(Color::TRANSPARENT).build());
	let (find_row, replace_row) = (row(tree), row(tree));
	let act = |act: fn(&CodeTab, &mut UiTree)| {
		let (state, tasks) = (Arc::clone(state), tasks.clone());
		move || {
			let state = Arc::clone(&state);
			tasks.push_tree(move |tree| {
				if let Some(tab) = find_tab(&state, |t| t.find.bar == bar) {
					act(&tab, tree);
				}
			});
		}
	};
	let step = |forward: bool| {
		act(if forward {
			|tab, tree| tab.step(tree, true)
		} else {
			|tab, tree| tab.step(tree, false)
		})
	};
	let (changed, next) = (act(|tab, tree| tab.search(tree)), step(true));
	let query = Edit::builder().placeholder("Find").on_changed(move |_: String| changed()).on_enter(move |_: String| next());
	let query = tree.insert_child(find_row, query.build());
	tree.set_anchor(query, Some(Anchor::Fill));
	let count = tree.insert_child(find_row, Text::builder().text("").font_size(13.0).color(MonetRole::OnSurfaceVariant).build());
	tree.set_anchor(count, Some(Anchor::CenterLeft));
	let button = |tree: &mut UiTree, row, text: &str, run: Box<dyn Fn() + Send + Sync>| {
		tree.insert_child(row, Button::builder().text(text).variant(ButtonVariant::Outlined).on_click(run).build());
	};
	button(tree, find_row, "↑", Box::new(step(false)));
	button(tree, find_row, "↓", Box::new(step(true)));
	let (state_case, tasks_case) = (Arc::clone(state), tasks.clone());
	let case = Check::builder().text("Match Case").on_changed(move |on: bool| {
		let state = Arc::clone(&state_case);
		tasks_case.push_tree(move |tree| {
			if let Some(tab) = find_tab(&state, |t| t.find.bar == bar) {
				tab.doc.lock().unwrap().match_case = on;
				tab.search(tree);
			}
		});
	});
	let case = tree.insert_child(find_row, case.build());
	tree.set_anchor(case, Some(Anchor::CenterLeft));
	button(tree, find_row, "✕", Box::new(act(|tab, tree| tab.close_find(tree))));

	let with = tree.insert_child(replace_row, Edit::builder().placeholder("Replace with").build());
	tree.set_anchor(with, Some(Anchor::Fill));
	button(tree, replace_row, "Replace", Box::new(act(|tab, tree| tab.replace(tree, false))));
	button(tree, replace_row, "Replace All", Box::new(act(|tab, tree| tab.replace(tree, true))));
	tree.set_visible(bar, false);
	FindBar { bar, query, with, count, replace_row }
}

impl CodeTab {
	fn step(&self, tree: &mut UiTree, forward: bool) {
		if let Some(editor) = tree.get_widget_mut::<CodeEditor>(self.editor) {
			editor.find_step(forward, false);
		}
		self.show_matches(tree);
	}

	fn replace(&self, tree: &mut UiTree, all: bool) {
		let with = tree.get_widget::<Edit>(self.find.with).map(|e| e.text().to_string()).unwrap_or_default();
		if let Some(editor) = tree.get_widget_mut::<CodeEditor>(self.editor) {
			if all {
				editor.replace_all_matches(&with);
			} else {
				editor.replace_match(&with);
			}
		}
		self.show_matches(tree);
	}
}

pub fn is_dark(state: &Arc<Mutex<EditorState>>) -> bool {
	let surface = state.lock().unwrap().theme.monet[MonetRole::Surface];
	surface.r + surface.g + surface.b < 1.5
}

/// Where a file that Studio knows the format of cannot be read.
fn ron_marks(path: &Path, text: &str) -> Vec<CodeMark> {
	fn error_of<T: serde::de::DeserializeOwned>(text: &str) -> Option<ron::error::SpannedError> {
		ron::from_str::<T>(text).err()
	}
	let error = match AssetKind::from_path(path) {
		AssetKind::Material => error_of::<mochi_files::mmaterial::Material>(text),
		AssetKind::SpriteSheet => error_of::<mochi_files::msprite::SpriteSheet>(text),
		AssetKind::Timeline => error_of::<mochi_files::mtimeline::Timeline>(text),
		_ if path.file_name().is_some_and(|n| n == "mochi.ron") => error_of::<mochi::project::ProjectConfig>(text),
		_ => None,
	};
	let Some(error) = error else { return Vec::new() };
	let line = error.position.line.saturating_sub(1);
	let start = Lines::new(text).offset(line, 0);
	let end = text[start..].find('\n').map_or(text.len(), |i| start + i);
	let at = text[start..end].char_indices().nth(error.position.col.saturating_sub(1)).map_or(start, |(i, _)| start + i);
	vec![CodeMark { range: at.min(end)..end.max(at + 1).min(text.len().max(at)), kind: MarkKind::Error, message: error.code.to_string() }]
}


#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn a_broken_material_is_marked() {
		let path = Path::new("a.mmaterial.ron");
		assert!(ron_marks(path, "(\n\troughness: 0.5,\n)").is_empty());
		let text = "(\n\troughness: oops,\n)";
		let marks = ron_marks(path, text);
		assert!(marks[0].range.start >= 3 && marks[0].range.end <= text.len() && !marks[0].range.is_empty(), "{marks:?}");
	}
}
