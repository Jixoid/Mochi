/*
	This file is part of QAOS

	This file is licensed under the GNU General Public License version 3 (GPL3).

	You should have received a copy of the GNU General Public License
	along with QAOS. If not, see <https://www.gnu.org/licenses/>.

	Copyright (c) 2025-2026 by Kadir Aydın.
*/


use std::{
	path::PathBuf,
	process::{Command, exit},
};
use clap::{Parser, Subcommand};
use owo_colors::OwoColorize;

use mochi_cli::{compile, debug, init, pack, unpack};


fn main() {
	mochi::except::start();
	let cli = Cli::parse();
	main_cmd(cli.command);
}


#[derive(Parser, Debug)]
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

	/// Launch Mochi Studio (forwards all remaining arguments to mochi-studio)
	#[command(disable_help_flag = true)]
	Studio {
		/// Arguments forwarded directly to mochi-studio
		#[arg(trailing_var_arg = true, allow_hyphen_values = true)]
		args: Vec<String>,
	},
}

fn main_cmd(cmd: MainCommands) {
	match cmd {
		MainCommands::Compile { path, force } => {
			compile::CompileInfo { path, force }.doit();
		}

		MainCommands::Debug {
			path,
			scene,
			validation,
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
