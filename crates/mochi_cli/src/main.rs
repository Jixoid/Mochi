// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::{
	path::PathBuf,
	process::{Command, exit},
};
use clap::{Parser, Subcommand};
use owo_colors::OwoColorize;

use mochi::project::Platform;
use mochi_cli::{compile, debug, export, init, pack, run, unpack};


fn main() {
	mochi::except::start();
	let cli = Cli::parse();
	main_cmd(cli.command);
}


#[derive(Parser, Debug)]
#[command(name = "mochi", version, about = "mochi engine cli tools")]
pub struct Cli {
	#[command(subcommand)]
	pub command: MainCommands,
}


#[derive(Subcommand, Debug)]
pub enum MainCommands {
	/// Compile project assets and scenes into `target/`
	Compile {
		/// Project directory
		#[arg(default_value = ".")]
		path: PathBuf,

		/// Recompile all sources even if up-to-date
		#[arg(short, long)]
		force: bool,

		/// Texture compression format (`bc7`, `astc`, or `none`)
		#[arg(long, value_enum, default_value_t = compile::TextureFormatArg::Bc7)]
		texture_format: compile::TextureFormatArg,
	},

	/// Run the game engine in debug
	Debug {
		/// Directory or scene to run
		#[arg(default_value = ".")]
		path: PathBuf,

		/// Override the start scene (relative to project root, e.g. `scenes/physics_heavy_cubes.mscene.ron`)
		#[arg(short, long)]
		scene: Option<String>,

		/// Enable validation layers
		#[arg(long)]
		validation: bool,

		/// Skip automatic asset/scene compilation before launch
		#[arg(long)]
		no_compile: bool,

		/// Recompile all sources even if up-to-date
		#[arg(short, long)]
		force_recompile: bool,

		/// RHI Backend
		#[arg(long)]
		backend_rhi: Option<String>,

		/// AHI Backend
		#[arg(long)]
		backend_ahi: Option<String>,

		/// PHI Backend
		#[arg(long)]
		backend_phi: Option<String>,
	},

	/// Write what the game draws to a video or to images, at a steady frame rate however slow the machine is (no sound)
	Record(RecordArgs),

	/// Create a new mochi project
	Init {
		/// Directory to initialize
		#[arg(default_value = ".")]
		path: PathBuf,

		/// Set the project name
		#[arg(short, long)]
		name: Option<String>,

		/// Set the project description
		#[arg(short, long)]
		desc: Option<String>,

		/// Do not initialize a new git repository
		#[arg(long)]
		no_git: bool,
	},

	/// Pack & Compile game
	Pack {
		/// Directory to pack game
		#[arg(default_value = ".")]
		path: PathBuf,

		/// Output file
		#[arg(short, long)]
		output: PathBuf,

		/// Skip automatic compilation and pack existing `target/` files
		#[arg(long)]
		no_compile: bool,

		/// Force full recompilation before packing
		#[arg(short, long)]
		force: bool,
	},

	/// Move or rename a project file or folder and update the references to it
	Mv {
		/// Path to move, relative to the project
		from: String,

		/// New path, relative to the project
		to: String,

		/// Project directory
		#[arg(short, long, default_value = ".")]
		project: PathBuf,
	},

	/// Copy an engine post effect (`bloom`, `engine://post/bloom.mpost.ron`) into `post/`, or an engine shader
	/// (`pbr`, `engine://shaders/pbr.qw`) into `shaders/`, to change it
	Eject(EjectArgs),

	/// Unpack or inspect a `.mpak` archive
	Unpack {
		/// Base `.mpak` file
		path: PathBuf,

		/// Comma-separated overlay `.mpak` files applied in order (later overrides earlier)
		#[arg(long, value_delimiter = ',')]
		overlay: Vec<PathBuf>,

		/// Extract archive contents into target directory
		#[arg(short, long)]
		out: Option<PathBuf>,

		/// Read a single file from the archive to stdout
		#[arg(long)]
		read: Option<String>,

		/// Print the archive file tree
		#[arg(long)]
		tree: bool,
	},

	/// Run a packaged `.mpak` game archive directly
	Run {
		/// Base `.mpak` archive
		path: PathBuf,

		/// Comma-separated overlay `.mpak` files applied in order (later overrides earlier)
		#[arg(long, value_delimiter = ',')]
		overlay: Vec<PathBuf>,

		/// Override the start scene inside the archive (e.g. `scenes/main.mscene`)
		#[arg(short, long)]
		scene: Option<String>,

		/// Enable validation layers
		#[arg(long)]
		validation: bool,

		/// RHI Backend
		#[arg(long)]
		backend_rhi: Option<String>,

		/// AHI Backend
		#[arg(long)]
		backend_ahi: Option<String>,

		/// PHI Backend
		#[arg(long)]
		backend_phi: Option<String>,
	},

	/// Export project to a standalone platform package (a folder for Linux or Windows, an APK for Android)
	Export(ExportArgs),

	/// Connect an MCP client (on stdin/stdout) to a running Mochi Studio started with `--mcp`
	Mcp {
		/// Pick the Studio that has this project open (default: the newest one)
		#[arg(short, long, conflicts_with = "server")]
		project: Option<PathBuf>,
		/// Connect to a mochi-server at host:port instead (token: MOCHI_TOKEN, else the one saved in Mochi Hub)
		#[arg(short, long)]
		server: Option<String>,
	},

	/// Open Mochi Hub: recent projects, new projects and saved servers
	Hub,

	/// Launch Mochi Studio (forwards all remaining arguments to mochi-studio)
	#[command(disable_help_flag = true)]
	Studio {
		/// Arguments forwarded directly to mochi-studio
		#[arg(trailing_var_arg = true, allow_hyphen_values = true)]
		args: Vec<String>,
	},

	/// Host projects for several Studios and MCP clients (forwards all remaining arguments to mochi-server)
	#[command(disable_help_flag = true)]
	Server {
		/// Arguments forwarded directly to mochi-server
		#[arg(trailing_var_arg = true, allow_hyphen_values = true)]
		args: Vec<String>,
	},
}

#[derive(clap::Args, Debug)]
pub struct RecordArgs {
	/// Directory or scene to record
	#[arg(default_value = ".")]
	path: PathBuf,

	/// The video (`film.mp4`, needs `ffmpeg`), or a folder for one PNG per frame
	#[arg(short, long)]
	output: PathBuf,

	/// How long the recording is
	#[arg(long, default_value_t = 10.0)]
	seconds: f32,

	/// Seconds of the game to skip
	#[arg(long, default_value_t = 0.0)]
	from: f32,

	/// Frames in a second
	#[arg(long, default_value_t = 60, value_parser = clap::value_parser!(u32).range(1..=1000))]
	fps: u32,

	/// Size of the images, `1920x1080` (default: the window size in `mochi.ron`)
	#[arg(long, value_parser = parse_size)]
	size: Option<(u32, u32)>,

	/// Override the start scene
	#[arg(short, long)]
	scene: Option<String>,

	/// Skip automatic asset/scene compilation before launch
	#[arg(long)]
	no_compile: bool,
}

/// `1920x1080`. Videos need even numbers.
fn parse_size(text: &str) -> Result<(u32, u32), String> {
	let size = text.split_once('x').and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)));
	match size {
		Some((w, h)) if w >= 16 && h >= 16 && w % 2 == 0 && h % 2 == 0 => Ok((w, h)),
		_ => Err("expected two even numbers like 1920x1080".to_string()),
	}
}

fn parse_platform(text: &str) -> Result<Platform, String> {
	Platform::from_id(text).ok_or_else(|| "expected `linux`, `windows` or `android`".to_string())
}

#[derive(clap::Args, Debug)]
pub struct ExportArgs {
	/// Project directory
	#[arg(default_value = ".")]
	path: PathBuf,

	/// Target platform: `linux`, `windows` or `android`
	#[arg(short, long, value_parser = parse_platform)]
	target: Platform,

	/// Output file (e.g. `game.apk`), or a folder for Linux and Windows [default: the project's export settings]
	#[arg(short, long)]
	output: Option<PathBuf>,

	/// Only tell what is missing on this computer for the export
	#[arg(long)]
	check: bool,

	/// Android ABI (e.g. `arm64-v8a`, `x86_64`) [default: the project's export settings]
	#[arg(long)]
	abi: Option<String>,

	/// Android minimum SDK API level [default: the project's export settings]
	#[arg(long)]
	api_level: Option<u32>,

	/// Android package ID [default: the project's export settings, or `org.qaos.mochi.<project_name>`]
	#[arg(long)]
	package_id: Option<String>,

	/// Folder with the engine for the target (`mochi-game`, `mochi-game.exe` or `libmochi_runtime.so`) [default: the
	/// export template of this version, downloaded once]
	#[arg(long)]
	template: Option<PathBuf>,

	/// Optional path to `libVkLayer_khronos_validation.so` (for the target ABI) to bundle Vulkan validation layers
	#[arg(long)]
	validation_layer: Option<PathBuf>,

	/// Skip automatic asset/scene compilation before exporting
	#[arg(long)]
	no_compile: bool,

	/// Force recompilation of assets, scenes and scripts
	#[arg(short, long)]
	force: bool,

	/// Signing keystore [default: the project's export settings, or a debug keystore made for the project]
	#[arg(long)]
	keystore: Option<PathBuf>,

	/// Keystore password [default: `MOCHI_KEYSTORE_PASSWORD`, which other users of the computer cannot see]
	#[arg(long)]
	ks_pass: Option<String>,

	/// Keystore key alias [default: the project's export settings]
	#[arg(long)]
	ks_key_alias: Option<String>,

	/// Key password [default: `MOCHI_KEY_PASSWORD`, or the keystore password]
	#[arg(long)]
	key_pass: Option<String>,
}

#[derive(clap::Args, Debug)]
pub struct EjectArgs {
	/// Engine path, effect name (`bloom`) or shader name (`pbr`)
	effect: String,

	/// Project directory
	#[arg(short, long, default_value = ".")]
	project: PathBuf,
}

fn main_cmd(cmd: MainCommands) {
	match cmd {
		MainCommands::Compile {
			path,
			force,
			texture_format,
		} => {
			compile::CompileInfo {
				path,
				force,
				texture_format,
			}
			.doit();
		}

		MainCommands::Debug {
			path,
			scene,
			validation,
			force_recompile,
			no_compile,
			backend_rhi,
			backend_ahi,
			backend_phi,
		} => {
			debug::DebugInfo {
				path,
				scene,
				validation,
				no_compile,
				force_recompile,
				backend_rhi,
				backend_ahi,
				backend_phi,
				record: None,
			}
			.doit();
		}

		MainCommands::Record(args) => {
			debug::DebugInfo {
				path: args.path,
				scene: args.scene,
				validation: false,
				no_compile: args.no_compile,
				force_recompile: false,
				backend_rhi: None,
				backend_ahi: None,
				backend_phi: None,
				record: Some((
					mochi::core::RecordOptions {
						output: args.output,
						from: args.from,
						seconds: args.seconds,
						fps: args.fps,
					},
					args.size,
				)),
			}
			.doit();
		}

		MainCommands::Init { path, name, desc, no_git } => {
			init::InitInfo { path, name, desc, no_git }.doit();
		}

		MainCommands::Pack {
			path,
			output,
			no_compile,
			force,
		} => {
			pack::PackInfo {
				path,
				output,
				no_compile,
				force,
			}
			.doit();
		}

		MainCommands::Mv { from, to, project } => match mochi_files::import::move_asset(&project, &from, &to) {
			Ok(report) => {
				println!("{} '{from}' -> '{to}'", "Moved".green().bold());
				for file in report.updated {
					println!("  updated {file}");
				}
			}
			Err(e) => {
				eprintln!("{} {e}", "error:".red().bold());
				exit(1);
			}
		},

		MainCommands::Eject(EjectArgs { effect, project }) => {
			let effect = match effect {
				e if e.contains("://") => e,
				e if mochi::rendering::shaders::engine_effect(&format!("engine://post/{e}.mpost.ron")).is_some() => {
					format!("engine://post/{e}.mpost.ron")
				}
				e => format!("engine://shaders/{e}.qw"),
			};
			match mochi::asset::eject(&project, &effect) {
				Ok(report) => {
					println!("{} '{effect}' -> '{}'", "Copied".green().bold(), report.path);
					for file in &report.written {
						println!("  wrote {file}");
					}
					if report.path.ends_with(".mpost.ron") {
						println!("Point the scene's PostProcess entry at '{}' to use the copy.", report.path);
					} else {
						println!("Name it in a material's `shader`, or in mochi.ron `rendering: (default_surface_shader: Some(\"{}\"))`.", report.path);
					}
				}
				Err(e) => {
					eprintln!("{} {e}", "error:".red().bold());
					exit(1);
				}
			}
		}

		MainCommands::Unpack {
			path,
			overlay,
			out,
			read,
			tree,
		} => {
			unpack::UnpackInfo {
				path,
				overlay,
				out,
				read,
				tree,
			}
			.doit();
		}

		MainCommands::Run {
			path,
			overlay,
			scene,
			validation,
			backend_rhi,
			backend_ahi,
			backend_phi,
		} => {
			run::RunInfo {
				path,
				overlay,
				scene,
				validation,
				backend_rhi,
				backend_ahi,
				backend_phi,
			}
			.doit();
		}

		MainCommands::Export(a) => {
			export::ExportInfo {
				path: a.path,
				target: a.target,
				output: a.output,
				check: a.check,
				abi: a.abi,
				api_level: a.api_level,
				package_id: a.package_id,
				template: a.template,
				validation_layer: a.validation_layer,
				no_compile: a.no_compile,
				force: a.force,
				keystore: a.keystore,
				ks_pass: a.ks_pass,
				ks_key_alias: a.ks_key_alias,
				key_pass: a.key_pass,
			}
			.doit();
		}

		MainCommands::Mcp { project, server } => {
			let result = match &server {
				Some(addr) => mochi_server::client_token(addr)
					.and_then(|token| mochi_mcp::run_stdio_bridge(mochi_mcp::BridgeTarget::Remote { addr, token: &token })),
				None => mochi_mcp::run_stdio_bridge(mochi_mcp::BridgeTarget::Local {
					project: project.as_deref(),
				}),
			};
			if let Err(e) = result {
				eprintln!("{} {e}", "error:".red().bold());
				std::process::exit(1);
			}
		}
		MainCommands::Hub => {
			launch_sibling("mochi-hub", Vec::new());
		}
		MainCommands::Studio { args } => {
			launch_sibling("mochi-studio", args);
		}
		MainCommands::Server { args } => {
			launch_sibling("mochi-server", args);
		}
	}
}


/// Runs another Mochi binary (`mochi-studio`, `mochi-hub`, `mochi-server`) and exits with its status.
fn launch_sibling(binary: &str, args: Vec<String>) {
	let path = mochi::project::sibling_binary(binary);
	match Command::new(&path).args(&args).status() {
		Ok(status) => exit(status.code().unwrap_or(1)),
		Err(e) => {
			eprintln!("{}{} failed to launch '{}': {e}", "error".red().bold(), ":".bright_black(), path.display());
			exit(1);
		}
	}
}
