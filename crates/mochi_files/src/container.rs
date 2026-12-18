// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::MAGIC;


/// Byte range of a cooked file's data region.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BlobSlice {
	pub offset: u64,
	pub size: u64,
}

#[derive(Debug)]
pub enum AssetFileError {
	InvalidMagic,
	UnsupportedVersion(u16),
	CorruptedHeader,
	CorruptedMeta,
	OutOfBounds,
}

impl std::fmt::Display for AssetFileError {
	fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		match self {
			Self::InvalidMagic => f.write_str("not a cooked file of the expected kind"),
			Self::UnsupportedVersion(v) => write!(f, "unsupported cooked file version: {v}"),
			Self::CorruptedHeader => f.write_str("corrupted header"),
			Self::CorruptedMeta => f.write_str("corrupted metadata"),
			Self::OutOfBounds => f.write_str("data slice out of bounds"),
		}
	}
}

impl std::error::Error for AssetFileError {}


const HEADER_SIZE: usize = 64;

/// Bytes of a cooked file needed by [`cooked_codec`].
pub const HEADER_PROBE_SIZE: usize = 36;

/// The texture codec a cooked texture or mesh was built with, or `None` for a foreign or outdated file.
pub fn cooked_codec(header: &[u8]) -> Option<u16> {
	let kinds = [
		(crate::MTEXTURE_MAGIC, crate::mtexture::FORMAT_VERSION),
		(crate::MMESH_MAGIC, crate::mmesh::FORMAT_VERSION),
	];
	(header.len() >= HEADER_PROBE_SIZE && header[0..10] == MAGIC)
		.then_some(())
		.and_then(|()| kinds.iter().find(|(magic, _)| header[10..32] == *magic))
		.filter(|(_, version)| u16::from_le_bytes([header[32], header[33]]) == *version)
		.map(|_| u16::from_le_bytes([header[34], header[35]]))
}


/// The data region of a cooked file, built before its metadata.
#[derive(Default)]
pub(crate) struct Blob {
	bytes: Vec<u8>,
}

impl Blob {
	pub(crate) fn push_bytes(&mut self, bytes: &[u8], alignment: usize) -> BlobSlice {
		let aligned = align(HEADER_SIZE + self.bytes.len(), alignment);
		self.bytes.resize(aligned - HEADER_SIZE, 0);
		self.bytes.extend_from_slice(bytes);
		BlobSlice {
			offset: aligned as u64,
			size: bytes.len() as u64,
		}
	}

	pub(crate) fn push_pod<T: Pod>(&mut self, items: &[T], alignment: usize) -> BlobSlice {
		// SAFETY: `Pod` types are `repr(C)` plain data without padding.
		let bytes = unsafe { std::slice::from_raw_parts(items.as_ptr() as *const u8, std::mem::size_of_val(items)) };
		self.push_bytes(bytes, alignment)
	}

	/// Appends consecutive parts aligned as one region; returns the region and each part's offset inside it.
	pub(crate) fn push_parts(&mut self, parts: &[&[u8]], alignment: usize) -> (BlobSlice, Vec<u64>) {
		let aligned = align(HEADER_SIZE + self.bytes.len(), alignment);
		self.bytes.resize(aligned - HEADER_SIZE, 0);
		let start = self.bytes.len();
		let mut offsets = Vec::with_capacity(parts.len());
		for part in parts {
			offsets.push((self.bytes.len() - start) as u64);
			self.bytes.extend_from_slice(part);
		}
		let slice = BlobSlice {
			offset: aligned as u64,
			size: (self.bytes.len() - start) as u64,
		};
		(slice, offsets)
	}

	pub(crate) fn save(&self, magic: &[u8; 22], version: u16, flags: u16, meta: &impl Serialize) -> Vec<u8> {
		let blob_len = align(self.bytes.len(), 16);
		let meta_offset = (HEADER_SIZE + blob_len) as u64;
		let meta_bytes = postcard::to_stdvec(meta).expect("cooked metadata serializes");

		let mut file = Vec::with_capacity(HEADER_SIZE + blob_len + meta_bytes.len());
		file.extend_from_slice(&MAGIC);
		file.extend_from_slice(magic);
		file.extend_from_slice(&version.to_le_bytes());
		file.extend_from_slice(&flags.to_le_bytes());
		file.extend_from_slice(&0u32.to_le_bytes());
		file.extend_from_slice(&meta_offset.to_le_bytes());
		file.resize(HEADER_SIZE, 0);
		file.extend_from_slice(&self.bytes);
		file.resize(HEADER_SIZE + blob_len, 0);
		file.extend_from_slice(&meta_bytes);
		file
	}
}

pub(crate) trait Pod: Copy {}


/// A loaded cooked file: its metadata and the checked slices of its data region.
pub(crate) struct Loaded<'a, M> {
	pub(crate) meta: M,
	buffer: &'a [u8],
	meta_offset: u64,
}

impl<'a, M: DeserializeOwned> Loaded<'a, M> {
	pub(crate) fn load(buffer: &'a [u8], magic: &[u8; 22], version: u16) -> Result<Self, AssetFileError> {
		if buffer.len() < HEADER_SIZE {
			return Err(AssetFileError::CorruptedHeader);
		}
		if buffer[0..10] != MAGIC || buffer[10..32] != *magic {
			return Err(AssetFileError::InvalidMagic);
		}
		let found = u16::from_le_bytes([buffer[32], buffer[33]]);
		if found != version {
			return Err(AssetFileError::UnsupportedVersion(found));
		}
		let meta_offset = u64::from_le_bytes(buffer[40..48].try_into().map_err(|_| AssetFileError::CorruptedHeader)?);
		let start = usize::try_from(meta_offset).map_err(|_| AssetFileError::OutOfBounds)?;
		if start < HEADER_SIZE || start > buffer.len() {
			return Err(AssetFileError::OutOfBounds);
		}
		let meta = postcard::from_bytes(&buffer[start..]).map_err(|_| AssetFileError::CorruptedMeta)?;
		Ok(Self {
			meta,
			buffer,
			meta_offset,
		})
	}
}

impl<'a, M> Loaded<'a, M> {
	pub(crate) fn check(&self, slice: BlobSlice) -> Result<(), AssetFileError> {
		if slice.size == 0 {
			return Ok(());
		}
		let end = slice.offset.checked_add(slice.size).ok_or(AssetFileError::OutOfBounds)?;
		if slice.offset < HEADER_SIZE as u64 || end > self.meta_offset {
			return Err(AssetFileError::OutOfBounds);
		}
		Ok(())
	}

	/// The bytes of a slice already passed through [`Self::check`].
	pub(crate) fn blob(&self, slice: BlobSlice) -> &'a [u8] {
		if slice.size == 0 {
			return &[];
		}
		&self.buffer[slice.offset as usize..(slice.offset + slice.size) as usize]
	}
}


const fn align(value: usize, align: usize) -> usize {
	debug_assert!(align.is_power_of_two());
	(value + align - 1) & !(align - 1)
}
