// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın
//! What the QW language server adds to the code editor: errors, colours of names, completions and the like.


use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use nimbus::core::{TaskQueue, UiTree};
use nimbus::ext::code::{CodeEditor, CodeMark, CodeRequest, CodeSpan, Completion, MarkKind};
use nimbus::ext::inspector::{Prompt, open_prompt};
use nimbus::math::Vec2;
use nimbus::ui::{ContextMenu, PopupItem};
use serde_json::{Value, json};

use super::code_tab::{CodeTab, find_tab, is_dark, open_code_tab};
use super::commands::refuse;
use super::console::push_console_log;
use super::highlight::{Language, Token};
use super::lsp::{Event, Lines, Server, number, path_of, uri_of};
use super::state::EditorState;


/// A server that keeps crashing is not started again.
const STARTS: u32 = 3;

#[derive(Default)]
pub struct QwServer {
	server: Option<Arc<Server>>,
	starts: u32,
	is_missing: bool,
}

type Shared = Arc<Mutex<EditorState>>;

/// The server of the project, started for the first file that needs it.
fn server_of(state: &Shared, tasks: &TaskQueue) -> Option<Arc<Server>> {
	let mut guard = state.lock().unwrap();
	if let Some(server) = &guard.qw_server.server {
		return Some(Arc::clone(server));
	}
	if cfg!(target_os = "android") || guard.qw_server.is_missing || guard.qw_server.starts == STARTS {
		return None;
	}
	guard.qw_server.starts += 1;
	let root = guard.entry.project_dir.clone();
	let (st, tk) = (Arc::clone(state), tasks.clone());
	let started = options().and_then(|options| {
		let mut command = mochi_files::qw::command();
		command.arg("lsp");
		Server::start(command, &root, options, move |event| on_event(&st, &tk, event))
	});
	match started {
		Ok(server) => {
			let server = Arc::new(server);
			guard.qw_server.server = Some(Arc::clone(&server));
			Some(server)
		}
		Err(e) => {
			guard.qw_server.is_missing = true;
			let state = Arc::clone(state);
			tasks.push_tree(move |tree| {
				let text = format!("No help with QW code, since its language server (`qw lsp`) does not start: {e}");
				push_console_log(tree, &state, "WARN", &text);
			});
			None
		}
	}
}

/// What scripts and shaders of the engine are compiled with.
fn options() -> Result<Value, String> {
	let shaders = crate::projects::studio_dirs(&std::env::temp_dir().join("mochi")).cache().join("shader_library");
	mochi_files::qw::write_engine_library(&shaders).map_err(|e| e.to_string())?;
	Ok(json!({
		"deps": { "mochi": mochi::script::qw::library_dir()?, "std": "default" },
		"gpu_deps": { "mochi": shaders },
	}))
}

fn on_event(state: &Shared, tasks: &TaskQueue, event: Event) {
	match event {
		Event::Notice(method, params) if method == "textDocument/publishDiagnostics" => {
			let Some(path) = params["uri"].as_str().and_then(path_of) else {
				return;
			};
			let (state, own) = (Arc::clone(state), tasks.clone());
			tasks.push_tree(move |tree| {
				if let Some(tab) = find_tab(&state, |t| t.path == path) {
					show_marks(tree, &tab, &params["diagnostics"]);
					ask_for_names(&state, &own, &tab);
				}
			});
		}
		Event::Notice(..) => {}
		Event::Gone => {
			let mut guard = state.lock().unwrap();
			guard.qw_server.server = None;
			let is_last = guard.qw_server.starts == STARTS;
			let tabs = guard.code_tabs.clone();
			drop(guard);
			let state = Arc::clone(state);
			let own = tasks.clone();
			tasks.push_tree(move |tree| {
				let text = if is_last {
					"The QW language server ended again; the code editor goes on without it"
				} else {
					"The QW language server ended"
				};
				push_console_log(tree, &state, "WARN", text);
				for tab in tabs.iter().filter(|t| t.language == Language::Qw) {
					if let Some(editor) = tree.get_widget_mut::<CodeEditor>(tab.editor) {
						editor.set_marks(Vec::new());
						editor.set_names(Vec::new());
					}
					if find_tab(&state, |t| t.pane == tab.pane).is_some() {
						opened(&state, &own, tab);
					}
				}
			});
		}
	}
}

fn has_server(state: &Shared, tab: &CodeTab) -> bool {
	tab.language == Language::Qw && tab.path.starts_with(&state.lock().unwrap().entry.project_dir)
}

fn document(tab: &CodeTab) -> Value {
	json!({ "uri": uri_of(&tab.path) })
}

pub fn opened(state: &Shared, tasks: &TaskQueue, tab: &CodeTab) {
	if !has_server(state, tab) {
		return;
	}
	if let Some(server) = server_of(state, tasks) {
		let doc = tab.doc.lock().unwrap();
		let document = json!({ "uri": uri_of(&tab.path), "languageId": "qw", "version": doc.version, "text": doc.text });
		server.notify("textDocument/didOpen", json!({ "textDocument": document }));
	}
}

pub fn changed(state: &Shared, tab: &CodeTab) {
	let server = state.lock().unwrap().qw_server.server.clone();
	if let Some(server) = server.filter(|_| has_server(state, tab)) {
		let doc = tab.doc.lock().unwrap();
		let document = json!({ "uri": uri_of(&tab.path), "version": doc.version });
		server.notify(
			"textDocument/didChange",
			json!({ "textDocument": document, "contentChanges": [{ "text": doc.text }] }),
		);
	}
}

pub fn closed(state: &Shared, tab: &CodeTab) {
	let server = state.lock().unwrap().qw_server.server.clone();
	if let Some(server) = server.filter(|_| has_server(state, tab)) {
		server.notify("textDocument/didClose", json!({ "textDocument": document(tab) }));
	}
}

fn show_marks(tree: &mut UiTree, tab: &CodeTab, diagnostics: &Value) {
	let doc = tab.doc.lock().unwrap();
	let lines = Lines::new(&doc.text);
	let marks = diagnostics.as_array().into_iter().flatten().map(|d| {
		let mut range = lines.range(&d["range"]);
		if range.is_empty() {
			let next = doc.text[range.end..].chars().next().map_or(0, char::len_utf8);
			range = if next > 0 {
				range.start..range.end + next
			} else {
				range.start.saturating_sub(1)..range.end
			};
		}
		let kind = match d["severity"].as_u64() {
			Some(1) | None => MarkKind::Error,
			Some(2) => MarkKind::Warning,
			Some(3) => MarkKind::Info,
			_ => MarkKind::Hint,
		};
		CodeMark {
			range,
			kind,
			message: d["message"].as_str().unwrap_or_default().to_string(),
		}
	});
	if let Some(editor) = tree.get_widget_mut::<CodeEditor>(tab.editor) {
		editor.set_marks(marks.collect());
		tree.needs_redraw = true;
	}
}

/// Sends a request about the text as it is now, and calls `then` with the answer if the text is still the same.
fn ask(
	state: &Shared,
	tasks: &TaskQueue,
	tab: &CodeTab,
	method: &str,
	params: Value,
	then: impl FnOnce(&mut UiTree, &CodeTab, Result<Value, String>) + Send + 'static,
) {
	let version = tab.doc.lock().unwrap().version;
	ask_loosely(state, tasks, tab, method, params, move |tree, tab, answer| {
		let is_same = tab.doc.lock().unwrap().version == version;
		if is_same {
			then(tree, tab, answer);
		}
	});
}

/// [`ask`] for an answer that still helps when more was typed.
fn ask_loosely(
	state: &Shared,
	tasks: &TaskQueue,
	tab: &CodeTab,
	method: &str,
	params: Value,
	then: impl FnOnce(&mut UiTree, &CodeTab, Result<Value, String>) + Send + 'static,
) {
	let Some(server) = server_of(state, tasks) else { return };
	let (state, tasks, pane) = (Arc::clone(state), tasks.clone(), tab.pane);
	server.request(method, params, move |answer| {
		tasks.push_tree(move |tree| {
			if let Some(tab) = find_tab(&state, |t| t.pane == pane) {
				then(tree, &tab, answer);
			}
		});
	});
}

fn at_params(tab: &CodeTab, at: usize) -> Value {
	let doc = tab.doc.lock().unwrap();
	json!({ "textDocument": document(tab), "position": Lines::new(&doc.text).place(at.min(doc.text.len())) })
}

fn ask_for_names(state: &Shared, tasks: &TaskQueue, tab: &CodeTab) {
	let is_dark = is_dark(state);
	let params = json!({ "textDocument": document(tab) });
	ask(
		state,
		tasks,
		tab,
		"textDocument/semanticTokens/full",
		params,
		move |tree, tab, answer| {
			let Ok(answer) = answer else { return };
			let names = names(&tab.doc.lock().unwrap().text, &answer["data"], is_dark);
			if let Some(editor) = tree.get_widget_mut::<CodeEditor>(tab.editor) {
				editor.set_names(names);
				tree.needs_redraw = true;
			}
		},
	);
}

/// The kinds of names in the order that the server counts them.
const NAMES: [Option<Token>; 12] = [
	Some(Token::Module),
	Some(Token::Type),
	Some(Token::Type),
	Some(Token::Type),
	Some(Token::Type),
	Some(Token::Type),
	Some(Token::Parameter),
	None,
	Some(Token::Field),
	Some(Token::Constant),
	Some(Token::Function),
	Some(Token::Function),
];

fn names(text: &str, data: &Value, is_dark: bool) -> Vec<CodeSpan> {
	let lines = Lines::new(text);
	let numbers: Vec<usize> = data.as_array().into_iter().flatten().map(number).collect();
	let (mut line, mut column) = (0, 0);
	let mut spans = Vec::with_capacity(numbers.len() / 5);
	for token in numbers.as_chunks::<5>().0 {
		if token[0] > 0 {
			(line, column) = (line + token[0], 0);
		}
		column += token[1];
		let range = lines.offset(line, column)..lines.offset(line, column + token[2]);
		// `self` stays a keyword.
		if let Some(Some(kind)) = NAMES.get(token[3])
			&& !matches!(&text[range.clone()], "self" | "Self")
		{
			spans.push(kind.span(range, is_dark));
		}
	}
	spans
}

pub fn request(tree: &mut UiTree, state: &Shared, tasks: &TaskQueue, tab: &CodeTab, request: CodeRequest) {
	if let CodeRequest::Menu { point } = request {
		return open_menu(tree, state, tasks, tab, point);
	}
	let is_known = has_server(state, tab) && server_of(state, tasks).is_some();
	if !is_known {
		match request {
			CodeRequest::Complete { at, typed } if tab.language != Language::Plain && typed.is_none_or(|c| c != ':' && c != '.') => {
				let words = words(&tab.doc.lock().unwrap().text, at);
				if let Some(editor) = tree.get_widget_mut::<CodeEditor>(tab.editor) {
					editor.set_completions(at, words);
					tree.needs_redraw = true;
				}
			}
			CodeRequest::GoTo { .. } | CodeRequest::References { .. } | CodeRequest::Rename { .. } | CodeRequest::Format => {
				refuse(
					state,
					tasks,
					"Only QW files of the project have this, with QW's language server (`qw lsp`) installed",
				);
			}
			_ => {}
		}
		return;
	}
	match request {
		CodeRequest::Complete { at, typed } => complete(state, tasks, tab, at, typed),
		CodeRequest::Hover { at } => {
			ask(
				state,
				tasks,
				tab,
				"textDocument/hover",
				at_params(tab, at),
				move |tree, tab, answer| {
					let text = answer.map(|a| plain(&a["contents"])).unwrap_or_default();
					if let Some(editor) = tree.get_widget_mut::<CodeEditor>(tab.editor) {
						editor.set_hover(at, text);
						tree.needs_redraw = true;
					}
				},
			);
		}
		CodeRequest::Signature { at } => {
			let params = at_params(tab, at);
			ask_loosely(state, tasks, tab, "textDocument/signatureHelp", params, move |tree, tab, answer| {
				let text = answer.map(|a| {
					a["signatures"][number(&a["activeSignature"])]["label"]
						.as_str()
						.unwrap_or_default()
						.to_string()
				});
				let Some(editor) = tree.get_widget_mut::<CodeEditor>(tab.editor) else {
					return;
				};
				let typed = editor.text().get(at..editor.cursor());
				if typed.is_some_and(|t| !t.contains([')', '\n'])) {
					editor.set_signature(text.unwrap_or_default());
					tree.needs_redraw = true;
				}
			});
		}
		CodeRequest::GoTo { at } => go_to(state, tasks, tab, at),
		CodeRequest::References { at } => list_references(state, tasks, tab, at),
		CodeRequest::Rename { at } => rename(state, tasks, tab, at),
		CodeRequest::Format => {
			let params = json!({ "textDocument": document(tab), "options": { "tabSize": 2, "insertSpaces": false } });
			let (st, tk) = (Arc::clone(state), tasks.clone());
			ask(
				state,
				tasks,
				tab,
				"textDocument/formatting",
				params,
				move |tree, tab, answer| match answer {
					Ok(edits) => _ = apply_to_tab(tree, tab, &edits),
					Err(e) => refuse(&st, &tk, e),
				},
			);
		}
		CodeRequest::Find { .. } | CodeRequest::Menu { .. } => {}
	}
}

fn complete(state: &Shared, tasks: &TaskQueue, tab: &CodeTab, at: usize, typed: Option<char>) {
	// One `:` only starts a type.
	if typed == Some(':') && !tab.doc.lock().unwrap().text[..at].ends_with("::") {
		return;
	}
	ask_loosely(
		state,
		tasks,
		tab,
		"textDocument/completion",
		at_params(tab, at),
		move |tree, tab, answer| {
			let Ok(answer) = answer else { return };
			let list = answer.as_array().or_else(|| answer["items"].as_array());
			let mut items: Vec<(String, Completion)> = list.into_iter().flatten().filter_map(completion).collect();
			items.sort_by(|a, b| a.0.cmp(&b.0));
			if let Some(editor) = tree.get_widget_mut::<CodeEditor>(tab.editor) {
				editor.set_completions(at, items.into_iter().map(|(_, item)| item).collect());
				tree.needs_redraw = true;
			}
		},
	);
}

/// An item with the text that it is sorted by.
fn completion(item: &Value) -> Option<(String, Completion)> {
	let label = item["label"].as_str()?.to_string();
	let insert = item["textEdit"]["newText"]
		.as_str()
		.or(item["insertText"].as_str())
		.unwrap_or(&label)
		.to_string();
	let sort = item["sortText"].as_str().unwrap_or(&label).to_string();
	let detail = item["detail"].as_str().unwrap_or_default().to_string();
	Some((sort, Completion { label, detail, insert }))
}

/// The words of a text, for files without a language server.
fn words(text: &str, at: usize) -> Vec<Completion> {
	let is_word = |c: char| c.is_alphanumeric() || c == '_';
	let start = text[..at].trim_end_matches(is_word).len();
	let (before, after) = (&text[..start], text[at..].trim_start_matches(is_word));
	let all = [before, after].into_iter().flat_map(|t| t.split(|c| !is_word(c)));
	let all: std::collections::BTreeSet<&str> = all
		.filter(|w| w.len() > 2 && !w.starts_with(|c: char| c.is_ascii_digit()))
		.collect();
	all
		.into_iter()
		.map(|w| Completion {
			label: w.into(),
			detail: String::new(),
			insert: w.into(),
		})
		.collect()
}

/// The text of a hover without its Markdown.
fn plain(contents: &Value) -> String {
	let text = match contents {
		Value::String(text) => text.clone(),
		Value::Array(parts) => parts.iter().map(plain).collect::<Vec<_>>().join("\n\n"),
		_ => contents["value"].as_str().unwrap_or_default().to_string(),
	};
	let lines = text.lines().filter(|l| !l.starts_with("```") && *l != "---");
	lines.collect::<Vec<_>>().join("\n").trim().to_string()
}

/// The file and the place of a `Location` or a `LocationLink`.
fn location(value: &Value) -> Option<(PathBuf, (u32, u32))> {
	let uri = value["uri"].as_str().or(value["targetUri"].as_str())?;
	let range = value.get("range").or(value.get("targetSelectionRange"))?;
	// A type of the language itself is nowhere.
	if range["start"] == range["end"] {
		return None;
	}
	let place = &range["start"];
	Some((path_of(uri)?, (number(&place["line"]) as u32, number(&place["character"]) as u32)))
}

fn go_to(state: &Shared, tasks: &TaskQueue, tab: &CodeTab, at: usize) {
	let (st, tk) = (Arc::clone(state), tasks.clone());
	ask(
		state,
		tasks,
		tab,
		"textDocument/definition",
		at_params(tab, at),
		move |tree, tab, answer| {
			let answer = answer.unwrap_or_default();
			let first = if answer.is_array() { answer[0].clone() } else { answer };
			let Some((path, place)) = location(&first) else { return };
			let is_here = path == tab.path && {
				let doc = tab.doc.lock().unwrap();
				let start = Lines::new(&doc.text).offset(place.0 as usize, place.1 as usize);
				let end = doc.text[start..]
					.find(|c: char| !c.is_alphanumeric() && c != '_')
					.map_or(doc.text.len(), |i| start + i);
				(start..=end).contains(&at)
			};
			if is_here {
				list_references(&st, &tk, tab, at);
			} else {
				open_code_tab(tree, &st, &tk, path, Some(place));
			}
		},
	);
}

fn list_references(state: &Shared, tasks: &TaskQueue, tab: &CodeTab, at: usize) {
	let mut params = at_params(tab, at);
	params["context"] = json!({ "includeDeclaration": true });
	let (st, tk) = (Arc::clone(state), tasks.clone());
	ask(state, tasks, tab, "textDocument/references", params, move |tree, tab, answer| {
		let answer = answer.unwrap_or_default();
		let places: Vec<_> = answer.as_array().into_iter().flatten().filter_map(location).collect();
		let Some(point) = tree.get_widget::<CodeEditor>(tab.editor).map(CodeEditor::caret_point) else {
			return;
		};
		if places.is_empty() {
			return refuse(&st, &tk, "Nothing uses this");
		}
		let items = places.iter().enumerate().map(|(i, (path, (line, _)))| {
			let text = text_of(&st, path).unwrap_or_default();
			let code = text
				.lines()
				.nth(*line as usize)
				.unwrap_or_default()
				.trim()
				.chars()
				.take(70)
				.collect::<String>();
			let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
			PopupItem::builder()
				.text(format!("{name}:{}   {code}", line + 1))
				.action(i.to_string())
				.build()
		});
		let items = items.collect();
		ContextMenu::open(tree, point, items, move |id: String| {
			let Some((path, place)) = id.parse().ok().and_then(|i: usize| places.get(i).cloned()) else {
				return;
			};
			let (st, own) = (Arc::clone(&st), tk.clone());
			tk.push_tree(move |tree| open_code_tab(tree, &st, &own, path, Some(place)));
		});
		tree.needs_layout = true;
	});
}

/// The text of a file as its tab has it, or as it is on disk.
fn text_of(state: &Shared, path: &Path) -> Option<String> {
	match find_tab(state, |t| t.path == path) {
		Some(tab) => Some(tab.doc.lock().unwrap().text.clone()),
		None => std::fs::read_to_string(path).ok(),
	}
}

fn rename(state: &Shared, tasks: &TaskQueue, tab: &CodeTab, at: usize) {
	let params = at_params(tab, at);
	let (st, tk) = (Arc::clone(state), tasks.clone());
	ask(
		state,
		tasks,
		tab,
		"textDocument/prepareRename",
		params.clone(),
		move |tree, tab, answer| {
			let name = match answer {
				Ok(Value::Null) => return refuse(&st, &tk, "This has no name to change"),
				Ok(answer) => answer["placeholder"].as_str().unwrap_or_default().to_string(),
				Err(e) => return refuse(&st, &tk, e),
			};
			let prompt = Prompt {
				title: format!("Rename {name}"),
				message: "Everywhere the project uses it:".into(),
				input: Some(name),
				ok: "Rename".into(),
			};
			let (tab, own) = (tab.clone(), tk.clone());
			open_prompt(tree, prompt, move |new| {
				let mut params = params.clone();
				params["newName"] = json!(new.trim());
				let (st, tk) = (Arc::clone(&st), own.clone());
				ask(&st.clone(), &own, &tab, "textDocument/rename", params, move |tree, _, answer| {
					if let Err(e) = answer.and_then(|edit| apply(tree, &st, &edit)) {
						refuse(&st, &tk, e);
					}
				});
			});
		},
	);
}

/// Changes all files of a `WorkspaceEdit`: open ones in their tabs, the others on disk.
fn apply(tree: &mut UiTree, state: &Shared, edit: &Value) -> Result<(), String> {
	let project = state.lock().unwrap().entry.project_dir.clone();
	let files = edit["changes"].as_object().into_iter().flatten();
	let files: Vec<_> = files.filter_map(|(uri, edits)| Some((path_of(uri)?, edits))).collect();
	if let Some((path, _)) = files.iter().find(|(path, _)| !path.starts_with(&project)) {
		return Err(format!("{} is not a file of the project", path.display()));
	}
	for (path, edits) in files {
		if let Some(tab) = find_tab(state, |t| t.path == path) {
			apply_to_tab(tree, &tab, edits);
			continue;
		}
		let failed = |e: std::io::Error| format!("{}: {e}", path.display());
		let mut text = std::fs::read_to_string(&path).map_err(failed)?;
		for (range, new) in edits_of(&text, edits).into_iter().rev() {
			text.replace_range(range, &new);
		}
		std::fs::write(&path, text).map_err(failed)?;
	}
	Ok(())
}

fn apply_to_tab(tree: &mut UiTree, tab: &CodeTab, edits: &Value) -> bool {
	let edits = edits_of(&tab.doc.lock().unwrap().text, edits);
	let done = tree
		.get_widget_mut::<CodeEditor>(tab.editor)
		.is_some_and(|editor| editor.edit(edits));
	tree.needs_layout = true;
	tree.needs_redraw = true;
	done
}

/// `TextEdit`s in the order of the text.
fn edits_of(text: &str, edits: &Value) -> Vec<(std::ops::Range<usize>, String)> {
	let lines = Lines::new(text);
	let edits = edits.as_array().into_iter().flatten();
	let mut edits: Vec<_> = edits
		.map(|e| {
			(
				lines.range(&e["range"]),
				e["newText"].as_str().unwrap_or_default().replace("\r\n", "\n"),
			)
		})
		.collect();
	edits.sort_by_key(|(range, _)| (range.start, range.end));
	edits
}

fn open_menu(tree: &mut UiTree, state: &Shared, tasks: &TaskQueue, tab: &CodeTab, point: Vec2<f32>) {
	let item = |text: &str, id: &str, keys: &str| PopupItem::builder().text(text).action(id).shortcut(keys).build();
	let mut items = vec![
		item("Cut", "EditCut", "Ctrl+X"),
		item("Copy", "EditCopy", "Ctrl+C"),
		item("Paste", "EditPaste", "Ctrl+V"),
	];
	if has_server(state, tab) {
		items.extend([
			PopupItem::separator(),
			item("Go to Definition", "GoTo", "F12"),
			item("Find Uses", "References", "Shift+F12"),
			item("Rename...", "Rename", "F2"),
			item("Format", "Format", "Ctrl+Shift+F"),
		]);
	}
	let (st, tk, tab) = (Arc::clone(state), tasks.clone(), tab.clone());
	ContextMenu::open(tree, point, items, move |id: String| {
		if tab.run(&st, &tk, &id) {
			return;
		}
		let (st, own, tab) = (Arc::clone(&st), tk.clone(), tab.clone());
		tk.push_tree(move |tree| {
			let Some(at) = tree.get_widget::<CodeEditor>(tab.editor).map(CodeEditor::cursor) else {
				return;
			};
			let asked = match id.as_str() {
				"GoTo" => CodeRequest::GoTo { at },
				"References" => CodeRequest::References { at },
				"Rename" => CodeRequest::Rename { at },
				_ => CodeRequest::Format,
			};
			request(tree, &st, &own, &tab, asked);
		});
	});
	tree.needs_layout = true;
}


#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn names_are_found_from_their_distances() {
		let text = "use a::B;\n\tself.ğx(c);\n";
		let data = json!([0, 4, 1, 0, 0, 0, 3, 1, 2, 0, 1, 1, 4, 7, 0, 0, 5, 2, 11, 0, 0, 3, 1, 7, 0]);
		let names: Vec<_> = names(text, &data, true).into_iter().map(|s| text[s.range].to_string()).collect();
		assert_eq!(names, ["a", "B", "ğx"]);
	}

	#[test]
	fn edits_are_sorted_and_hovers_plain() {
		let place = |line: usize, character: usize| json!({ "line": line, "character": character });
		let edits = json!([
			{ "range": { "start": place(1, 0), "end": place(1, 1) }, "newText": "y" },
			{ "range": { "start": place(0, 0), "end": place(0, 1) }, "newText": "x" },
		]);
		assert_eq!(edits_of("a\nb", &edits), [(0..1, "x".to_string()), (2..3, "y".to_string())]);
		assert_eq!(
			plain(&json!({ "kind": "markdown", "value": "```qw\nfun a()\n```\n---\nDoes a." })),
			"fun a()\nDoes a."
		);
	}

	#[test]
	fn words_leave_out_the_one_that_is_typed() {
		let found = words("speed: 1, spee, name2: 200", 14);
		assert_eq!(found.iter().map(|c| c.label.as_str()).collect::<Vec<_>>(), ["name2", "speed"]);
	}
}
