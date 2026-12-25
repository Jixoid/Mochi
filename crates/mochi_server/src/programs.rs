// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


//! What agents do with project files besides editing scenes: reading and writing them, compiling and running the game.


use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use mochi_mcp::{ToolOutput, ToolResult};
use serde_json::json;

use crate::files::{base64_encode, checked_rel};


const MAX_TEXT: u64 = 512 * 1024;
const MAX_FRAMES: u64 = 3600;
/// How much of a program's output is given back, from its end.
const MAX_OUTPUT: usize = 16 * 1024;


/// A file an agent may read or write: inside the project, not hidden and not a build product.
pub(crate) fn file(project_dir: &Path, rel: &str) -> Result<PathBuf, String> {
	let rel = checked_rel(rel)?;
	if rel.split('/').any(|part| part.starts_with('.')) || rel.starts_with("target/") {
		return Err(format!("`{rel}` is not a source file of the project"));
	}
	let path = project_dir.join(rel);
	// A link may lead out of the project.
	let existing = path.ancestors().find(|p| p.exists()).unwrap_or(project_dir);
	match (existing.canonicalize(), project_dir.canonicalize()) {
		(Ok(real), Ok(root)) if real.starts_with(&root) => Ok(path),
		_ => Err(format!("`{rel}` is outside the project")),
	}
}

pub(crate) fn read_file(project_dir: &Path, rel: &str) -> ToolResult {
	let path = file(project_dir, rel)?;
	let size = std::fs::metadata(&path).map_err(|e| format!("Cannot read `{rel}`: {e}"))?.len();
	if size > MAX_TEXT {
		return Err(format!("`{rel}` has {size} bytes, too many to read as text"));
	}
	let text = std::fs::read_to_string(&path).map_err(|e| format!("Cannot read `{rel}`: {e}"))?;
	Ok(json!(text).into())
}

pub(crate) fn write_file(project_dir: &Path, rel: &str, content: &str) -> ToolResult {
	let path = file(project_dir, rel)?;
	let existed = path.exists();
	if let Some(dir) = path.parent() {
		std::fs::create_dir_all(dir).map_err(|e| format!("Cannot make the folder of `{rel}`: {e}"))?;
	}
	std::fs::write(&path, content).map_err(|e| format!("Cannot write `{rel}`: {e}"))?;
	Ok(json!(format!("{} {rel}", if existed { "Replaced" } else { "Made" })).into())
}


/// The `mochi` next to this program, else the one in `PATH`.
fn mochi() -> Command {
	let name = format!("mochi{}", std::env::consts::EXE_SUFFIX);
	let sibling = std::env::current_exe()
		.ok()
		.map(|exe| exe.with_file_name(&name))
		.filter(|p| p.is_file());
	Command::new(sibling.unwrap_or_else(|| name.into()))
}

/// Runs the command and gives whether it succeeded and what it wrote; stops it after `limit`.
fn run(mut command: Command, limit: Duration) -> Result<(bool, String), String> {
	let failed = |e: std::io::Error| format!("Cannot run `mochi`: {e}");
	let (mut reader, writer) = std::io::pipe().map_err(failed)?;
	command
		.stdin(Stdio::null())
		.stdout(writer.try_clone().map_err(failed)?)
		.stderr(writer);
	let mut child = command.spawn().map_err(failed)?;
	// The command holds the writing ends; the reader ends only when they are closed.
	drop(command);
	let output = std::thread::spawn(move || {
		let mut bytes = Vec::new();
		let _ = reader.read_to_end(&mut bytes);
		bytes
	});

	let end = Instant::now() + limit;
	let status = loop {
		if let Some(status) = child.try_wait().map_err(failed)? {
			break Some(status);
		}
		if Instant::now() > end {
			let _ = child.kill();
			let _ = child.wait();
			break None;
		}
		std::thread::sleep(Duration::from_millis(20));
	};
	let mut text = plain_text(&String::from_utf8_lossy(&output.join().unwrap_or_default()));
	if status.is_none() {
		text.push_str(&format!("\nstopped after {} s", limit.as_secs()));
	}
	Ok((status.is_some_and(|s| s.success()), text))
}

/// The end of the text without terminal colors and what progress bars wrote over.
fn plain_text(text: &str) -> String {
	let mut out = String::with_capacity(text.len());
	let mut chars = text.chars().peekable();
	while let Some(c) = chars.next() {
		match c {
			'\x1b' if chars.next_if_eq(&'[').is_some() => while chars.next().is_some_and(|c| !c.is_ascii_alphabetic()) {},
			'\r' if chars.peek() != Some(&'\n') => out.truncate(out.rfind('\n').map_or(0, |i| i + 1)),
			'\r' => {}
			c => out.push(c),
		}
	}
	let cut = out.len().saturating_sub(MAX_OUTPUT);
	match out.char_indices().map(|(i, _)| i).find(|&i| i >= cut) {
		Some(start) if start > 0 => format!("...{}", &out[start..]),
		_ => out,
	}
}


pub(crate) fn compile(project_dir: &Path, force: bool) -> ToolResult {
	let mut command = mochi();
	command.arg("compile").arg(project_dir);
	if force {
		command.arg("--force");
	}
	let (ok, output) = run(command, Duration::from_secs(300))?;
	Ok(json!({ "ok": ok, "output": output.trim() }).into())
}

/// Runs the game for some frames of 1/60 s with a picture of the last one.
pub(crate) fn run_game(project_dir: &Path, scene: Option<&str>, frames: u64) -> ToolResult {
	let frames = frames.clamp(1, MAX_FRAMES);
	let mut command = mochi();
	command.arg("debug").arg(project_dir);
	if let Some(scene) = scene {
		command.arg("--scene").arg(checked_rel(scene)?);
	}
	let picture = std::env::temp_dir().join(format!("mochi_run_{}_{:?}.png", std::process::id(), std::thread::current().id()));
	let _ = std::fs::remove_file(&picture);
	command
		.env("MOCHI_TEST_CAPTURE", &picture)
		.env("MOCHI_TEST_EXIT_FRAMES", frames.to_string());
	let (ok, output) = run(command, Duration::from_secs(120 + frames / 10))?;
	let png = std::fs::read(&picture).ok().map(|bytes| base64_encode(&bytes));
	let _ = std::fs::remove_file(&picture);
	Ok(ToolOutput {
		value: json!({ "ok": ok && png.is_some(), "frames": frames, "output": output.trim() }),
		png,
	})
}


#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn files_stay_inside_the_project() {
		let dir = std::env::temp_dir().join(format!("mochi_programs_{}", std::process::id()));
		std::fs::create_dir_all(&dir).unwrap();
		assert!(write_file(&dir, "scripts/a.qw", "use mochi::*;").is_ok());
		assert_eq!(read_file(&dir, "scripts/a.qw").unwrap().value, "use mochi::*;");
		for bad in ["../a", "/etc/passwd", ".git/config", "target/x", "scripts/.hidden"] {
			assert!(write_file(&dir, bad, "").is_err() && read_file(&dir, bad).is_err(), "{bad}");
		}
		#[cfg(unix)]
		{
			std::os::unix::fs::symlink("/", dir.join("out")).unwrap();
			assert!(read_file(&dir, "out/etc/hostname").is_err());
		}
		let _ = std::fs::remove_dir_all(&dir);
	}

	#[test]
	fn output_is_plain() {
		assert_eq!(plain_text("\x1b[1;32mok\x1b[0m\n10%\r90%\rdone\r\nend"), "ok\ndone\nend");
	}
}
