// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with QW. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use std::collections::HashMap;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};


#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum VfsMount {
	/// Project root (`res://`)
	Res,
	/// Built-in engine shaders & default assets (`engine://`)
	Engine,
	/// User/temporary settings & caches (`user://`)
	User,
}

impl VfsMount {
	pub fn scheme(self) -> &'static str {
		match self {
			Self::Res => "res://",
			Self::Engine => "engine://",
			Self::User => "user://",
		}
	}
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct VfsPath {
	pub mount: VfsMount,
	pub rel: String,
}

impl VfsPath {
	pub fn parse(input: &str) -> Result<Self, String> {
		let trimmed = input.trim().replace('\\', "/");
		let (mount, rest) = if let Some(r) = trimmed.strip_prefix("res://") {
			(VfsMount::Res, r)
		} else if let Some(r) = trimmed.strip_prefix("engine://") {
			(VfsMount::Engine, r)
		} else if let Some(r) = trimmed.strip_prefix("user://") {
			(VfsMount::User, r)
		} else if trimmed.starts_with('/') {
			return Err(format!("Absolute OS paths are not valid VFS paths: '{input}'"));
		} else {
			(VfsMount::Res, trimmed.as_str())
		};

		let mut parts: Vec<&str> = Vec::new();
		for comp in Path::new(rest).components() {
			match comp {
				Component::Normal(s) => {
					if let Some(st) = s.to_str()
						&& !st.is_empty()
					{
						parts.push(st);
					}
				}
				Component::CurDir => {}
				Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
					return Err(format!("Invalid VFS path traversal: '{input}'"));
				}
			}
		}

		Ok(Self {
			mount,
			rel: parts.join("/"),
		})
	}

	pub fn to_uri(&self) -> String {
		format!("{}{}", self.mount.scheme(), self.rel)
	}
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct AssetId(pub u128);

static ASSET_ID_COUNTER: AtomicU64 = AtomicU64::new(1);

impl AssetId {
	pub fn generate() -> Self {
		let nanos = SystemTime::now()
			.duration_since(UNIX_EPOCH)
			.map(|d| d.as_nanos() as u64)
			.unwrap_or(0);
		let seq = ASSET_ID_COUNTER.fetch_add(1, Ordering::Relaxed);
		let pid = std::process::id() as u64;
		let hi = nanos ^ (pid.rotate_left(32));
		let lo = seq.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ nanos.rotate_left(17);
		Self(((hi as u128) << 64) | (lo as u128))
	}

	pub fn to_uuid_string(self) -> String {
		let b = self.0.to_be_bytes();
		format!(
			"{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
			b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7], b[8], b[9], b[10], b[11], b[12], b[13], b[14], b[15]
		)
	}

	pub fn parse_uuid(s: &str) -> Option<Self> {
		let clean: String = s.chars().filter(|&c| c != '-').collect();
		if clean.len() != 32 {
			return None;
		}
		u128::from_str_radix(&clean, 16).ok().map(Self)
	}
}

#[derive(Clone, Debug)]
pub struct Vfs {
	res_root: PathBuf,
	engine_root: PathBuf,
	user_root: PathBuf,
	id_to_path: HashMap<AssetId, VfsPath>,
	path_to_id: HashMap<VfsPath, AssetId>,
}

impl Vfs {
	pub fn new(res_root: PathBuf, engine_root: PathBuf, user_root: PathBuf) -> Self {
		Self {
			res_root,
			engine_root,
			user_root,
			id_to_path: HashMap::new(),
			path_to_id: HashMap::new(),
		}
	}

	pub fn mount_root(&self, mount: VfsMount) -> &Path {
		match mount {
			VfsMount::Res => &self.res_root,
			VfsMount::Engine => &self.engine_root,
			VfsMount::User => &self.user_root,
		}
	}

	pub fn resolve(&self, vfs_path: &VfsPath) -> PathBuf {
		let root = self.mount_root(vfs_path.mount);
		if vfs_path.rel.is_empty() {
			root.to_path_buf()
		} else {
			root.join(&vfs_path.rel)
		}
	}

	pub fn to_res_path(&self, os_path: &Path) -> Option<VfsPath> {
		let rel = os_path.strip_prefix(&self.res_root).ok()?;
		VfsPath::parse(&format!("res://{}", rel.to_string_lossy())).ok()
	}

	pub fn ensure_asset_id(&mut self, vfs_path: &VfsPath) -> Result<AssetId, String> {
		if let Some(&id) = self.path_to_id.get(vfs_path) {
			return Ok(id);
		}
		let os_path = self.resolve(vfs_path);
		let meta_path = meta_path_for(&os_path);

		let id = if let Ok(txt) = fs::read_to_string(&meta_path)
			&& let Some(parsed) = txt
				.lines()
				.find_map(|l| l.trim().strip_prefix("id=").and_then(AssetId::parse_uuid))
		{
			parsed
		} else {
			let new_id = AssetId::generate();
			if os_path.exists() {
				let _ = fs::write(&meta_path, format!("id={}\n", new_id.to_uuid_string()));
			}
			new_id
		};

		self.id_to_path.insert(id, vfs_path.clone());
		self.path_to_id.insert(vfs_path.clone(), id);
		Ok(id)
	}

	pub fn path_for_id(&self, id: AssetId) -> Option<&VfsPath> {
		self.id_to_path.get(&id)
	}

	pub fn id_for_path(&self, path: &VfsPath) -> Option<AssetId> {
		self.path_to_id.get(path).copied()
	}

	pub fn create_folder(&self, vfs_path: &VfsPath) -> Result<(), String> {
		let os = self.resolve(vfs_path);
		fs::create_dir_all(&os).map_err(|e| format!("Klasör oluşturulamadı ({}): {e}", vfs_path.to_uri()))
	}

	pub fn rename(&mut self, from: &VfsPath, to: &VfsPath) -> Result<(), String> {
		let src = self.resolve(from);
		let dst = self.resolve(to);
		if let Some(parent) = dst.parent() {
			fs::create_dir_all(parent).map_err(|e| format!("Hedef klasör oluşturulamadı: {e}"))?;
		}
		fs::rename(&src, &dst).map_err(|e| format!("Yeniden adlandırma hatası: {e}"))?;

		let src_meta = meta_path_for(&src);
		let dst_meta = meta_path_for(&dst);
		if src_meta.is_file() {
			let _ = fs::rename(&src_meta, &dst_meta);
		}

		if let Some(id) = self.path_to_id.remove(from) {
			self.path_to_id.insert(to.clone(), id);
			self.id_to_path.insert(id, to.clone());
		}
		Ok(())
	}

	pub fn delete(&mut self, vfs_path: &VfsPath) -> Result<(), String> {
		let os = self.resolve(vfs_path);
		if os.is_dir() {
			fs::remove_dir_all(&os).map_err(|e| format!("Klasör silinemedi: {e}"))?;
		} else if os.is_file() {
			fs::remove_file(&os).map_err(|e| format!("Dosya silinemedi: {e}"))?;
		}
		let meta = meta_path_for(&os);
		if meta.is_file() {
			let _ = fs::remove_file(meta);
		}
		if let Some(id) = self.path_to_id.remove(vfs_path) {
			self.id_to_path.remove(&id);
		}
		Ok(())
	}

	pub fn import_external_file(&mut self, external_os_path: &Path, target_dir_vfs: &VfsPath) -> Result<(VfsPath, AssetId), String> {
		if !external_os_path.is_file() {
			return Err(format!("İçe aktarılacak dosya bulunamadı: {}", external_os_path.display()));
		}
		let file_name = external_os_path
			.file_name()
			.and_then(|s| s.to_str())
			.ok_or_else(|| "Geçersiz dosya adı".to_string())?;
		let dst_uri = if target_dir_vfs.rel.is_empty() {
			format!("{}{file_name}", target_dir_vfs.mount.scheme())
		} else {
			format!("{}{}/{file_name}", target_dir_vfs.mount.scheme(), target_dir_vfs.rel)
		};
		let dst_vfs = VfsPath::parse(&dst_uri)?;
		let dst_os = self.resolve(&dst_vfs);
		if let Some(parent) = dst_os.parent() {
			fs::create_dir_all(parent).map_err(|e| format!("Hedef klasör oluşturulamadı: {e}"))?;
		}
		fs::copy(external_os_path, &dst_os).map_err(|e| format!("Dosya kopyalanamadı: {e}"))?;
		let id = self.ensure_asset_id(&dst_vfs)?;
		Ok((dst_vfs, id))
	}
}

fn meta_path_for(path: &Path) -> PathBuf {
	let mut os = path.as_os_str().to_os_string();
	os.push(".meta");
	PathBuf::from(os)
}


#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn vfs_path_parses_mounts_and_blocks_traversal() {
		let p = VfsPath::parse("res://assets/models/hero.glb").unwrap();
		assert_eq!(p.mount, VfsMount::Res);
		assert_eq!(p.rel, "assets/models/hero.glb");
		assert_eq!(p.to_uri(), "res://assets/models/hero.glb");

		let e = VfsPath::parse("engine://shaders/pbr.frag").unwrap();
		assert_eq!(e.mount, VfsMount::Engine);
		assert_eq!(e.to_uri(), "engine://shaders/pbr.frag");

		assert!(VfsPath::parse("res://../../etc/passwd").is_err());
		assert!(VfsPath::parse("/etc/passwd").is_err());
	}

	#[test]
	fn vfs_rename_preserves_persistent_asset_id_and_import_works() {
		let base = std::env::temp_dir().join(format!("mochi_vfs_test_{}", std::process::id()));
		let _ = fs::remove_dir_all(&base);
		let res_dir = base.join("project");
		let ext_file = base.join("dropped_tex.png");
		fs::create_dir_all(&res_dir).unwrap();
		fs::write(&ext_file, b"PNGDATA").unwrap();

		let mut vfs = Vfs::new(res_dir.clone(), base.join("engine"), base.join("user"));
		let target_dir = VfsPath::parse("res://textures").unwrap();
		let (imported_vfs, id) = vfs.import_external_file(&ext_file, &target_dir).unwrap();
		assert_eq!(imported_vfs.to_uri(), "res://textures/dropped_tex.png");
		assert_eq!(vfs.path_for_id(id), Some(&imported_vfs));

		// Rename must preserve AssetId
		let moved_vfs = VfsPath::parse("res://textures/albedo.png").unwrap();
		vfs.rename(&imported_vfs, &moved_vfs).unwrap();
		assert_eq!(vfs.path_for_id(id), Some(&moved_vfs));
		assert_eq!(vfs.id_for_path(&moved_vfs), Some(id));
		assert!(vfs.resolve(&moved_vfs).is_file());

		let _ = fs::remove_dir_all(&base);
	}
}
