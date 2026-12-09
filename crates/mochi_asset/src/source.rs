// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use mochi_files::masset::MAssetError;
use mochi_files::mpak::{MPakReader, MpakError};
use mochi_files::mprefab::MPrefabError;
use mochi_files::mscene::MSceneError;


#[derive(Debug)]
pub enum AssetError {
	NotFound(String),
	Io(std::io::Error),
	Pak(MpakError),
	Asset(MAssetError),
	Scene(MSceneError),
	Prefab(MPrefabError),
	Runtime(String),
}

impl std::fmt::Display for AssetError {
	fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		match self {
			Self::NotFound(p) => write!(f, "asset not found: '{p}'"),
			Self::Io(e) => write!(f, "asset IO error: {e}"),
			Self::Pak(e) => write!(f, "mpak error: {e}"),
			Self::Asset(e) => write!(f, "masset error: {e}"),
			Self::Scene(e) => write!(f, "mscene error: {e}"),
			Self::Prefab(e) => write!(f, "mprefab error: {e}"),
			Self::Runtime(msg) => write!(f, "asset runtime error: {msg}"),
		}
	}
}

impl std::error::Error for AssetError {}

impl From<std::io::Error> for AssetError {
	fn from(e: std::io::Error) -> Self {
		Self::Io(e)
	}
}

impl From<MpakError> for AssetError {
	fn from(e: MpakError) -> Self {
		Self::Pak(e)
	}
}

impl From<MAssetError> for AssetError {
	fn from(e: MAssetError) -> Self {
		Self::Asset(e)
	}
}

impl From<MSceneError> for AssetError {
	fn from(e: MSceneError) -> Self {
		Self::Scene(e)
	}
}

impl From<MPrefabError> for AssetError {
	fn from(e: MPrefabError) -> Self {
		Self::Prefab(e)
	}
}


pub trait AssetSource: Send + Sync {
	fn read(&self, path: &str) -> Result<Vec<u8>, AssetError>;
	fn exists(&self, path: &str) -> bool;

	fn root_dir(&self) -> Option<&Path> {
		None
	}
}


pub struct DirSource {
	root: PathBuf,
}

impl DirSource {
	pub fn new(root: impl Into<PathBuf>) -> Self {
		Self { root: root.into() }
	}
}

impl AssetSource for DirSource {
	fn read(&self, path: &str) -> Result<Vec<u8>, AssetError> {
		let full = self.root.join(path);
		if !full.exists() {
			return Err(AssetError::NotFound(path.to_string()));
		}
		Ok(fs::read(full)?)
	}

	fn exists(&self, path: &str) -> bool {
		self.root.join(path).exists()
	}

	fn root_dir(&self) -> Option<&Path> {
		Some(&self.root)
	}
}


pub struct PakSource {
	buffers: Vec<Vec<u8>>,
	index: HashMap<String, (usize, usize, usize)>,
}

impl PakSource {
	pub fn from_file(path: impl AsRef<Path>) -> Result<Self, AssetError> {
		Self::from_files(&[path.as_ref().to_path_buf()])
	}

	/// Loads a base `.mpak` archive followed by optional overlay `.mpak` archives.
	/// Later overlays override entries from earlier archives with the same key.
	pub fn from_files(paths: &[PathBuf]) -> Result<Self, AssetError> {
		let mut buffers = Vec::with_capacity(paths.len());
		for path in paths {
			buffers.push(fs::read(path)?);
		}
		Self::from_bytes_layered(buffers)
	}

	pub fn from_bytes(buffer: Vec<u8>) -> Result<Self, AssetError> {
		Self::from_bytes_layered(vec![buffer])
	}

	pub fn from_bytes_layered(buffers: Vec<Vec<u8>>) -> Result<Self, AssetError> {
		let mut index = HashMap::new();
		for (buf_idx, buffer) in buffers.iter().enumerate() {
			let reader = MPakReader::load(buffer)?;
			let base_ptr = buffer.as_ptr() as usize;
			for (k, slice) in reader.entries() {
				let start = slice.as_ptr() as usize - base_ptr;
				index.insert(k.to_string(), (buf_idx, start, start + slice.len()));
			}
		}
		Ok(Self { buffers, index })
	}
}

impl AssetSource for PakSource {
	fn read(&self, path: &str) -> Result<Vec<u8>, AssetError> {
		let &(buf_idx, start, end) = self.index.get(path).ok_or_else(|| AssetError::NotFound(path.to_string()))?;
		Ok(self.buffers[buf_idx][start..end].to_vec())
	}

	fn exists(&self, path: &str) -> bool {
		self.index.contains_key(path)
	}
}
