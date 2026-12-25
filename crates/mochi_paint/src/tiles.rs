// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use mochi_files::msprite::SpriteGrid;
use mochi_files::mtilemap::{FLIP_X, FLIP_Y, TURN, TilemapFile, TilemapSource, tile_of};

use crate::{Area, Grid, Pixels, Turn};


/// The sheet and the cells of a `.mtilemap.ron` text.
pub fn load_map(text: &str) -> Result<(String, Grid<u32>), String> {
	let source: TilemapSource = ron::from_str(text).map_err(|e| e.to_string())?;
	let TilemapFile { sheet, columns, rows, cells } = source.parse()?;
	Ok((sheet, Grid::from_cells(columns, rows, cells).ok_or("broken map")?))
}

/// The `.mtilemap.ron` text of a map, its columns in line.
pub fn map_text(sheet: &str, cells: &Grid<u32>) -> String {
	let words: Vec<String> = cells.cells().iter().map(|c| word(*c)).collect();
	let width = words.iter().map(String::len).max().unwrap_or(1) + 1;
	let mut out = format!("Tilemap(\n\tsheet: {sheet:?},\n\trows: [\n");
	for row in words.chunks(cells.width().max(1) as usize) {
		let line: String = row.iter().map(|w| format!("{w:<width$}")).collect();
		out += &format!("\t\t\"{}\",\n", line.trim_end());
	}
	out + "\t],\n)\n"
}

fn word(cell: u32) -> String {
	let Some(tile) = tile_of(cell) else { return ".".to_string() };
	let flag = |bit: u32, c: &'static str| if cell & bit != 0 { c } else { "" };
	format!("{tile}{}{}{}", flag(FLIP_X, "x"), flag(FLIP_Y, "y"), flag(TURN, "r"))
}

/// The same tile, seen in a mirror.
pub fn flip_cell(cell: u32, vertical: bool) -> u32 {
	if tile_of(cell).is_none() {
		return cell;
	}
	// The turn comes after the flips: flipping what is turned is flipping the other way before.
	let turned = cell & TURN != 0;
	cell ^ if vertical != turned { FLIP_Y } else { FLIP_X }
}

/// The same tile, a quarter further clockwise.
pub fn turn_cell(cell: u32) -> u32 {
	if tile_of(cell).is_none() {
		return cell;
	}
	if cell & TURN == 0 { cell | TURN } else { (cell & !TURN) ^ FLIP_X ^ FLIP_Y }
}

/// Mirrors a stamp of tiles: their places and the tiles themselves.
pub fn flip_cells(cells: &Grid<u32>, vertical: bool) -> Grid<u32> {
	let mut out = cells.turned(if vertical { Turn::FlipY } else { Turn::FlipX });
	out.cells_mut().iter_mut().for_each(|c| *c = flip_cell(*c, vertical));
	out
}

pub fn turn_cells(cells: &Grid<u32>) -> Grid<u32> {
	let mut out = cells.turned(Turn::Clockwise);
	out.cells_mut().iter_mut().for_each(|c| *c = turn_cell(*c));
	out
}


/// The picture of a map: `sheet` is cut into `grid`. Only cells that differ from `old` are drawn again, on its picture.
pub fn compose(cells: &Grid<u32>, sheet: &Pixels, grid: &SpriteGrid, old: Option<(&Grid<u32>, Pixels)>) -> Pixels {
	let [w, h] = grid.cell;
	let columns = grid.count(sheet.width(), sheet.height())[0].max(1);
	let (width, height) = (cells.width() * w, cells.height() * h);
	let old = old.filter(|(c, p)| (c.width(), c.height()) == (cells.width(), cells.height()) && (p.width(), p.height()) == (width, height));
	let (before, mut out) = old.map_or_else(|| (None, Pixels::new(width, height)), |(c, p)| (Some(c), p));
	for (i, &cell) in cells.cells().iter().enumerate() {
		if before.is_some_and(|b| b.cells()[i] == cell) {
			continue;
		}
		let (x, y) = (i as u32 % cells.width(), i as u32 / cells.width());
		let min = [(x * w) as i32, (y * h) as i32];
		let area = Area { min, max: [min[0] + w as i32 - 1, min[1] + h as i32 - 1] };
		let from = tile_of(cell).map(|tile| {
			let at = [tile % columns, tile / columns];
			[0, 1].map(|a| (grid.margin[a] + at[a] * (grid.cell[a] + grid.spacing[a])) as i32)
		});
		out.each(area, |[px, py], pixel| {
			let (mut u, mut v) = (px - min[0], py - min[1]);
			if cell & TURN != 0 {
				(u, v) = (v, h as i32 - 1 - u);
			}
			if cell & FLIP_X != 0 {
				u = w as i32 - 1 - u;
			}
			if cell & FLIP_Y != 0 {
				v = h as i32 - 1 - v;
			}
			*pixel = from.and_then(|[x, y]| sheet.get([x + u, y + v])).unwrap_or_default();
		});
	}
	out
}


#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn a_map_is_read_back_as_written() {
		let text = "Tilemap(sheet: \"a.msprite.ron\", rows: [\". 0 12\", \"3x 3yr 0\"])";
		let (sheet, cells) = load_map(text).unwrap();
		let written = map_text(&sheet, &cells);
		assert!(written.contains("\"3x  3yr 0\""), "{written}");
		assert_eq!(load_map(&written).unwrap(), (sheet, cells));
	}

	/// Where the top left corner of the tile goes, as the engine draws it: flips first, then the turn.
	fn drawn(cell: u32) -> [[i32; 2]; 2] {
		[[-1, -1], [1, -1]].map(|[mut x, mut y]| {
			if cell & FLIP_X != 0 {
				x = -x;
			}
			if cell & FLIP_Y != 0 {
				y = -y;
			}
			if cell & TURN != 0 { [-y, x] } else { [x, y] }
		})
	}

	#[test]
	fn a_map_is_drawn_with_its_flips() {
		let mut sheet = Pixels::new(4, 2);
		sheet.set([2, 0], [9, 0, 0, 255]);
		let grid = SpriteGrid { cell: [2, 2], ..Default::default() };
		let corner = |cell: u32| {
			let picture = compose(&Grid::from_cells(1, 1, vec![cell]).unwrap(), &sheet, &grid, None);
			picture.cells().iter().position(|p| p[0] == 9)
		};
		assert_eq!(corner(2), Some(0));
		assert_eq!(corner(flip_cell(2, false)), Some(1));
		assert_eq!(corner(turn_cell(2)), Some(1));
		assert_eq!(corner(turn_cell(turn_cell(2))), Some(3));
		assert_eq!(corner(1), None);
		let (old, new) = (Grid::from_cells(2, 1, vec![2, 2]).unwrap(), Grid::from_cells(2, 1, vec![2, 0]).unwrap());
		let picture = compose(&old, &sheet, &grid, None);
		assert_eq!(compose(&new, &sheet, &grid, Some((&old, picture))), compose(&new, &sheet, &grid, None));
	}

	#[test]
	fn flips_and_turns_add_up() {
		for flags in 0..8u32 {
			let cell = 5 | flags << 29;
			assert_eq!(drawn(turn_cell(cell)), drawn(cell).map(|[x, y]| [-y, x]));
			assert_eq!(drawn(flip_cell(cell, false)), drawn(cell).map(|[x, y]| [-x, y]));
			assert_eq!(drawn(flip_cell(cell, true)), drawn(cell).map(|[x, y]| [x, -y]));
		}
		assert_eq!((turn_cell(0), flip_cell(0, true)), (0, 0));
	}
}
