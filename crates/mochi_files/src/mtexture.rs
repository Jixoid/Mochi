// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use serde::{Deserialize, Serialize};

use crate::MTEXTURE_MAGIC;
use crate::container::{AssetFileError, Blob, BlobSlice, Loaded};


pub(crate) const FORMAT_VERSION: u16 = 1;

/// Pixel layout of a cooked texture. 8-bit formats carry no color space: the loader picks sRGB or linear by how a
/// material uses the texture.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextureFormat {
	Rgba8,
	Rg8,
	R8,
	Bc5,
	Bc7,
	Astc4x4,
	Rgba16F,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct TextureMeta {
	pub width: u32,
	pub height: u32,
	pub format: TextureFormat,
	/// Start of each mip level inside `data`.
	pub mip_offsets: Vec<u64>,
	pub data: BlobSlice,
}

/// Cooks a `.mtexture`; `codec` records the block compression the cooker used.
pub fn write_texture(width: u32, height: u32, format: TextureFormat, mips: &[&[u8]], codec: u16) -> Vec<u8> {
	let mut blob = Blob::default();
	let (data, mip_offsets) = blob.push_parts(mips, 256);
	let meta = TextureMeta {
		width,
		height,
		format,
		mip_offsets,
		data,
	};
	blob.save(&MTEXTURE_MAGIC, FORMAT_VERSION, codec, &meta)
}

pub struct TextureFile<'a> {
	pub meta: TextureMeta,
	pub data: &'a [u8],
}

impl<'a> TextureFile<'a> {
	pub fn load(buffer: &'a [u8]) -> Result<Self, AssetFileError> {
		let loaded = Loaded::<TextureMeta>::load(buffer, &MTEXTURE_MAGIC, FORMAT_VERSION)?;
		loaded.check(loaded.meta.data)?;
		let data = loaded.blob(loaded.meta.data);
		Ok(Self { meta: loaded.meta, data })
	}

	pub fn mips(&self) -> Vec<&'a [u8]> {
		let offsets = &self.meta.mip_offsets;
		if offsets.is_empty() {
			return vec![self.data];
		}
		let len = self.data.len();
		(0..offsets.len())
			.filter_map(|i| {
				let start = (offsets[i] as usize).min(len);
				let end = offsets.get(i + 1).map_or(len, |&o| (o as usize).min(len));
				(start < end).then(|| &self.data[start..end])
			})
			.collect()
	}
}
