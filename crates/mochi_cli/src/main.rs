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
	/// (`pbr.frag`, `engine://shaders/pbr.frag.qw`) into `shaders/`, to change it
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

	/// Export project to a standalone platform package (e.g. Android APK)
	Export {
		/// Project directory
		#[arg(default_value = ".")]
		path: PathBuf,

		/// Target platform
		#[arg(short, long, value_enum, default_value_t = export::ExportTarget::Android)]
		target: export::ExportTarget,

		/// Output file (e.g. `game.apk`)
		#[arg(short, long)]
		output: PathBuf,

		/// Android ABI (e.g. `arm64-v8a`, `armeabi-v7a`)
		#[arg(long, default_value = "arm64-v8a")]
		abi: String,

		/// Android minimum SDK API level
		#[arg(long, default_value_t = 29)]
		api_level: u32,

		/// Android package ID (defaults to `org.qaos.mochi.<project_name>`)
		#[arg(long)]
		package_id: Option<String>,

		/// Optional prebuilt `libmochi_runtime.so` export template
		#[arg(long)]
		runtime_so: Option<PathBuf>,

		/// Optional path to `libVkLayer_khronos_validation.so` (for the target ABI) to bundle Vulkan validation layers
		#[arg(long)]
		validation_layer: Option<PathBuf>,

		/// Skip automatic asset/scene compilation before exporting
		#[arg(long)]
		no_compile: bool,

		/// Force recompilation of assets, scenes, and runtime template
		#[arg(short, long)]
		force: bool,

		/// Optional signing keystore path (auto-generates debug keystore if omitted)
		#[arg(long)]
		keystore: Option<PathBuf>,

		/// Keystore password
		#[arg(long, default_value = "android")]
		ks_pass: String,

		/// Keystore key alias
		#[arg(long, default_value = "androiddebugkey")]
		ks_key_alias: String,

		/// Key password
		#[arg(long, default_value = "android")]
		key_pass: String,
	},

	/// Launch Mochi Studio (forwards all remaining arguments to mochi-studio)
	#[command(disable_help_flag = true)]
	Studio {
		/// Arguments forwarded directly to mochi-studio
		#[arg(trailing_var_arg = true, allow_hyphen_values = true)]
		args: Vec<String>,
	},
}

#[derive(clap::Args, Debug)]
pub struct EjectArgs {
	/// Engine path, effect name (`bloom`) or shader name (`pbr.frag`)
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

		MainCommands::Export {
			path,
			target,
			output,
			abi,
			api_level,
			package_id,
			runtime_so,
			validation_layer,
			no_compile,
			force,
			keystore,
			ks_pass,
			ks_key_alias,
			key_pass,
		} => {
			export::ExportInfo {
				path,
				target,
				output,
				abi,
				api_level,
				package_id,
				runtime_so,
				validation_layer,
				no_compile,
				force,
				keystore,
				ks_pass,
				ks_key_alias,
				key_pass,
			}
			.doit();
		}

		MainCommands::Studio { args } => {
			launch_studio(args);
		}
	}
}


fn launch_studio(args: Vec<String>) {
	#[cfg(debug_assertions)]
	const CANDIDATES: &[&str] = &["mochi-studio.debug", "mochi-studio"];
	#[cfg(not(debug_assertions))]
	const CANDIDATES: &[&str] = &["mochi-studio"];

	let suffix = std::env::consts::EXE_SUFFIX;

	// Check sibling directory of current executable first
	if let Ok(exe) = std::env::current_exe()
		&& let Some(dir) = exe.parent()
	{
		for name in CANDIDATES {
			let candidate = dir.join(format!("{name}{suffix}"));
			if candidate.is_file() {
				match Command::new(&candidate).args(&args).status() {
					Ok(status) => exit(status.code().unwrap_or(1)),
					Err(e) => {
						eprintln!(
							"{}{} failed to launch '{}': {e}",
							"error".red().bold(),
							":".bright_black(),
							candidate.display()
						);
						exit(1);
					}
				}
			}
		}
	}

	// Fallback to PATH
	for name in CANDIDATES {
		match Command::new(name).args(&args).status() {
			Ok(status) => exit(status.code().unwrap_or(1)),
			Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
			Err(e) => {
				eprintln!("{}{} failed to launch '{name}': {e}", "error".red().bold(), ":".bright_black());
				exit(1);
			}
		}
	}

	eprintln!(
		"{}{} could not find studio binary (tried: {})",
		"error".red().bold(),
		":".bright_black(),
		CANDIDATES.join(", ")
	);
	exit(1);
}
