// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::path::PathBuf;

use clap::Parser;
use mochi_studio::StudioOptions;


#[derive(Parser, Debug)]
#[command(name = "mochi-studio", version, about = "Mochi Engine Studio Editor")]
struct Cli {
	/// Project folder, or a scene file to open directly
	path: Option<PathBuf>,

	/// The same as PATH
	#[arg(short, long)]
	scene: Option<PathBuf>,

	/// Enable GPU validation layers
	#[arg(long)]
	validation: bool,

	/// RHI backend override (e.g. `vulkan`, `directx`)
	#[arg(long)]
	backend_rhi: Option<String>,

	/// PHI physics backend override (e.g. `baryon`, `jolt`, `physx`, `dummy`)
	#[arg(long)]
	backend_phi: Option<String>,

	/// AHI audio backend override (e.g. `cpal`)
	#[arg(long)]
	backend_ahi: Option<String>,

	/// Let MCP clients (AI agents) read and edit the open scene; connect them with `mochi mcp`
	#[arg(long, conflicts_with = "server")]
	mcp: bool,

	/// Edit a project hosted by `mochi-server` at host:port (token: MOCHI_TOKEN, else the one saved in Mochi Hub)
	#[arg(long, conflicts_with_all = ["path", "scene"])]
	server: Option<String>,

	/// The server project to open, when the server hosts several
	#[arg(long, requires = "server")]
	project: Option<String>,
}


fn main() {
	let cli = Cli::parse();
	let options = StudioOptions {
		initial_scene: cli.scene.or(cli.path),
		validation: cli.validation,
		backend_rhi: cli.backend_rhi,
		backend_phi: cli.backend_phi,
		backend_ahi: cli.backend_ahi,
		mcp: cli.mcp,
		server: cli.server,
		project: cli.project,
	};

	if let Err(err) = mochi_studio::run(options) {
		eprintln!("[Mochi Studio] Fatal error: {err}");
		mochi_nimbus::app::show_error("Mochi Studio could not start", &err.to_string());
		std::process::exit(1);
	}
}
