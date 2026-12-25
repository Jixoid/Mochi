// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın
//! A client for a language server that runs as a process of its own.


use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, Stdio};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};


type Answer = Box<dyn FnOnce(Result<Value, String>) + Send>;

pub struct Server {
	child: Mutex<Child>,
	outbox: Sender<Value>,
	waiting: Arc<Mutex<Waiting>>,
}

#[derive(Default)]
struct Waiting {
	last_id: i64,
	answers: HashMap<i64, Answer>,
	is_gone: bool,
}

pub enum Event {
	/// A message that is no answer: its method and its parameters.
	Notice(String, Value),
	/// The process ended.
	Gone,
}

impl Server {
	/// Starts `command`. `on_event` runs on a thread of the client.
	pub fn start(mut command: Command, root: &Path, options: Value, on_event: impl Fn(Event) + Send + 'static) -> Result<Self, String> {
		let mut child = command
			.stdin(Stdio::piped())
			.stdout(Stdio::piped())
			.stderr(Stdio::null())
			.spawn()
			.map_err(|e| e.to_string())?;
		let (mut input, output) = (child.stdin.take().ok_or("no input")?, child.stdout.take().ok_or("no output")?);
		let waiting: Arc<Mutex<Waiting>> = Arc::default();
		let (outbox, messages) = channel::<Value>();
		let (ready, is_ready) = channel::<()>();

		let hello = json!({
			"id": 0,
			"method": "initialize",
			"params": {
				"processId": std::process::id(),
				"rootUri": uri_of(root),
				"workspaceFolders": [{ "uri": uri_of(root), "name": "project" }],
				"initializationOptions": options,
				"capabilities": {
					"textDocument": {
						"hover": { "contentFormat": ["markdown", "plaintext"] },
						"publishDiagnostics": {},
						"semanticTokens": { "requests": { "full": true }, "tokenTypes": [], "tokenModifiers": [], "formats": ["relative"] },
					},
				},
			},
		});
		waiting.lock().unwrap().answers.insert(0, Box::new(move |_| _ = ready.send(())));
		std::thread::spawn(move || {
			let greeted = write(&mut input, hello).is_ok() && is_ready.recv().is_ok();
			if greeted && write(&mut input, json!({ "method": "initialized", "params": {} })).is_ok() {
				write_all(&mut input, &messages);
			}
		});
		let (answers, replies) = (Arc::clone(&waiting), outbox.clone());
		std::thread::spawn(move || {
			let mut output = BufReader::new(output);
			while let Some(message) = read(&mut output) {
				receive(message, &answers, &replies, &on_event);
			}
			let left = {
				let mut waiting = answers.lock().unwrap();
				waiting.is_gone = true;
				std::mem::take(&mut waiting.answers)
			};
			left
				.into_values()
				.for_each(|answer| answer(Err("the language server ended".into())));
			on_event(Event::Gone);
		});
		Ok(Self {
			child: Mutex::new(child),
			outbox,
			waiting,
		})
	}

	pub fn notify(&self, method: &str, params: Value) {
		let _ = self.outbox.send(json!({ "method": method, "params": params }));
	}

	/// `answer` runs on a thread of the client.
	pub fn request(&self, method: &str, params: Value, answer: impl FnOnce(Result<Value, String>) + Send + 'static) {
		let mut waiting = self.waiting.lock().unwrap();
		if waiting.is_gone {
			drop(waiting);
			return answer(Err("the language server ended".into()));
		}
		waiting.last_id += 1;
		let id = waiting.last_id;
		waiting.answers.insert(id, Box::new(answer));
		drop(waiting);
		let _ = self.outbox.send(json!({ "id": id, "method": method, "params": params }));
	}
}

impl Drop for Server {
	fn drop(&mut self) {
		if let Ok(mut child) = self.child.lock() {
			let _ = child.kill();
			let _ = child.wait();
		}
	}
}

fn receive(message: Value, waiting: &Mutex<Waiting>, replies: &Sender<Value>, on_event: &impl Fn(Event)) {
	match (message["method"].as_str(), &message["id"]) {
		(Some(method), Value::Null) => on_event(Event::Notice(method.to_string(), message["params"].clone())),
		(Some(_), id) => _ = replies.send(json!({ "id": id, "result": null })),
		(None, id) => {
			let answer = id.as_i64().and_then(|id| waiting.lock().unwrap().answers.remove(&id));
			let error = message
				.get("error")
				.map(|e| e["message"].as_str().unwrap_or("the language server failed").to_string());
			if let Some(answer) = answer {
				answer(error.map_or_else(|| Ok(message["result"].clone()), Err));
			}
		}
	}
}

fn write_all(input: &mut impl Write, messages: &Receiver<Value>) {
	while let Ok(message) = messages.recv() {
		if write(input, message).is_err() {
			return;
		}
	}
}

fn write(input: &mut impl Write, mut message: Value) -> std::io::Result<()> {
	message["jsonrpc"] = json!("2.0");
	let body = message.to_string();
	write!(input, "Content-Length: {}\r\n\r\n{body}", body.len())?;
	input.flush()
}

fn read(output: &mut BufReader<ChildStdout>) -> Option<Value> {
	let mut length = None;
	loop {
		let mut line = String::new();
		if output.read_line(&mut line).ok()? == 0 {
			return None;
		}
		let line = line.trim();
		if line.is_empty() {
			break;
		}
		if let Some((name, value)) = line.split_once(':')
			&& name.eq_ignore_ascii_case("content-length")
		{
			length = value.trim().parse().ok();
		}
	}
	let mut body = vec![0; length?];
	output.read_exact(&mut body).ok()?;
	serde_json::from_slice(&body).ok()
}


pub fn uri_of(path: &Path) -> String {
	let path = path.to_string_lossy().replace('\\', "/");
	let mut uri = String::from(if path.starts_with('/') { "file://" } else { "file:///" });
	for b in path.bytes() {
		match b {
			b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'/' | b'-' | b'.' | b'_' | b'~' => uri.push(char::from(b)),
			b':' if cfg!(windows) => uri.push(':'),
			_ => uri.push_str(&format!("%{b:02X}")),
		}
	}
	uri
}

pub fn path_of(uri: &str) -> Option<PathBuf> {
	let rest = uri.strip_prefix("file://")?.as_bytes();
	let mut path = Vec::with_capacity(rest.len());
	let mut at = 0;
	while at < rest.len() {
		let escaped = (rest[at] == b'%').then(|| rest.get(at + 1..at + 3)).flatten();
		match escaped.and_then(|hex| u8::from_str_radix(std::str::from_utf8(hex).ok()?, 16).ok()) {
			Some(b) => {
				path.push(b);
				at += 3;
			}
			None => {
				path.push(rest[at]);
				at += 1;
			}
		}
	}
	let path = String::from_utf8(path).ok()?;
	// `/C:/folder`
	let is_drive = cfg!(windows) && path.as_bytes().get(2) == Some(&b':');
	Some(PathBuf::from(if is_drive { &path[1..] } else { &path }))
}

/// Finds places of a text that are given as lines and UTF-16 columns.
pub struct Lines<'a> {
	text: &'a str,
	starts: Vec<usize>,
}

impl<'a> Lines<'a> {
	pub fn new(text: &'a str) -> Self {
		let breaks = text.bytes().enumerate().filter(|(_, b)| *b == b'\n').map(|(i, _)| i + 1);
		Self {
			text,
			starts: std::iter::once(0).chain(breaks).collect(),
		}
	}

	/// The byte at a place, or the nearest one before.
	pub fn offset(&self, line: usize, column: usize) -> usize {
		let Some(start) = self.starts.get(line).copied() else {
			return self.text.len();
		};
		let mut units = 0;
		for (i, c) in self.text[start..].char_indices() {
			if units >= column || c == '\n' {
				return start + i;
			}
			units += c.len_utf16();
		}
		self.text.len()
	}

	pub fn range(&self, range: &Value) -> Range<usize> {
		let at = |place: &Value| self.offset(number(&place["line"]), number(&place["character"]));
		let start = at(&range["start"]);
		start..at(&range["end"]).max(start)
	}

	pub fn place(&self, offset: usize) -> Value {
		let line = self.starts.partition_point(|start| *start <= offset) - 1;
		let column = self.text[self.starts[line]..offset].chars().map(char::len_utf16).sum::<usize>();
		json!({ "line": line, "character": column })
	}
}

pub fn number(value: &Value) -> usize {
	value.as_u64().unwrap_or(0) as usize
}


#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn uris() {
		let path = Path::new("/home/a b/şu#1.qw");
		assert_eq!(uri_of(path), "file:///home/a%20b/%C5%9Fu%231.qw");
		assert_eq!(path_of(&uri_of(path)).unwrap(), path);
		assert_eq!(path_of("file:///a%"), Some(PathBuf::from("/a%")));
		assert_eq!(path_of("https://a"), None);
	}

	#[test]
	fn places_count_utf16() {
		let text = "ab\n🍡ğx\n";
		let lines = Lines::new(text);
		assert_eq!(lines.offset(1, 0), 3);
		assert_eq!(&text[lines.offset(1, 3)..], "x\n");
		assert_eq!(lines.offset(1, 99), text.len() - 1);
		assert_eq!(lines.offset(9, 0), text.len());
		let at = text.find('x').unwrap();
		assert_eq!(lines.place(at), json!({ "line": 1, "character": 3 }));
		assert_eq!(lines.range(&json!({ "start": lines.place(3), "end": lines.place(at) })), 3..at);
	}
}
