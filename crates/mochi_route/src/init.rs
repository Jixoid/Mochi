/*
	This file is part of QAOS

	This file is licensed under the GNU General Public License version 3 (GPL3).

	You should have received a copy of the GNU General Public License
	along with QAOS. If not, see <https://www.gnu.org/licenses/>.

	Copyright (c) 2025-2026 by Kadir Aydın.
*/


use std::env;
use owo_colors::OwoColorize;

use crate::Error;


pub struct InitInfo {
	pub path: String,
	pub name: String,
	pub desc: String,
	pub no_git: bool,
	pub force: bool,
}

pub fn init(info: InitInfo) -> Result<(), Error> {
	let cwd = env::current_dir()?;
	let (proj_name, path) = mochi_studio::projects::init_project(&cwd, &info.path, &info.name, &info.desc, info.no_git, info.force)
		.map_err(|msg| Error::New | msg)?;

	eprintln!("{:>12} project '{}' at {}", "Created".green().bold(), proj_name, path.display());

	Ok(())
}
