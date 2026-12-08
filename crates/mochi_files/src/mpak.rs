// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::{MAGIC, MRTPAK_MAGIC};


const FORMAT_VERSION: u16 = 1;


/// Mochi Package Writer
pub struct MPakWriter {
	files: BTreeMap<String, Vec<u8>>,
	huge_files: BTreeMap<String, Vec<u8>>,
}

impl MPakWriter {
	pub fn new() -> Self {
		Self {
			files: BTreeMap::new(),
			huge_files: BTreeMap::new(),
		}
	}


	pub fn push(&mut self, path: String, data: Vec<u8>) {
		self.huge_files.remove(&path);
		self.files.insert(path, data);
	}

	pub fn push_huge(&mut self, path: String, data: Vec<u8>) {
		self.files.remove(&path);
		self.huge_files.insert(path, data);
	}


	pub fn save(&self) -> Vec<u8> {
		const {
			assert!(MAGIC.len() + MRTPAK_MAGIC.len() == 32);
		};

		const HEADER_SIZE: usize = 64;

		// Offset'leri ve TOC'u önceden hesapla
		let mut toc = BTreeMap::new();
		let mut cursor = HEADER_SIZE;

		for (path, data) in &self.files {
			toc.insert(
				path.as_str(),
				TocEntry {
					offset: cursor as u64,
					size: data.len() as u64,
				},
			);
			cursor += align(data.len(), 16);
		}

		if !self.huge_files.is_empty() {
			cursor = align(cursor, 4096);
			for (path, data) in &self.huge_files {
				toc.insert(
					path.as_str(),
					TocEntry {
						offset: cursor as u64,
						size: data.len() as u64,
					},
				);
				cursor += align(data.len(), 4096);
			}
		}

		let toc_offset = cursor as u64;
		let toc_bytes = postcard::to_stdvec(&toc).unwrap();

		// Tam boyutlu tek bir Vec ayır
		let mut file = Vec::with_capacity(cursor + toc_bytes.len());

		// Header
		file.extend_from_slice(&MAGIC);
		file.extend_from_slice(&MRTPAK_MAGIC);
		file.extend_from_slice(&FORMAT_VERSION.to_le_bytes()); // version
		file.extend_from_slice(&0u16.to_le_bytes()); // _reserved1
		file.extend_from_slice(&0u32.to_le_bytes()); // _reserved2
		file.extend_from_slice(&toc_offset.to_le_bytes());
		file.resize(HEADER_SIZE, 0); // Kalan 16 byte reserved alan

		// Normal dosyalar (16-byte hizalı)
		for data in self.files.values() {
			file.extend_from_slice(data);
			let padded = align(file.len(), 16);
			file.resize(padded, 0);
		}

		// Büyük dosyalar (4096-byte hizalı)
		if !self.huge_files.is_empty() {
			file.resize(align(file.len(), 4096), 0);
			for data in self.huge_files.values() {
				file.extend_from_slice(data);
				let padded = align(file.len(), 4096);
				file.resize(padded, 0);
			}
		}

		// TOC
		file.extend_from_slice(&toc_bytes);
		file
	}
}

impl Default for MPakWriter {
	fn default() -> Self {
		Self::new()
	}
}


/// Mochi Package Reader
pub struct MPakReader<'a> {
	buffer: &'a [u8],
	toc: BTreeMap<&'a str, TocEntry>,
}

impl<'a> MPakReader<'a> {
	pub fn load(buffer: &'a [u8]) -> Result<Self, MpakError> {
		const HEADER_SIZE: usize = 64;

		if buffer.len() < HEADER_SIZE {
			return Err(MpakError::CorruptedHeader);
		}

		// Magic kontrolü (10B + 22B = 32B)
		if buffer[0..10] != MAGIC || buffer[10..32] != MRTPAK_MAGIC {
			return Err(MpakError::InvalidMagic);
		}

		// Versiyon kontrolü
		let version = u16::from_le_bytes([buffer[32], buffer[33]]);
		if version != FORMAT_VERSION {
			return Err(MpakError::UnsupportedVersion(version));
		}

		// TOC offset okuması ve sınır kontrolü
		let toc_offset_u64 = u64::from_le_bytes(buffer[40..48].try_into().map_err(|_| MpakError::CorruptedHeader)?);
		let toc_offset = usize::try_from(toc_offset_u64).map_err(|_| MpakError::OutOfBounds)?;

		if toc_offset < HEADER_SIZE || toc_offset > buffer.len() {
			return Err(MpakError::OutOfBounds);
		}

		// TOC çözümleme
		let toc: BTreeMap<&'a str, TocEntry> = postcard::from_bytes(&buffer[toc_offset..]).map_err(|_| MpakError::CorruptedToc)?;

		// Tüm kayıtların dosya veri bölgesi içinde kaldığını doğrula
		for entry in toc.values() {
			let end = entry.offset.checked_add(entry.size).ok_or(MpakError::OutOfBounds)?;

			if entry.offset < HEADER_SIZE as u64 || end > toc_offset_u64 {
				return Err(MpakError::OutOfBounds);
			}
		}

		Ok(Self { buffer, toc })
	}

	pub fn get(&self, path: &str) -> Option<&'a [u8]> {
		let entry = self.toc.get(path)?;
		let start = entry.offset as usize;
		let end = start + (entry.size as usize);
		Some(&self.buffer[start..end])
	}

	pub fn contains(&self, path: &str) -> bool {
		self.toc.contains_key(path)
	}

	pub fn entries(&self) -> impl Iterator<Item = (&'a str, &'a [u8])> + '_ {
		self.toc.iter().map(|(&path, entry)| {
			let start = entry.offset as usize;
			let end = start + (entry.size as usize);
			(path, &self.buffer[start..end])
		})
	}
}


#[derive(Serialize, Deserialize, Debug, Clone, Copy)]
struct TocEntry {
	pub offset: u64,
	pub size: u64,
}

#[derive(Debug)]
pub enum MpakError {
	InvalidMagic,
	UnsupportedVersion(u16),
	CorruptedHeader,
	CorruptedToc,
	OutOfBounds,
}

impl std::fmt::Display for MpakError {
	fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		match self {
			Self::InvalidMagic => f.write_str("invalid mpak magic"),
			Self::UnsupportedVersion(v) => write!(f, "unsupported mpak version: {v}"),
			Self::CorruptedHeader => f.write_str("corrupted mpak header"),
			Self::CorruptedToc => f.write_str("corrupted mpak table of contents"),
			Self::OutOfBounds => f.write_str("mpak entry out of bounds"),
		}
	}
}

impl std::error::Error for MpakError {}

const fn align(value: usize, align: usize) -> usize {
	debug_assert!(align.is_power_of_two());
	(value + align - 1) & !(align - 1)
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn roundtrip_and_dedup() {
		let mut writer = MPakWriter::new();
		writer.push("mochi.ron".into(), b"old".to_vec());
		writer.push("mochi.ron".into(), b"new".to_vec());
		writer.push_huge("meshes/box.glb".into(), vec![1, 2, 3, 4]);
		writer.push("meshes/box.glb".into(), b"override".to_vec());

		let bytes = writer.save();
		let reader = MPakReader::load(&bytes).unwrap();

		assert_eq!(reader.get("mochi.ron"), Some(b"new".as_slice()));
		assert_eq!(reader.get("meshes/box.glb"), Some(b"override".as_slice()));

		let collected: BTreeMap<&str, &[u8]> = reader.entries().collect();
		assert_eq!(collected.len(), 2);
	}
}
