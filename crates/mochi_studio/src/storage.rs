// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};


#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StorageEntry {
	pub name: String,
	pub path_or_uri: String,
	pub is_dir: bool,
}

pub trait StorageBackend: Send + Sync {
	fn read_bytes(&self, path_or_uri: &str) -> Result<Vec<u8>, String>;
	fn write_bytes(&self, path_or_uri: &str, data: &[u8]) -> Result<(), String>;
	fn list_dir(&self, path_or_uri: &str) -> Result<Vec<StorageEntry>, String>;
	fn exists(&self, path_or_uri: &str) -> bool;
	fn create_dir_all(&self, path_or_uri: &str) -> Result<(), String>;

	fn is_saf_uri(&self, path_or_uri: &str) -> bool {
		path_or_uri.starts_with("content://")
	}
}


#[derive(Default, Debug)]
pub struct DesktopFsStorage;

impl StorageBackend for DesktopFsStorage {
	fn read_bytes(&self, path_or_uri: &str) -> Result<Vec<u8>, String> {
		fs::read(path_or_uri).map_err(|e| format!("Okuma hatası ({path_or_uri}): {e}"))
	}

	fn write_bytes(&self, path_or_uri: &str, data: &[u8]) -> Result<(), String> {
		let p = Path::new(path_or_uri);
		if let Some(parent) = p.parent() {
			fs::create_dir_all(parent).map_err(|e| format!("Dizin oluşturma hatası ({}): {e}", parent.display()))?;
		}
		fs::write(p, data).map_err(|e| format!("Yazma hatası ({path_or_uri}): {e}"))
	}

	fn list_dir(&self, path_or_uri: &str) -> Result<Vec<StorageEntry>, String> {
		let mut out = Vec::new();
		let rd = fs::read_dir(path_or_uri).map_err(|e| format!("Dizin okuma hatası ({path_or_uri}): {e}"))?;
		for item in rd.flatten() {
			let p = item.path();
			let name = item.file_name().to_string_lossy().to_string();
			out.push(StorageEntry {
				name,
				path_or_uri: p.to_string_lossy().to_string(),
				is_dir: p.is_dir(),
			});
		}
		out.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then_with(|| a.name.cmp(&b.name)));
		Ok(out)
	}

	fn exists(&self, path_or_uri: &str) -> bool {
		Path::new(path_or_uri).exists()
	}

	fn create_dir_all(&self, path_or_uri: &str) -> Result<(), String> {
		fs::create_dir_all(path_or_uri).map_err(|e| format!("Dizin oluşturma hatası ({path_or_uri}): {e}"))
	}
}


#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SafTreeGrant {
	pub tree_uri: String,
	pub display_name: String,
}

#[derive(Debug)]
pub struct AndroidSafStorage {
	pub app_files_dir: PathBuf,
	grants: Mutex<Vec<SafTreeGrant>>,
}

impl AndroidSafStorage {
	pub fn new(app_files_dir: PathBuf) -> Self {
		Self {
			app_files_dir,
			grants: Mutex::new(Vec::new()),
		}
	}

	pub fn register_saf_grant(&self, grant: SafTreeGrant) {
		if let Ok(mut list) = self.grants.lock()
			&& !list.iter().any(|g| g.tree_uri == grant.tree_uri)
		{
			list.push(grant);
		}
	}

	pub fn grants(&self) -> Vec<SafTreeGrant> {
		self.grants.lock().map(|g| g.clone()).unwrap_or_default()
	}

	fn resolve_internal(&self, path: &str) -> PathBuf {
		let p = Path::new(path);
		if p.is_absolute() {
			p.to_path_buf()
		} else {
			self.app_files_dir.join(p)
		}
	}
}

impl StorageBackend for AndroidSafStorage {
	fn read_bytes(&self, path_or_uri: &str) -> Result<Vec<u8>, String> {
		if self.is_saf_uri(path_or_uri) {
			return Err(format!(
				"SAF DocumentFile okuma henüz JNI köprüsü üzerinden bağlanmadı: {path_or_uri}"
			));
		}
		let p = self.resolve_internal(path_or_uri);
		DesktopFsStorage.read_bytes(&p.to_string_lossy())
	}

	fn write_bytes(&self, path_or_uri: &str, data: &[u8]) -> Result<(), String> {
		if self.is_saf_uri(path_or_uri) {
			return Err(format!(
				"SAF DocumentFile yazma henüz JNI köprüsü üzerinden bağlanmadı: {path_or_uri}"
			));
		}
		let p = self.resolve_internal(path_or_uri);
		DesktopFsStorage.write_bytes(&p.to_string_lossy(), data)
	}

	fn list_dir(&self, path_or_uri: &str) -> Result<Vec<StorageEntry>, String> {
		if self.is_saf_uri(path_or_uri) {
			return Err(format!(
				"SAF DocumentFile dizin listeleme henüz JNI köprüsü üzerinden bağlanmadı: {path_or_uri}"
			));
		}
		let p = self.resolve_internal(path_or_uri);
		DesktopFsStorage.list_dir(&p.to_string_lossy())
	}

	fn exists(&self, path_or_uri: &str) -> bool {
		if self.is_saf_uri(path_or_uri) {
			return self
				.grants
				.lock()
				.is_ok_and(|g| g.iter().any(|item| path_or_uri.starts_with(&item.tree_uri)));
		}
		self.resolve_internal(path_or_uri).exists()
	}

	fn create_dir_all(&self, path_or_uri: &str) -> Result<(), String> {
		if self.is_saf_uri(path_or_uri) {
			return Err(format!(
				"SAF DocumentFile dizin oluşturma henüz JNI köprüsü üzerinden bağlanmadı: {path_or_uri}"
			));
		}
		let p = self.resolve_internal(path_or_uri);
		DesktopFsStorage.create_dir_all(&p.to_string_lossy())
	}
}


pub fn default_storage(app_data_dir: PathBuf) -> Box<dyn StorageBackend> {
	#[cfg(target_os = "android")]
	{
		Box::new(AndroidSafStorage::new(app_data_dir))
	}
	#[cfg(not(target_os = "android"))]
	{
		let _ = app_data_dir;
		Box::new(DesktopFsStorage)
	}
}


#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn desktop_fs_storage_roundtrips_and_lists_entries() {
		let dir = std::env::temp_dir().join(format!("mochi_storage_test_{}", std::process::id()));
		let _ = fs::remove_dir_all(&dir);
		let storage = DesktopFsStorage;

		let file_path = dir.join("sub/hello.txt");
		let file_str = file_path.to_string_lossy().to_string();
		storage.write_bytes(&file_str, b"mochi").expect("write");
		assert!(storage.exists(&file_str));
		assert_eq!(storage.read_bytes(&file_str).expect("read"), b"mochi");

		let entries = storage.list_dir(&dir.to_string_lossy()).expect("list");
		assert_eq!(entries.len(), 1);
		assert!(entries[0].is_dir);
		assert_eq!(entries[0].name, "sub");

		let _ = fs::remove_dir_all(&dir);
	}

	#[test]
	fn android_saf_storage_tracks_persisted_tree_grants() {
		let saf = AndroidSafStorage::new(PathBuf::from("/data/user/0/org.qaos.mochi.studio/files"));
		let uri = "content://com.android.externalstorage.documents/tree/primary%3AMochiProjects";
		assert!(!saf.exists(uri));
		saf.register_saf_grant(SafTreeGrant {
			tree_uri: uri.to_string(),
			display_name: "MochiProjects".to_string(),
		});
		assert!(saf.exists(uri));
		assert_eq!(saf.grants().len(), 1);
	}
}
