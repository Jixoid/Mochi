// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use std::path::PathBuf;

use mochi::core::Engine;

use crate::exit_panic;


pub struct RunInfo {
	pub path: PathBuf,
	pub overlay: Vec<PathBuf>,
	pub scene: Option<String>,
	pub validation: bool,

	pub backend_rhi: Option<String>,
	pub backend_ahi: Option<String>,
	pub backend_phi: Option<String>,
}

impl RunInfo {
	pub fn doit(self) {
		if !self.path.is_file() {
			exit_panic!("mpak archive not found: '{}'", self.path.display());
		}

		let mut pak_paths = Vec::with_capacity(1 + self.overlay.len());
		pak_paths.push(self.path);
		for ov in self.overlay {
			if !ov.is_file() {
				exit_panic!("overlay mpak archive not found: '{}'", ov.display());
			}
			pak_paths.push(ov);
		}

		let scene_override = self.scene;
		let validation = self.validation;
		let backend_rhi = self.backend_rhi;
		let backend_ahi = self.backend_ahi;
		let backend_phi = self.backend_phi;

		let engine = Engine::from_pak(&pak_paths, move |config| {
			if let Some(scene) = scene_override {
				config.scene.start_scene = scene.replace('\\', "/");
			}
			if validation {
				config.rendering.validation = true;
			}
			if let Some(rhi) = backend_rhi {
				config.rhi = Some(rhi);
			}
			if let Some(ahi) = backend_ahi {
				config.ahi = Some(ahi);
			}
			if let Some(phi) = backend_phi {
				config.phi = Some(phi);
			}
		})
		.unwrap_or_else(|err| exit_panic!("{err}"));

		if let Err(err) = engine.run() {
			exit_panic!("runtime error: {err}");
		}
	}
}
