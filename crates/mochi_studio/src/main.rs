// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use std::path::PathBuf;

use clap::Parser;
use mochi_studio::StudioOptions;


#[derive(Parser, Debug)]
#[command(name = "mochi-studio", version, about = "Mochi Engine Studio Editor")]
struct Cli {
	/// Scene file to open directly
	path: Option<PathBuf>,

	/// Scene file to open directly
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
}


fn main() {
	let cli = Cli::parse();
	let options = StudioOptions {
		initial_scene: cli.scene.or(cli.path),
		validation: cli.validation,
		backend_rhi: cli.backend_rhi,
		backend_phi: cli.backend_phi,
		backend_ahi: cli.backend_ahi,
	};

	if let Err(err) = mochi_studio::run(options) {
		eprintln!("[Mochi Studio] Fatal error: {err}");
		std::process::exit(1);
	}
}
