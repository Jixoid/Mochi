// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use mochi_ecs::Component;
use mochi_files::msprite::TileShape;
use mochi_files::mtilemap::{FLIP_X, FLIP_Y, TURN, TilemapFile, cell_of, tile_of};
use mochi_math::Vec3;

use super::{LoadedSpriteSheet, Sprite};


/// Shows a layer of tiles as the image of the [`Sprite`] of the entity. The sprite's `size` is that of one tile, and its
/// `pivot` a point of the whole map. The maps of a [`LitSprite`](super::LitSprite) come from the sprite sheet.
#[derive(Component, Clone, Debug, Default, PartialEq)]
#[component(category = "2D")]
pub struct Tilemap {
	#[reflect(asset = "tilemap")]
	pub map: String,
}

/// The runtime side of a [`Tilemap`], added by the asset manager.
#[derive(Clone, Debug)]
pub struct TilemapState {
	/// The [`Tilemap::map`] this was loaded for.
	path: String,
	/// `None` if it could not be loaded.
	loaded: Option<(TilemapFile, Arc<LoadedSpriteSheet>)>,
	/// No two states with different cells have the same one.
	version: u64,
}

/// The solid parts of a tilemap in its entity's space, on the XY plane.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TilemapShapes {
	/// Center and half of the size.
	pub boxes: Vec<([f32; 2], [f32; 2])>,
	/// Convex.
	pub polygons: Vec<Vec<[f32; 2]>>,
}

fn next_version() -> u64 {
	static NEXT: AtomicU64 = AtomicU64::new(1);
	NEXT.fetch_add(1, Ordering::Relaxed)
}

impl TilemapState {
	pub fn new(path: String, loaded: Option<(TilemapFile, Arc<LoadedSpriteSheet>)>) -> Self {
		Self { path, loaded, version: next_version() }
	}

	pub fn path(&self) -> &str {
		&self.path
	}

	/// Changes whenever a tile does.
	pub fn version(&self) -> u64 {
		self.version
	}

	pub fn sheet(&self) -> Option<&LoadedSpriteSheet> {
		Some(&self.loaded.as_ref()?.1)
	}

	pub(crate) fn map(&self) -> Option<(&TilemapFile, &LoadedSpriteSheet)> {
		self.loaded.as_ref().map(|(map, sheet)| (map, &**sheet))
	}

	/// How many columns and rows it has.
	pub fn size(&self) -> (u32, u32) {
		self.loaded.as_ref().map_or((0, 0), |(map, _)| (map.columns, map.rows))
	}

	fn index(&self, x: i32, y: i32) -> Option<usize> {
		let (columns, rows) = self.size();
		let (x, y) = (u32::try_from(x).ok()?, u32::try_from(y).ok()?);
		(x < columns && y < rows).then_some((y * columns + x) as usize)
	}

	/// The tile in column `x` of row `y`, counted from the top left.
	pub fn tile(&self, x: i32, y: i32) -> Option<u32> {
		tile_of(self.loaded.as_ref()?.0.cells[self.index(x, y)?])
	}

	/// Puts a tile there, or none. False if the map has no such cell or its sheet no such tile.
	pub fn set_tile(&mut self, x: i32, y: i32, tile: Option<u32>) -> bool {
		let Some(index) = self.index(x, y) else { return false };
		let Some((map, sheet)) = &mut self.loaded else { return false };
		if tile.is_some_and(|t| t >= sheet.tile_count()) {
			return false;
		}
		let cell = tile.map_or(0, cell_of);
		if map.cells[index] != cell {
			map.cells[index] = cell;
			self.version = next_version();
		}
		true
	}

	pub fn has_tag(&self, x: i32, y: i32, tag: &str) -> bool {
		let tile = self.tile(x, y);
		tile.and_then(|t| self.sheet()?.sheet().tiles.get(&t)).is_some_and(|t| t.tags.iter().any(|t| t == tag))
	}

	fn tile_size(&self, sprite: &Sprite) -> Option<[f32; 2]> {
		let [w, h] = self.sheet()?.sheet().grid.cell;
		Some(sprite.world_size(w as f32, h as f32))
	}

	/// The top left corner in the entity's space, and the size of a tile.
	fn layout(&self, sprite: &Sprite) -> Option<([f32; 2], [f32; 2])> {
		let [w, h] = self.tile_size(sprite)?;
		let (columns, rows) = self.size();
		Some(([-sprite.pivot[0] * w * columns as f32, (1.0 - sprite.pivot[1]) * h * rows as f32], [w, h]))
	}

	/// The column and row at a point of the entity's space, which may lie outside the map.
	pub fn cell_at(&self, sprite: &Sprite, point: Vec3<f32>) -> Option<(i32, i32)> {
		let ([left, top], [w, h]) = self.layout(sprite)?;
		Some((((point.x - left) / w).floor() as i32, ((top - point.y) / h).floor() as i32))
	}

	/// The middle of a cell in the entity's space.
	pub fn cell_center(&self, sprite: &Sprite, x: i32, y: i32) -> Option<Vec3<f32>> {
		let ([left, top], [w, h]) = self.layout(sprite)?;
		Some(Vec3::new(left + (x as f32 + 0.5) * w, top - (y as f32 + 0.5) * h, 0.0))
	}

	/// What is solid: the one-way tiles, or the others. Neighboring boxes are joined, so that nothing gets caught
	/// between two tiles.
	pub fn shapes(&self, sprite: &Sprite, one_way: bool) -> TilemapShapes {
		let (Some((map, sheet)), Some(([left, top], [w, h]))) = (self.map(), self.layout(sprite)) else {
			return TilemapShapes::default();
		};
		let cell_px = sheet.sheet().grid.cell;
		let to_local = |[x, y]: [f32; 2]| [left + x * w / cell_px[0] as f32, top - y * h / cell_px[1] as f32];
		let mut boxes: Vec<[u32; 4]> = Vec::new();
		let mut polygons = Vec::new();
		for (i, &cell) in map.cells.iter().enumerate() {
			let Some(tile) = tile_of(cell).and_then(|t| sheet.sheet().tiles.get(&t)).filter(|t| t.one_way == one_way) else {
				continue;
			};
			let corner = [i as u32 % map.columns * cell_px[0], i as u32 / map.columns * cell_px[1]];
			let place = |p: [f32; 2]| {
				let p = turned(p, cell, cell_px.map(|v| v as f32));
				[p[0] + corner[0] as f32, p[1] + corner[1] as f32]
			};
			match &tile.shape {
				TileShape::Empty => {}
				TileShape::Full => boxes.push([corner[0], corner[1], cell_px[0], cell_px[1]]),
				TileShape::Box([x, y, w, h]) => {
					let (a, b) = (place([*x as f32, *y as f32]), place([(x + w) as f32, (y + h) as f32]));
					boxes.push([a[0].min(b[0]), a[1].min(b[1]), (a[0] - b[0]).abs(), (a[1] - b[1]).abs()].map(|v| v as u32));
				}
				TileShape::Polygon(points) => polygons.push(points.iter().map(|p| to_local(place(*p))).collect()),
			}
		}
		join(&mut boxes, 0);
		join(&mut boxes, 1);
		let boxes = boxes.iter().map(|b| {
			let [x, y, bw, bh] = b.map(|v| v as f32);
			(to_local([x + bw * 0.5, y + bh * 0.5]), [bw * 0.5 * w / cell_px[0] as f32, bh * 0.5 * h / cell_px[1] as f32])
		});
		TilemapShapes { boxes: boxes.collect(), polygons }
	}
}

/// Where a pixel of a tile is after the cell flipped and turned it.
fn turned([mut x, mut y]: [f32; 2], cell: u32, [w, h]: [f32; 2]) -> [f32; 2] {
	if cell & FLIP_X != 0 {
		x = w - x;
	}
	if cell & FLIP_Y != 0 {
		y = h - y;
	}
	if cell & TURN != 0 { [h - y, x] } else { [x, y] }
}

/// Joins boxes (x, y, width, height) that share a whole side along `axis`.
fn join(boxes: &mut Vec<[u32; 4]>, axis: usize) {
	let other = 1 - axis;
	boxes.sort_unstable_by_key(|b| (b[other], b[other + 2], b[axis]));
	boxes.dedup_by(|next, last| {
		let touches = next[other] == last[other] && next[other + 2] == last[other + 2] && next[axis] == last[axis] + last[axis + 2];
		if touches {
			last[axis + 2] += next[axis + 2];
		}
		touches
	});
}


#[cfg(test)]
mod tests {
	use mochi_files::msprite::{SpriteGrid, SpriteSheet, SpriteTile};
	use mochi_files::mtilemap::TilemapSource;

	use super::*;

	fn state(rows: &[&str]) -> TilemapState {
		let tile = |shape, tags: &[&str]| SpriteTile { shape, one_way: false, tags: tags.iter().map(|t| t.to_string()).collect() };
		let sheet = SpriteSheet {
			texture: "a.png".into(),
			grid: SpriteGrid { cell: [8, 8], ..Default::default() },
			tiles: [
				(0, tile(TileShape::Full, &["grass"])),
				(1, tile(TileShape::Box([0, 6, 8, 2]), &[])),
				(3, SpriteTile { one_way: true, ..tile(TileShape::Full, &[]) }),
				(2, tile(TileShape::Polygon(vec![[0.0, 8.0], [8.0, 0.0], [8.0, 8.0]]), &[])),
			]
			.into(),
			..Default::default()
		};
		let map = TilemapSource { sheet: String::new(), rows: rows.iter().map(|r| r.to_string()).collect() }.parse().unwrap();
		TilemapState::new(String::new(), Some((map, Arc::new(LoadedSpriteSheet::new(sheet, 32, 8).unwrap()))))
	}

	fn sprite() -> Sprite {
		Sprite { size: [2.0, 0.0], pivot: [0.0, 0.0], ..Default::default() }
	}

	#[test]
	fn cells_are_counted_from_the_top_left() {
		let mut s = state(&[". 3 .", "0 0 0"]);
		assert_eq!((s.tile(1, 0), s.tile(0, 0), s.tile(3, 0), s.tile(-1, 1)), (Some(3), None, None, None));
		assert_eq!(s.cell_at(&sprite(), Vec3::new(2.5, 3.9, 0.0)), Some((1, 0)));
		assert_eq!(s.cell_at(&sprite(), Vec3::new(-0.1, 0.1, 0.0)), Some((-1, 1)));
		assert_eq!(s.cell_center(&sprite(), 1, 0), Some(Vec3::new(3.0, 3.0, 0.0)));
		assert!(s.has_tag(0, 1, "grass") && !s.has_tag(1, 0, "grass"));

		let version = s.version();
		assert!(s.set_tile(0, 0, Some(3)) && s.version() != version);
		assert!(s.set_tile(0, 0, None) && s.tile(0, 0).is_none());
		assert!(!s.set_tile(0, 0, Some(4)) && !s.set_tile(0, 2, Some(1)));
	}

	#[test]
	fn solid_tiles_are_joined() {
		let shapes = state(&["0 0 . 1 1", "0 0 . . ."]).shapes(&sprite(), false);
		assert_eq!(shapes.boxes, [([2.0, 2.0], [2.0, 2.0]), ([8.0, 2.25], [2.0, 0.25])]);
		assert!(shapes.polygons.is_empty());
		let map = state(&["3 3 0"]);
		assert_eq!([true, false].map(|one_way| map.shapes(&sprite(), one_way).boxes.len()), [1, 1]);
	}

	#[test]
	fn shapes_turn_with_their_tile() {
		assert_eq!(state(&["1r"]).shapes(&sprite(), false).boxes, [([0.25, 1.0], [0.25, 1.0])]);
		assert_eq!(state(&["1y"]).shapes(&sprite(), false).boxes, [([1.0, 1.75], [1.0, 0.25])]);
		assert_eq!(state(&["2"]).shapes(&sprite(), false).polygons, [[[0.0, 0.0], [2.0, 2.0], [2.0, 0.0]]]);
		assert_eq!(state(&["2x"]).shapes(&sprite(), false).polygons, [[[2.0, 0.0], [0.0, 2.0], [0.0, 0.0]]]);
	}
}
