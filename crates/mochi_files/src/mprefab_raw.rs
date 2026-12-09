// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::mprefab::MPrefabWriter;
use crate::mscene::MSceneReader;
use crate::mscene_raw::{RawEntity, RawScene, RawSceneError, RawSceneSettings};


#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct RawPrefab {
	pub name: String,
	pub root: RawEntity,
}

impl RawPrefab {
	pub fn compile_file(project_dir: impl AsRef<Path>, ron_path: impl AsRef<Path>) -> Result<Vec<u8>, RawSceneError> {
		let project_dir = project_dir.as_ref();
		let ron_path = ron_path.as_ref();
		let resolved = if ron_path.is_absolute() {
			ron_path.to_path_buf()
		} else {
			project_dir.join(ron_path)
		};
		let ron_src = fs::read_to_string(&resolved)?;
		let base_dir = resolved.parent().unwrap_or(project_dir);
		Self::compile_str(project_dir, base_dir, &ron_src)
	}

	pub fn compile_str(project_dir: impl AsRef<Path>, base_dir: impl AsRef<Path>, ron_src: &str) -> Result<Vec<u8>, RawSceneError> {
		let raw: RawPrefab = ron::from_str(ron_src).map_err(RawSceneError::Ron)?;
		raw.compile(project_dir, base_dir)
	}

	pub fn compile(&self, project_dir: impl AsRef<Path>, base_dir: impl AsRef<Path>) -> Result<Vec<u8>, RawSceneError> {
		// Reuse RawScene's exact flattening, path validation, and component resolution pipeline
		let temp_scene = RawScene {
			name: self.name.clone(),
			settings: RawSceneSettings::default(),
			entities: vec![self.root.clone()],
		};
		let scene_bytes = temp_scene.compile(project_dir, base_dir)?;
		let scene_reader = MSceneReader::load(&scene_bytes)
			.map_err(|e| RawSceneError::Io(std::io::Error::other(format!("Failed to decode compiled prefab: {e}"))))?;
		let data = scene_reader.data();

		let mut writer = MPrefabWriter::new(&data.name);
		for asset in &data.assets {
			writer.intern_asset(asset.clone());
		}
		for script in &data.scripts {
			writer.intern_script(script.clone());
		}
		for entity in &data.entities {
			writer.add_entity(entity.clone());
		}
		Ok(writer.save())
	}
}
