// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


//! Tilemaps (`.mtilemap.ron` source, `.mtilemap` cooked): one layer of tiles of a sprite sheet.


use serde::{Deserialize, Serialize};

use crate::MTILEMAP_MAGIC;
use crate::container::{AssetFileError, Blob, Loaded};


const FORMAT_VERSION: u16 = 1;

/// A cell is 0 if it is empty, and otherwise the number of its tile plus 1 with these flags. The image is flipped
/// first and turned after that.
pub const FLIP_X: u32 = 1 << 29;
pub const FLIP_Y: u32 = 1 << 30;
/// A quarter turn clockwise.
pub const TURN: u32 = 1 << 31;

const TILE_MASK: u32 = FLIP_X - 1;

/// The cell with this tile, neither flipped nor turned.
pub fn cell_of(tile: u32) -> u32 {
	(tile + 1) & TILE_MASK
}

/// The tile in a cell.
pub fn tile_of(cell: u32) -> Option<u32> {
	(cell & TILE_MASK).checked_sub(1)
}


/// The source: a row of text for each row of tiles, from the top, with a word for each cell: `.` if it is empty, or
/// the number of a tile of the sheet's grid, followed by `x` or `y` to flip it and `r` to turn it clockwise.
#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
#[serde(deny_unknown_fields)]
#[serde(rename = "Tilemap")]
pub struct TilemapSource {
	pub sheet: String,
	pub rows: Vec<String>,
}

impl TilemapSource {
	pub fn parse(&self) -> Result<TilemapFile, String> {
		let mut cells = Vec::new();
		let mut columns = 0;
		for (y, row) in self.rows.iter().enumerate() {
			let before = cells.len();
			for (x, word) in row.split_whitespace().enumerate() {
				cells.push(parse_cell(word).ok_or_else(|| format!("row {y}, column {x}: '{word}' is not a tile"))?);
			}
			let width = cells.len() - before;
			if y > 0 && width != columns {
				return Err(format!("row {y} has {width} cells, but the rows above have {columns}"));
			}
			columns = width;
		}
		if cells.is_empty() {
			return Err("it has no cells".into());
		}
		Ok(TilemapFile { sheet: self.sheet.clone(), columns: columns as u32, rows: self.rows.len() as u32, cells })
	}
}

fn parse_cell(word: &str) -> Option<u32> {
	if word == "." {
		return Some(0);
	}
	let digits = word.find(|c: char| !c.is_ascii_digit()).unwrap_or(word.len());
	let tile: u32 = word[..digits].parse().ok().filter(|t| *t < TILE_MASK)?;
	word[digits..].chars().try_fold(cell_of(tile), |cell, c| {
		let flag = match c {
			'x' => FLIP_X,
			'y' => FLIP_Y,
			'r' => TURN,
			_ => return None,
		};
		(cell & flag == 0).then_some(cell | flag)
	})
}


#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
pub struct TilemapFile {
	pub sheet: String,
	pub columns: u32,
	pub rows: u32,
	/// Row by row from the top left.
	pub cells: Vec<u32>,
}

impl TilemapFile {
	/// Checks the cells against the sheet's grid of `tiles` tiles, which are square or not.
	pub fn check_tiles(&self, tiles: u32, square: bool) -> Result<(), String> {
		for (i, &cell) in self.cells.iter().enumerate() {
			let at = || format!("row {}, column {}", i as u32 / self.columns, i as u32 % self.columns);
			if let Some(tile) = tile_of(cell).filter(|t| *t >= tiles) {
				return Err(format!("{}: the sheet has no tile {tile}, only {tiles} tiles", at()));
			}
			if cell & TURN != 0 && !square {
				return Err(format!("{}: only square tiles can be turned", at()));
			}
		}
		Ok(())
	}

	pub fn to_bytes(&self) -> Vec<u8> {
		Blob::default().save(&MTILEMAP_MAGIC, FORMAT_VERSION, 0, self)
	}

	pub fn from_bytes(bytes: &[u8]) -> Result<Self, AssetFileError> {
		let file = Loaded::<Self>::load(bytes, &MTILEMAP_MAGIC, FORMAT_VERSION)?.meta;
		if file.cells.is_empty() || file.cells.len() as u64 != u64::from(file.columns) * u64::from(file.rows) {
			return Err(AssetFileError::CorruptedMeta);
		}
		Ok(file)
	}
}


#[cfg(test)]
mod tests {
	use super::*;

	fn parse(rows: &[&str]) -> Result<TilemapFile, String> {
		TilemapSource { sheet: "a.msprite.ron".into(), rows: rows.iter().map(|r| r.to_string()).collect() }.parse()
	}

	#[test]
	fn rows_of_words_become_cells() {
		let map = parse(&[". 0 12", "3x 3yr  0"]).unwrap();
		assert_eq!((map.columns, map.rows), (3, 2));
		assert_eq!(map.cells, [0, 1, 13, 4 | FLIP_X, 4 | FLIP_Y | TURN, 1]);
		assert_eq!((tile_of(map.cells[4]), tile_of(0)), (Some(3), None));
		assert_eq!(TilemapFile::from_bytes(&map.to_bytes()).unwrap(), map);
	}

	#[test]
	fn mistakes_name_the_cell() {
		assert!(parse(&["0 1", "0"]).unwrap_err().contains("row 1"));
		assert!(parse(&["0 1z"]).unwrap_err().contains("'1z'"));
		assert!(parse(&["0xx"]).is_err());
		assert!(parse(&[]).is_err());
		let map = parse(&["0 1", ". 5r"]).unwrap();
		assert!(map.check_tiles(5, true).unwrap_err().contains("row 1, column 1"));
		assert!(map.check_tiles(6, false).unwrap_err().contains("square"));
		map.check_tiles(6, true).unwrap();
	}
}
