// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use std::path::PathBuf;


fn main() {
	let mut args = std::env::args().skip(1);
	let mut initial_scene: Option<PathBuf> = None;

	while let Some(arg) = args.next() {
		if arg == "--scene" || arg == "-s" {
			if let Some(p) = args.next() {
				initial_scene = Some(PathBuf::from(p));
			}
		} else if !arg.starts_with('-') && initial_scene.is_none() {
			initial_scene = Some(PathBuf::from(arg));
		}
	}

	if let Err(err) = mochi_studio::run(initial_scene) {
		eprintln!("[Mochi Studio] Fatal error: {err}");
		std::process::exit(1);
	}
}
