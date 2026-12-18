// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::{
	collections::BTreeMap,
	fs,
	io::Write,
	path::{Component, Path, PathBuf},
};
use mochi_files::mpak::MPakReader;
use owo_colors::OwoColorize;

use crate::exit_panic;


pub struct UnpackInfo {
	pub path: PathBuf,
	pub overlay: Vec<PathBuf>,
	pub out: Option<PathBuf>,
	pub read: Option<String>,
	pub tree: bool,
}

impl UnpackInfo {
	pub fn doit(self) {
		if self.out.is_none() && self.read.is_none() && !self.tree {
			exit_panic!("specify at least one action: --out <PATH>, --read <PATH>, or --tree");
		}

		let mut buffers = Vec::with_capacity(1 + self.overlay.len());
		for pak_path in std::iter::once(&self.path).chain(self.overlay.iter()) {
			let data = fs::read(pak_path).unwrap_or_else(|e| exit_panic!("could not read `{}`: {e}", pak_path.display()));
			buffers.push((pak_path, data));
		}

		let mut merged: BTreeMap<&str, &[u8]> = BTreeMap::new();
		for (pak_path, data) in &buffers {
			let reader = MPakReader::load(data).unwrap_or_else(|e| exit_panic!("invalid mpak `{}`: {e}", pak_path.display()));
			for (entry_path, slice) in reader.entries() {
				merged.insert(entry_path, slice);
			}
		}

		if self.tree {
			print_tree(&merged);
		}

		if let Some(ref query) = self.read {
			let normalized = normalize_query(query);
			let Some(data) = merged.get(normalized.as_str()) else {
				exit_panic!("file not found in archive: `{normalized}`");
			};
			let mut stdout = std::io::stdout().lock();
			stdout
				.write_all(data)
				.and_then(|_| stdout.flush())
				.unwrap_or_else(|e| exit_panic!("could not write to stdout: {e}"));
		}

		if let Some(ref out_dir) = self.out {
			extract_all(&merged, out_dir);
		}
	}
}


fn normalize_query(query: &str) -> String {
	let s = query.replace('\\', "/");
	s.trim_start_matches("./").trim_start_matches('/').to_string()
}

fn extract_all(merged: &BTreeMap<&str, &[u8]>, out_dir: &Path) {
	fs::create_dir_all(out_dir).unwrap_or_else(|e| exit_panic!("could not create `{}`: {e}", out_dir.display()));

	for (&rel_path, &data) in merged {
		let mapped = rel_path.strip_prefix("engine://").map(|rest| format!("engine/{rest}"));
		let rel = Path::new(mapped.as_deref().unwrap_or(rel_path));
		if rel_path.is_empty() || !rel.components().all(|c| matches!(c, Component::Normal(_))) {
			exit_panic!("unsafe archive entry path: `{rel_path}`");
		}

		let dest = out_dir.join(rel);
		if let Some(parent) = dest.parent() {
			fs::create_dir_all(parent).unwrap_or_else(|e| exit_panic!("could not create `{}`: {e}", parent.display()));
		}

		fs::write(&dest, data).unwrap_or_else(|e| exit_panic!("could not write `{}`: {e}", dest.display()));
	}

	eprintln!(
		"{:>12} {} files into `{}`",
		"Unpacked".green().bold(),
		merged.len(),
		out_dir.display()
	);
}


#[derive(Default)]
struct TreeNode<'a> {
	dirs: BTreeMap<&'a str, TreeNode<'a>>,
	files: BTreeMap<&'a str, usize>,
}

impl<'a> TreeNode<'a> {
	fn insert(&mut self, path: &'a str, size: usize) {
		let mut parts = path.split('/').filter(|p| !p.is_empty()).map(|p| if p == "engine:" { "engine" } else { p }).peekable();
		let mut node = self;
		while let Some(part) = parts.next() {
			if parts.peek().is_none() {
				node.files.insert(part, size);
			} else {
				node = node.dirs.entry(part).or_default();
			}
		}
	}
}

fn print_tree(merged: &BTreeMap<&str, &[u8]>) {
	let mut root = TreeNode::default();
	let mut total_size = 0usize;
	for (&path, &data) in merged {
		root.insert(path, data.len());
		total_size += data.len();
	}

	println!(".");
	print_node(&root, "");
	println!("\n{} files, {}", merged.len(), format_size(total_size));
}

fn print_node(node: &TreeNode<'_>, prefix: &str) {
	let total = node.dirs.len() + node.files.len();
	let mut idx = 0usize;

	for (name, child) in &node.dirs {
		idx += 1;
		let is_last = idx == total;
		let connector = if is_last { "└── " } else { "├── " };
		println!("{prefix}{connector}{}/", name.blue().bold());

		let next_prefix = format!("{prefix}{}", if is_last { "    " } else { "│   " });
		print_node(child, &next_prefix);
	}

	for (name, &size) in &node.files {
		idx += 1;
		let is_last = idx == total;
		let connector = if is_last { "└── " } else { "├── " };
		println!("{prefix}{connector}{name} ({})", format_size(size).bright_black());
	}
}

fn format_size(bytes: usize) -> String {
	const KIB: usize = 1024;
	const MIB: usize = KIB * 1024;
	const GIB: usize = MIB * 1024;

	match () {
		_ if bytes >= GIB => format!("{:.2} GiB", bytes as f64 / GIB as f64),
		_ if bytes >= MIB => format!("{:.2} MiB", bytes as f64 / MIB as f64),
		_ if bytes >= KIB => format!("{:.2} KiB", bytes as f64 / KIB as f64),
		_ => format!("{bytes} B"),
	}
}
