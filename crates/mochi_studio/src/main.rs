/*
	This file is part of QAOS

	This file is licensed under the GNU General Public License version 3 (GPL3).

	You should have received a copy of the GNU General Public License
	along with QAOS. If not, see <https://www.gnu.org/licenses/>.

	Copyright (c) 2025-2026 by Kadir Aydın.
*/


use std::path::PathBuf;

use mochi_studio::StudioLaunchMode;


fn main() {
	let mut args = std::env::args().skip(1);
	let mut mode = StudioLaunchMode::Hub;

	while let Some(arg) = args.next() {
		if arg == "--scene" || arg == "-s" {
			if let Some(p) = args.next() {
				mode = StudioLaunchMode::Editor(PathBuf::from(p));
			}
		} else if arg == "--project-settings" {
			if let Some(p) = args.next() {
				mode = StudioLaunchMode::ProjectSettings(PathBuf::from(p));
			}
		} else if !arg.starts_with('-') && matches!(mode, StudioLaunchMode::Hub) {
			mode = StudioLaunchMode::Editor(PathBuf::from(arg));
		}
	}

	if let Err(err) = mochi_studio::run_mode(mode) {
		eprintln!("[Mochi Studio] Fatal error: {err}");
		std::process::exit(1);
	}
}
