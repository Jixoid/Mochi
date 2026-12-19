// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::path::{Path, PathBuf};

use clap::Parser;
use mochi_server::{Accept, Host, Listener, ProjectEntry, ServerConfig};


/// Hosts Mochi projects for remote Mochi Studios and MCP clients.
#[derive(Parser)]
#[command(name = "mochi-server", version)]
struct Args {
	/// The server configuration [default: ./server.ron if present, else server.ron in the user config folder]
	#[arg(short, long)]
	config: Option<PathBuf>,
	/// Writes a starting configuration with fresh tokens and exits
	#[arg(long)]
	init: bool,
	/// With --init: the project folder to host (default: the current folder when it is a project, else an example entry to edit)
	#[arg(long, requires = "init")]
	project: Option<PathBuf>,
	/// Overrides the configured `host:port`
	#[arg(short, long)]
	listen: Option<String>,
}


fn fail(msg: impl std::fmt::Display) -> ! {
	eprintln!("error: {msg}");
	std::process::exit(1);
}

/// `./server.ron` when it exists, else the one in the user config folder.
fn default_config() -> PathBuf {
	let local = PathBuf::from("server.ron");
	if local.is_file() {
		return local;
	}
	mochi_server::server_config_file().unwrap_or(local)
}


fn main() {
	let args = Args::parse();
	let path = args.config.clone().unwrap_or_else(default_config);
	if args.init {
		let start = match &args.config {
			Some(p) => format!("mochi server -c {}", p.display()),
			None => "mochi server".into(),
		};
		init(&path, args.project.as_deref(), &start);
		return;
	}
	if !path.is_file() {
		fail(format!(
			"no server configuration at {}\n       create one with `mochi server --init --project <project folder>`, or pass `-c <file>`",
			path.display()
		));
	}
	let config = ServerConfig::load(&path).unwrap_or_else(|e| fail(e));
	let listen = args.listen.unwrap_or(config.listen.clone());
	let host = Host::new(config.projects, config.users);
	let _listener = Listener::start(host, &listen, Accept { studios: true, mcp: true }).unwrap_or_else(|e| fail(e));
	println!("mochi-server listening on {listen} ({})", path.display());
	loop {
		std::thread::park();
	}
}

fn init(path: &Path, project: Option<&Path>, start: &str) {
	if path.exists() {
		fail(format!("{} already exists", path.display()));
	}
	let mut config = ServerConfig::example();
	let here = Path::new(".").join("mochi.ron").is_file().then(|| Path::new("."));
	let project = project.or(here);
	if let Some(dir) = project {
		let dir = std::fs::canonicalize(dir).unwrap_or_else(|e| fail(format!("{}: {e}", dir.display())));
		if !dir.join("mochi.ron").is_file() {
			fail(format!("{} has no mochi.ron", dir.display()));
		}
		config.projects = vec![ProjectEntry {
			name: dir.file_name().map_or("game".into(), |n| n.to_string_lossy().into_owned()),
			dir,
		}];
	}
	if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
		std::fs::create_dir_all(parent).unwrap_or_else(|e| fail(format!("{}: {e}", parent.display())));
	}
	write_private(path, &config.to_text()).unwrap_or_else(|e| fail(format!("{}: {e}", path.display())));
	println!("Wrote {}", path.display());
	if project.is_none() {
		println!("Set the project folders in it and give each user their token, then start it with `{start}`.");
	} else {
		println!("Give each user their token, then start the server with `{start}`.");
	}
}

/// The file holds every user's token, so only its owner may read it.
fn write_private(path: &Path, text: &str) -> std::io::Result<()> {
	use std::io::Write;
	let mut options = std::fs::OpenOptions::new();
	options.write(true).create_new(true);
	#[cfg(unix)]
	std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
	options.open(path)?.write_all(text.as_bytes())
}
