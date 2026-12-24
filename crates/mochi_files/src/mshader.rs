// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use serde::{Deserialize, Serialize};

use crate::MSHADER_MAGIC;
use crate::container::{AssetFileError, Blob, BlobSlice, Loaded};


const FORMAT_VERSION: u16 = 2;

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ShaderStage {
	Vertex,
	#[default]
	Fragment,
	Compute,
}

impl ShaderStage {
	/// The stage named by a shader source's second extension (`blur.frag.qw`).
	pub fn of_path(path: &str) -> Option<Self> {
		let stem = path.strip_suffix(".qw")?;
		match stem.rsplit_once('.')?.1 {
			"vert" => Some(Self::Vertex),
			"frag" => Some(Self::Fragment),
			"comp" => Some(Self::Compute),
			_ => None,
		}
	}
}

#[derive(Serialize, Deserialize, Debug, Clone)]
struct ShaderMeta {
	stage: ShaderStage,
	entry: String,
	sources: u64,
	spirv: BlobSlice,
	dxil: BlobSlice,
}

/// Cooks a `.mshader`; `dxil` may be empty when no DXIL compiler was available. `sources` is a hash of the code.
pub fn write_shader(stage: ShaderStage, entry: &str, sources: u64, spirv: &[u8], dxil: &[u8]) -> Vec<u8> {
	let mut blob = Blob::default();
	let meta = ShaderMeta {
		stage,
		entry: entry.to_string(),
		sources,
		spirv: blob.push_bytes(spirv, 4),
		dxil: blob.push_bytes(dxil, 4),
	};
	blob.save(&MSHADER_MAGIC, FORMAT_VERSION, 0, &meta)
}

pub struct ShaderFile<'a> {
	pub stage: ShaderStage,
	pub entry: String,
	/// A hash of the code it was compiled from, modules included.
	pub sources: u64,
	pub spirv: &'a [u8],
	pub dxil: &'a [u8],
}

impl<'a> ShaderFile<'a> {
	pub fn load(buffer: &'a [u8]) -> Result<Self, AssetFileError> {
		let loaded = Loaded::<ShaderMeta>::load(buffer, &MSHADER_MAGIC, FORMAT_VERSION)?;
		loaded.check(loaded.meta.spirv)?;
		loaded.check(loaded.meta.dxil)?;
		Ok(Self {
			stage: loaded.meta.stage,
			sources: loaded.meta.sources,
			spirv: loaded.blob(loaded.meta.spirv),
			dxil: loaded.blob(loaded.meta.dxil),
			entry: loaded.meta.entry,
		})
	}
}
