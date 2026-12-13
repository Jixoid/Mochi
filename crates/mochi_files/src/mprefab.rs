// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::mscene::{Component, EntityRecord};
use crate::{MAGIC, MPREFAB_MAGIC};


#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct MPrefabData {
	pub name: String,
	pub assets: Vec<String>,
	pub scripts: Vec<String>,
	pub entities: Vec<EntityRecord>,
}

const HEADER_SIZE: usize = 10 + 22 + 2 + 2 + 4; // 40 bytes
const FORMAT_VERSION: u16 = 1;


pub struct MPrefabWriter {
	data: MPrefabData,
	asset_map: HashMap<String, u32>,
	script_map: HashMap<String, u32>,
}

impl MPrefabWriter {
	pub fn new(name: impl Into<String>) -> Self {
		Self {
			data: MPrefabData {
				name: name.into(),
				assets: Vec::new(),
				scripts: Vec::new(),
				entities: Vec::new(),
			},
			asset_map: HashMap::new(),
			script_map: HashMap::new(),
		}
	}

	pub fn intern_asset(&mut self, path: impl Into<String>) -> u32 {
		let path = path.into();
		if let Some(&id) = self.asset_map.get(&path) {
			return id;
		}
		let id = self.data.assets.len() as u32;
		self.data.assets.push(path.clone());
		self.asset_map.insert(path, id);
		id
	}

	pub fn intern_script(&mut self, path: impl Into<String>) -> u32 {
		let path = path.into();
		if let Some(&id) = self.script_map.get(&path) {
			return id;
		}
		let id = self.data.scripts.len() as u32;
		self.data.scripts.push(path.clone());
		self.script_map.insert(path, id);
		id
	}

	pub fn add_entity(&mut self, entity: EntityRecord) -> u32 {
		let id = self.data.entities.len() as u32;
		self.data.entities.push(entity);
		id
	}

	pub fn save(self) -> Vec<u8> {
		let body = postcard::to_stdvec(&self.data).expect("Failed to serialize MPrefabData");
		let mut out = Vec::with_capacity(HEADER_SIZE + body.len());
		out.extend_from_slice(&MAGIC);
		out.extend_from_slice(&MPREFAB_MAGIC);
		out.extend_from_slice(&FORMAT_VERSION.to_le_bytes());
		out.extend_from_slice(&0u16.to_le_bytes());
		out.extend_from_slice(&(body.len() as u32).to_le_bytes());
		out.extend_from_slice(&body);
		out
	}
}


pub struct MPrefabReader {
	data: MPrefabData,
}

impl MPrefabReader {
	pub fn load(buffer: &[u8]) -> Result<Self, MPrefabError> {
		if buffer.len() < HEADER_SIZE {
			return Err(MPrefabError::CorruptedHeader);
		}
		if buffer[0..10] != MAGIC || buffer[10..32] != MPREFAB_MAGIC {
			return Err(MPrefabError::InvalidMagic);
		}

		let version = u16::from_le_bytes(buffer[32..34].try_into().unwrap());
		if version != FORMAT_VERSION {
			return Err(MPrefabError::UnsupportedVersion(version));
		}

		let body_len = u32::from_le_bytes(buffer[36..40].try_into().unwrap()) as usize;
		if buffer.len() < HEADER_SIZE + body_len {
			return Err(MPrefabError::OutOfBounds);
		}

		let data: MPrefabData =
			postcard::from_bytes(&buffer[HEADER_SIZE..HEADER_SIZE + body_len]).map_err(|_| MPrefabError::CorruptedData)?;

		let entity_count = data.entities.len() as u32;
		let asset_count = data.assets.len() as u32;
		let script_count = data.scripts.len() as u32;

		for (idx, entity) in data.entities.iter().enumerate() {
			if let Some(parent) = entity.parent
				&& (parent >= entity_count || parent == idx as u32)
			{
				return Err(MPrefabError::InvalidReference);
			}
			for comp in &entity.components {
				match *comp {
					Component::MeshRenderer {
						asset_id,
						material_override,
						..
					} if asset_id >= asset_count || material_override.is_some_and(|m| m >= asset_count) => {
						return Err(MPrefabError::InvalidReference);
					}
					Component::Script { script_id, .. } if script_id >= script_count => {
						return Err(MPrefabError::InvalidReference);
					}
					Component::Joint { target_entity, .. } if target_entity >= entity_count => {
						return Err(MPrefabError::InvalidReference);
					}
					_ => {}
				}
			}
		}

		Ok(Self { data })
	}

	pub fn data(&self) -> &MPrefabData {
		&self.data
	}
}


#[derive(Debug)]
pub enum MPrefabError {
	InvalidMagic,
	UnsupportedVersion(u16),
	CorruptedHeader,
	CorruptedData,
	OutOfBounds,
	InvalidReference,
}

impl std::fmt::Display for MPrefabError {
	fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		match self {
			Self::InvalidMagic => f.write_str("invalid mprefab magic"),
			Self::UnsupportedVersion(v) => write!(f, "unsupported mprefab version: {v}"),
			Self::CorruptedHeader => f.write_str("corrupted mprefab header"),
			Self::CorruptedData => f.write_str("corrupted mprefab data"),
			Self::OutOfBounds => f.write_str("mprefab data out of bounds"),
			Self::InvalidReference => f.write_str("mprefab contains out-of-range entity/asset/script index"),
		}
	}
}

impl std::error::Error for MPrefabError {}
