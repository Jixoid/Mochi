// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


//! Sprite sheets (`.msprite.ron` source, `.msprite` cooked): an image, its light maps and the clips that play in it.


use std::collections::{BTreeMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::MSPRITE_MAGIC;
use crate::container::{AssetFileError, Blob, Loaded};


const FORMAT_VERSION: u16 = 1;


#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct SpriteSheet {
	pub texture: String,
	/// The maps of a lit sprite, laid out like `texture`.
	pub normal_map: String,
	pub surface_map: String,
	pub emissive_map: String,
	pub grid: SpriteGrid,
	/// Parts of the image that do not follow the grid, in pixels from the top left: x, y, width, height.
	pub regions: BTreeMap<String, [u32; 4]>,
	pub clips: Vec<SpriteClip>,
}

/// Cells of one size, counted from 0 at the top left, row by row.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, Default, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct SpriteGrid {
	/// Width and height of a cell in pixels. Without it, clips name regions.
	pub cell: [u32; 2],
	/// Pixels left of the first column and above the first row.
	pub margin: [u32; 2],
	/// Pixels between cells.
	pub spacing: [u32; 2],
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct SpriteClip {
	pub name: String,
	/// Cells of the grid, in the order they are shown. One that is named twice stays twice as long.
	pub frames: Vec<u32>,
	/// Names of regions, instead of `frames`.
	pub regions: Vec<String>,
	/// Frames in a second.
	pub fps: f32,
	pub looping: bool,
	/// Named pixels, such as a hand, from the top left of the frame: one for each frame, or one for all of them.
	pub points: BTreeMap<String, Vec<[f32; 2]>>,
	/// Named moments: the frames of the clip, from 0, that scripts are told about.
	pub events: BTreeMap<String, Vec<u32>>,
}

impl Default for SpriteClip {
	fn default() -> Self {
		Self {
			name: String::new(),
			frames: Vec::new(),
			regions: Vec::new(),
			fps: 10.0,
			looping: true,
			points: BTreeMap::new(),
			events: BTreeMap::new(),
		}
	}
}

impl SpriteClip {
	/// How many frames it has.
	pub fn frame_count(&self) -> usize {
		self.frames.len().max(self.regions.len())
	}
}

impl SpriteSheet {
	/// The images it names.
	pub fn files(&self) -> Vec<&str> {
		[&self.texture, &self.normal_map, &self.surface_map, &self.emissive_map]
			.into_iter()
			.map(String::as_str)
			.filter(|f| !f.is_empty())
			.collect()
	}

	/// Checks what can be checked without the image.
	pub fn validate(&self) -> Result<(), String> {
		if self.texture.is_empty() {
			return Err("a sprite sheet needs a texture".into());
		}
		if let Some((name, _)) = self.regions.iter().find(|(_, r)| r[2] == 0 || r[3] == 0) {
			return Err(format!("region '{name}' is empty"));
		}
		let mut names = HashSet::new();
		for clip in &self.clips {
			let who = format!("clip '{}'", clip.name);
			if clip.name.is_empty() || !names.insert(clip.name.as_str()) {
				return Err(format!("{who} is unnamed or declared twice"));
			}
			if clip.frames.is_empty() == clip.regions.is_empty() {
				return Err(format!("{who} needs either frames or regions"));
			}
			if !clip.frames.is_empty() && self.grid.cell.contains(&0) {
				return Err(format!("{who} has frames, but the sheet has no grid"));
			}
			if let Some(region) = clip.regions.iter().find(|r| !self.regions.contains_key(*r)) {
				return Err(format!("{who} names unknown region '{region}'"));
			}
			if !(clip.fps > 0.0 && clip.fps.is_finite()) {
				return Err(format!("{who}: fps must be above 0"));
			}
			let count = clip.frame_count();
			if let Some((name, points)) = clip.points.iter().find(|(_, p)| p.len() != 1 && p.len() != count) {
				return Err(format!("{who}: point '{name}' has {} places for {count} frames", points.len()));
			}
			if let Some((name, _)) = clip.events.iter().find(|(_, at)| at.iter().any(|&f| f as usize >= count)) {
				return Err(format!("{who}: event '{name}' is on a frame that the clip does not have"));
			}
		}
		Ok(())
	}

	/// The parts of an image of `width` x `height` pixels that `clip` shows: x, y, width, height.
	pub fn clip_regions(&self, clip: &SpriteClip, width: u32, height: u32) -> Result<Vec<[f32; 4]>, String> {
		let SpriteGrid { cell, margin, spacing } = self.grid;
		let columns = (width + spacing[0]).saturating_sub(margin[0]) / (cell[0] + spacing[0]).max(1);
		let cells = clip.frames.iter().map(|&frame| {
			let (column, row) = (frame % columns.max(1), frame / columns.max(1));
			let at = |i: usize, n: u32| margin[i] + n * (cell[i] + spacing[i]);
			(format!("frame {frame}"), [at(0, column), at(1, row), cell[0], cell[1]])
		});
		let named = clip.regions.iter().filter_map(|name| Some((format!("region '{name}'"), *self.regions.get(name)?)));
		cells
			.chain(named)
			.map(|(what, [x, y, w, h])| {
				if x + w > width || y + h > height {
					return Err(format!("clip '{}': {what} is outside the image of {width} x {height} pixels", clip.name));
				}
				Ok([x, y, w, h].map(|v| v as f32))
			})
			.collect()
	}

	pub fn to_bytes(&self) -> Vec<u8> {
		Blob::default().save(&MSPRITE_MAGIC, FORMAT_VERSION, 0, self)
	}

	pub fn from_bytes(bytes: &[u8]) -> Result<Self, AssetFileError> {
		Ok(Loaded::<Self>::load(bytes, &MSPRITE_MAGIC, FORMAT_VERSION)?.meta)
	}
}


#[cfg(test)]
mod tests {
	use super::*;

	fn sheet() -> SpriteSheet {
		SpriteSheet {
			texture: "a.png".into(),
			grid: SpriteGrid { cell: [16, 8], margin: [2, 1], spacing: [1, 0] },
			regions: [("sword".to_string(), [40, 0, 10, 20])].into(),
			clips: vec![
				SpriteClip { name: "walk".into(), frames: vec![1, 3, 3], points: [("hand".to_string(), vec![[4.0, 5.0]])].into(), ..Default::default() },
				SpriteClip { name: "cut".into(), regions: vec!["sword".into()], events: [("hit".to_string(), vec![0])].into(), ..Default::default() },
			],
			..Default::default()
		}
	}

	#[test]
	fn frames_are_cells_of_the_grid_or_regions() {
		let s = sheet();
		s.validate().unwrap();
		let walk = s.clip_regions(&s.clips[0], 53, 20).unwrap();
		assert_eq!(walk, [[19.0, 1.0, 16.0, 8.0], [2.0, 9.0, 16.0, 8.0], [2.0, 9.0, 16.0, 8.0]]);
		assert_eq!(s.clip_regions(&s.clips[1], 53, 20).unwrap(), [[40.0, 0.0, 10.0, 20.0]]);
		assert!(s.clip_regions(&s.clips[0], 53, 16).unwrap_err().contains("frame 3"));
		assert_eq!(SpriteSheet::from_bytes(&s.to_bytes()).unwrap(), s);
	}

	#[test]
	fn mistakes_are_named() {
		let broken = |change: fn(&mut SpriteSheet)| {
			let mut s = sheet();
			change(&mut s);
			s.validate().unwrap_err()
		};
		assert!(broken(|s| s.texture.clear()).contains("texture"));
		assert!(broken(|s| s.grid = SpriteGrid::default()).contains("no grid"));
		assert!(broken(|s| s.clips[1].name = "walk".into()).contains("twice"));
		assert!(broken(|s| s.clips[1].regions[0] = "axe".into()).contains("'axe'"));
		assert!(broken(|s| s.clips[1].frames.push(0)).contains("either"));
		assert!(broken(|s| s.clips[0].fps = 0.0).contains("fps"));
		assert!(broken(|s| s.clips[0].points.get_mut("hand").unwrap().push([0.0; 2])).contains("'hand'"));
		assert!(broken(|s| s.clips[1].events.get_mut("hit").unwrap().push(1)).contains("'hit'"));
	}
}
