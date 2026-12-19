// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


//! Project files for remote Studios: listing with content hashes, reading, and noticing changes.


use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::wire::FileEntry;


/// A project-relative path that stays inside the project.
pub fn checked_rel(rel: &str) -> Result<&str, String> {
	let bad = rel.is_empty()
		|| rel.starts_with('/')
		|| rel.contains('\\')
		|| rel.contains(':')
		|| rel.split('/').any(|p| p.is_empty() || p == "." || p == "..");
	if bad {
		return Err(format!("`{rel}` is not a project path"));
	}
	Ok(rel)
}

/// Files Studio needs: everything but `target/`, hidden files and folders.
fn walk(root: &Path, out: &mut Vec<(String, PathBuf)>) {
	let mut stack = vec![root.to_path_buf()];
	while let Some(dir) = stack.pop() {
		let Ok(entries) = std::fs::read_dir(&dir) else { continue };
		for entry in entries.flatten() {
			let path = entry.path();
			if entry.file_name().to_string_lossy().starts_with('.') {
				continue;
			}
			let rel = path.strip_prefix(root).unwrap_or(&path).to_string_lossy().replace('\\', "/");
			if path.is_dir() {
				if rel != "target" {
					stack.push(path);
				}
			} else {
				out.push((rel, path));
			}
		}
	}
}


/// FNV-1a, enough to tell whether a copy is current.
pub fn hash(bytes: &[u8]) -> String {
	let mut h: u64 = 0xcbf2_9ce4_8422_2325;
	for b in bytes {
		h ^= u64::from(*b);
		h = h.wrapping_mul(0x0100_0000_01b3);
	}
	format!("{h:016x}")
}


/// The files of a project with their hashes, rehashed only when a file's time or size changes.
pub(crate) struct FileIndex {
	root: PathBuf,
	known: HashMap<String, (Option<SystemTime>, u64, String)>,
}

impl FileIndex {
	pub(crate) fn new(root: PathBuf) -> Self {
		Self {
			root,
			known: HashMap::new(),
		}
	}

	/// The current files; also returns the paths that changed, appeared or went since the last call.
	pub(crate) fn scan(&mut self) -> (Vec<FileEntry>, Vec<String>) {
		let mut files = Vec::new();
		walk(&self.root, &mut files);
		let mut changed = Vec::new();
		let mut seen = HashMap::with_capacity(files.len());
		let mut entries = Vec::with_capacity(files.len());
		for (rel, path) in files {
			let meta = std::fs::metadata(&path).ok();
			let mtime = meta.as_ref().and_then(|m| m.modified().ok());
			let size = meta.map_or(0, |m| m.len());
			let hash = match self.known.get(&rel) {
				Some((t, s, h)) if *t == mtime && *s == size => h.clone(),
				_ => {
					let h = std::fs::read(&path).map(|b| hash(&b)).unwrap_or_default();
					if self.known.get(&rel).is_none_or(|(_, _, old)| *old != h) {
						changed.push(rel.clone());
					}
					h
				}
			};
			entries.push(FileEntry {
				path: rel.clone(),
				size,
				hash: hash.clone(),
			});
			seen.insert(rel, (mtime, size, hash));
		}
		changed.extend(self.known.keys().filter(|k| !seen.contains_key(*k)).cloned());
		self.known = seen;
		entries.sort_by(|a, b| a.path.cmp(&b.path));
		changed.sort();
		(entries, changed)
	}
}


const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub(crate) fn base64_encode(bytes: &[u8]) -> String {
	let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
	for chunk in bytes.chunks(3) {
		let n = (u32::from(chunk[0]) << 16) | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8) | u32::from(*chunk.get(2).unwrap_or(&0));
		for i in 0..4 {
			if i <= chunk.len() {
				out.push(ALPHABET[(n >> (18 - 6 * i)) as usize & 63] as char);
			} else {
				out.push('=');
			}
		}
	}
	out
}

pub fn base64_decode(text: &str) -> Result<Vec<u8>, String> {
	let value = |c: u8| ALPHABET.iter().position(|a| *a == c).map(|p| p as u32);
	let bytes = text.as_bytes();
	if !bytes.len().is_multiple_of(4) {
		return Err("bad base64 length".into());
	}
	let mut out = Vec::with_capacity(bytes.len() / 4 * 3);
	for chunk in bytes.chunks(4) {
		let pad = chunk.iter().rev().take_while(|c| **c == b'=').count();
		let mut n = 0u32;
		for (i, c) in chunk.iter().enumerate() {
			let v = if i >= 4 - pad { 0 } else { value(*c).ok_or("bad base64")? };
			n = (n << 6) | v;
		}
		let decoded = [(n >> 16) as u8, (n >> 8) as u8, n as u8];
		out.extend_from_slice(&decoded[..3 - pad]);
	}
	Ok(out)
}


#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn base64_round_trips() {
		for len in 0..10 {
			let data: Vec<u8> = (0..len).map(|i| (i * 37 + 5) as u8).collect();
			assert_eq!(base64_decode(&base64_encode(&data)).unwrap(), data);
		}
		assert_eq!(base64_encode(b"Man"), "TWFu");
		assert_eq!(base64_encode(b"Ma"), "TWE=");
	}

	#[test]
	fn paths_stay_inside() {
		assert!(checked_rel("scenes/a.mscene.ron").is_ok());
		for bad in ["", "/etc/passwd", "../x", "a/../b", "a//b", "C:/x", "a\\b"] {
			assert!(checked_rel(bad).is_err(), "{bad}");
		}
	}

	#[test]
	fn the_index_reports_changes() {
		let dir = std::env::temp_dir().join(format!("mochi_server_files_{}", std::process::id()));
		let _ = std::fs::remove_dir_all(&dir);
		std::fs::create_dir_all(dir.join("target")).unwrap();
		std::fs::write(dir.join("a.txt"), "a").unwrap();
		std::fs::write(dir.join("target/x"), "x").unwrap();
		let mut index = FileIndex::new(dir.clone());
		let (files, changed) = index.scan();
		assert_eq!(files.len(), 1);
		assert_eq!(changed, ["a.txt"]);
		assert!(index.scan().1.is_empty());
		std::fs::write(dir.join("a.txt"), "bb").unwrap();
		std::fs::remove_file(dir.join("a.txt")).unwrap();
		assert_eq!(index.scan().1, ["a.txt"]);
		let _ = std::fs::remove_dir_all(&dir);
	}
}
