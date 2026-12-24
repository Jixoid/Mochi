// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::MSHADER_MAGIC;
use crate::container::{AssetFileError, Blob, BlobSlice, Loaded};


const FORMAT_VERSION: u16 = 3;

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShaderStage {
	Vertex,
	Fragment,
	Compute,
}

impl ShaderStage {
	/// The QW attribute of the stage's entry points.
	pub fn name(self) -> &'static str {
		match self {
			Self::Vertex => "vertex",
			Self::Fragment => "fragment",
			Self::Compute => "compute",
		}
	}
}

/// A function of a shader that a pipeline can start.
#[derive(Clone, Debug, PartialEq)]
pub struct EntryPoint {
	pub name: String,
	pub stage: ShaderStage,
	/// SPIR-V holds every entry point of the file in one module; DXIL has a container for each.
	pub code: Arc<Vec<u8>>,
}

/// The entry points of a compiled shader file, for one bytecode format.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ShaderCode {
	entries: Vec<EntryPoint>,
}

impl ShaderCode {
	pub fn new(entries: Vec<EntryPoint>) -> Self {
		Self { entries }
	}

	/// The entry points that a SPIR-V module declares.
	pub fn from_spirv(module: Vec<u8>) -> Result<Self, String> {
		const MAGIC: u32 = 0x0723_0203;
		const HEADER_WORDS: usize = 5;
		const OP_ENTRY_POINT: u32 = 15;
		let words: Vec<u32> = module.as_chunks::<4>().0.iter().map(|b| u32::from_le_bytes(*b)).collect();
		if !module.len().is_multiple_of(4) || words.len() < HEADER_WORDS || words[0] != MAGIC {
			return Err(format!("not a SPIR-V module ({} bytes)", module.len()));
		}
		let code = Arc::new(module);
		let mut entries = Vec::new();
		let mut at = HEADER_WORDS;
		while at < words.len() {
			let (length, op) = ((words[at] >> 16) as usize, words[at] & 0xFFFF);
			let Some(instruction) = words.get(at..at + length).filter(|w| !w.is_empty()) else {
				return Err("the SPIR-V module is cut off".to_string());
			};
			if op == OP_ENTRY_POINT && length > 3 {
				let stage = match instruction[1] {
					0 => ShaderStage::Vertex,
					4 => ShaderStage::Fragment,
					5 => ShaderStage::Compute,
					other => return Err(format!("the engine has no use for SPIR-V execution model {other}")),
				};
				let name = instruction[3..].iter().flat_map(|w| w.to_le_bytes()).take_while(|b| *b != 0).collect();
				let name = String::from_utf8(name).map_err(|_| "an entry point's name is not UTF-8".to_string())?;
				entries.push(EntryPoint { name, stage, code: Arc::clone(&code) });
			}
			at += length;
		}
		Ok(Self { entries })
	}

	/// One DXIL container for each entry point, by name.
	pub fn from_dxil(containers: Vec<(String, Vec<u8>)>) -> Result<Self, String> {
		let entries = containers.into_iter().map(|(name, container)| {
			let stage = dxil_stage(&container).ok_or_else(|| format!("'{name}' is not a DXIL shader of a stage the engine knows"))?;
			Ok(EntryPoint { name, stage, code: Arc::new(container) })
		});
		Ok(Self { entries: entries.collect::<Result<_, String>>()? })
	}

	pub fn is_empty(&self) -> bool {
		self.entries.is_empty()
	}

	pub fn entries(&self) -> &[EntryPoint] {
		&self.entries
	}

	pub fn get(&self, name: &str) -> Option<&EntryPoint> {
		self.entries.iter().find(|e| e.name == name)
	}

	/// The entry point to use for `stage`, or `None` when the file has none. `names` is what a reference writes after
	/// the `#` (`shaders/cloth.qw#wave,paint`). A stage with several entry points needs its name there, unless the
	/// reference names only other stages: then the file has none for it.
	pub fn select(&self, stage: ShaderStage, names: Option<&str>) -> Result<Option<&EntryPoint>, String> {
		let names: Vec<&str> = names.unwrap_or_default().split(',').map(str::trim).filter(|n| !n.is_empty()).collect();
		if let Some(unknown) = names.iter().find(|n| self.get(n).is_none()) {
			return Err(format!("no entry point '{unknown}'; the file has {}", self.describe()));
		}
		let of_stage: Vec<&EntryPoint> = self.entries.iter().filter(|e| e.stage == stage).collect();
		let named: Vec<&EntryPoint> = of_stage.iter().copied().filter(|e| names.contains(&e.name.as_str())).collect();
		match (named.as_slice(), of_stage.as_slice()) {
			([entry], _) | ([], [entry]) => Ok(Some(entry)),
			([], []) => Ok(None),
			([], _) if !names.is_empty() => Ok(None),
			_ => Err(format!("which {} entry point? Name one after a `#`; the file has {}", stage.name(), self.describe())),
		}
	}

	fn describe(&self) -> String {
		let entries: Vec<String> = self.entries.iter().map(|e| format!("'{}' ({})", e.name, e.stage.name())).collect();
		if entries.is_empty() { "no entry points".to_string() } else { entries.join(", ") }
	}
}

/// The stage in the program header of a DXIL container.
fn dxil_stage(container: &[u8]) -> Option<ShaderStage> {
	let u32_at = |at: usize| Some(u32::from_le_bytes(container.get(at..at + 4)?.try_into().ok()?));
	if container.get(..4)? != b"DXBC" {
		return None;
	}
	let parts = (0..u32_at(28)? as usize).map_while(|i| u32_at(32 + i * 4)).map(|at| at as usize);
	let program = parts.into_iter().find(|&at| container.get(at..at + 4) == Some(b"DXIL"))?;
	match u32_at(program + 8)? >> 16 {
		0 => Some(ShaderStage::Fragment),
		1 => Some(ShaderStage::Vertex),
		5 => Some(ShaderStage::Compute),
		_ => None,
	}
}

#[derive(Serialize, Deserialize, Debug, Clone)]
struct EntryMeta {
	name: String,
	stage: ShaderStage,
	code: BlobSlice,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
struct ShaderMeta {
	sources: u64,
	spirv: Vec<EntryMeta>,
	dxil: Vec<EntryMeta>,
}

/// A compiled shader file (`.mshader`). `dxil` is empty when no DXIL compiler was available.
#[derive(Clone, Debug, Default)]
pub struct ShaderFile {
	/// A hash of the code it was compiled from, modules included.
	pub sources: u64,
	pub spirv: ShaderCode,
	pub dxil: ShaderCode,
}

impl ShaderFile {
	pub fn to_bytes(&self) -> Vec<u8> {
		let mut blob = Blob::default();
		let mut write = |code: &ShaderCode| {
			let mut written: Vec<(&Arc<Vec<u8>>, BlobSlice)> = Vec::new();
			let entries = code.entries.iter().map(|e| {
				let code = match written.iter().find(|(c, _)| Arc::ptr_eq(c, &e.code)) {
					Some((_, slice)) => *slice,
					None => {
						let slice = blob.push_bytes(&e.code, 4);
						written.push((&e.code, slice));
						slice
					}
				};
				EntryMeta { name: e.name.clone(), stage: e.stage, code }
			});
			entries.collect::<Vec<_>>()
		};
		let meta = ShaderMeta { sources: self.sources, spirv: write(&self.spirv), dxil: write(&self.dxil) };
		blob.save(&MSHADER_MAGIC, FORMAT_VERSION, 0, &meta)
	}

	pub fn load(buffer: &[u8]) -> Result<Self, AssetFileError> {
		let loaded = Loaded::<ShaderMeta>::load(buffer, &MSHADER_MAGIC, FORMAT_VERSION)?;
		let read = |entries: &[EntryMeta]| -> Result<ShaderCode, AssetFileError> {
			let mut out: Vec<EntryPoint> = Vec::new();
			for (i, e) in entries.iter().enumerate() {
				loaded.check(e.code)?;
				let shared = entries[..i].iter().position(|before| before.code == e.code);
				let code = shared.map_or_else(|| Arc::new(loaded.blob(e.code).to_vec()), |before| Arc::clone(&out[before].code));
				out.push(EntryPoint { name: e.name.clone(), stage: e.stage, code });
			}
			Ok(ShaderCode { entries: out })
		};
		Ok(Self { sources: loaded.meta.sources, spirv: read(&loaded.meta.spirv)?, dxil: read(&loaded.meta.dxil)? })
	}
}


#[cfg(test)]
mod tests {
	use super::*;

	fn code(entries: &[(&str, ShaderStage)]) -> ShaderCode {
		let module = Arc::new(vec![1, 2, 3, 4]);
		ShaderCode::new(entries.iter().map(|(n, stage)| EntryPoint { name: n.to_string(), stage: *stage, code: Arc::clone(&module) }).collect())
	}

	#[test]
	fn a_stage_is_found_by_attribute_and_name() {
		use ShaderStage::{Compute, Fragment, Vertex};
		let shader = code(&[("wave", Vertex), ("paint", Fragment), ("paint_red", Fragment)]);
		let pick = |stage, names| shader.select(stage, names).map(|e| e.map(|e| e.name.clone()));
		assert_eq!(pick(Vertex, None), Ok(Some("wave".into())));
		assert_eq!(pick(Vertex, Some("paint")), Ok(Some("wave".into())));
		assert_eq!(pick(Fragment, Some("paint_red")), Ok(Some("paint_red".into())));
		assert_eq!(pick(Fragment, Some("wave, paint")), Ok(Some("paint".into())));
		assert_eq!(pick(Compute, None), Ok(None));
		assert_eq!(pick(Fragment, Some("wave")), Ok(None));
		assert!(pick(Fragment, None).unwrap_err().contains("'paint' (fragment), 'paint_red' (fragment)"));
		assert!(pick(Fragment, Some("blue")).unwrap_err().contains("no entry point 'blue'"));
	}

	#[test]
	fn a_file_keeps_its_entry_points_and_shares_a_module() {
		let file = ShaderFile { sources: 7, spirv: code(&[("a", ShaderStage::Vertex), ("b", ShaderStage::Fragment)]), dxil: ShaderCode::default() };
		let read = ShaderFile::load(&file.to_bytes()).unwrap();
		assert_eq!((read.sources, &read.spirv, read.dxil.is_empty()), (7, &file.spirv, true));
		let entries = read.spirv.entries();
		assert!(Arc::ptr_eq(&entries[0].code, &entries[1].code));
	}
}
