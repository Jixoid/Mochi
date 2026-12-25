// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


/// Cells in rows from the top left.
#[derive(Clone, Debug, PartialEq)]
pub struct Grid<T> {
	width: u32,
	height: u32,
	cells: Vec<T>,
}

/// A part of a grid; both corners belong to it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Area {
	pub min: [i32; 2],
	pub max: [i32; 2],
}

impl Area {
	/// Between two corners in any order.
	pub fn new(a: [i32; 2], b: [i32; 2]) -> Self {
		Self { min: [a[0].min(b[0]), a[1].min(b[1])], max: [a[0].max(b[0]), a[1].max(b[1])] }
	}

	pub fn size(&self) -> [u32; 2] {
		[(self.max[0] - self.min[0] + 1) as u32, (self.max[1] - self.min[1] + 1) as u32]
	}

	pub fn contains(&self, [x, y]: [i32; 2]) -> bool {
		(self.min[0]..=self.max[0]).contains(&x) && (self.min[1]..=self.max[1]).contains(&y)
	}
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Turn {
	FlipX,
	FlipY,
	Clockwise,
}

impl<T: Copy + PartialEq + Default> Grid<T> {
	pub fn new(width: u32, height: u32) -> Self {
		Self { width, height, cells: vec![T::default(); width as usize * height as usize] }
	}

	/// `None` if there are not `width` x `height` cells.
	pub fn from_cells(width: u32, height: u32, cells: Vec<T>) -> Option<Self> {
		(cells.len() == width as usize * height as usize).then_some(Self { width, height, cells })
	}

	pub fn width(&self) -> u32 {
		self.width
	}

	pub fn height(&self) -> u32 {
		self.height
	}

	pub fn cells(&self) -> &[T] {
		&self.cells
	}

	pub fn cells_mut(&mut self) -> &mut [T] {
		&mut self.cells
	}

	pub fn all(&self) -> Area {
		Area { min: [0, 0], max: [self.width as i32 - 1, self.height as i32 - 1] }
	}

	fn index(&self, [x, y]: [i32; 2]) -> Option<usize> {
		self.all().contains([x, y]).then(|| y as usize * self.width as usize + x as usize)
	}

	pub fn get(&self, at: [i32; 2]) -> Option<T> {
		self.index(at).map(|i| self.cells[i])
	}

	/// Does nothing outside of the grid.
	pub fn set(&mut self, at: [i32; 2], value: T) {
		if let Some(i) = self.index(at) {
			self.cells[i] = value;
		}
	}

	/// A square of `size` cells around `at`.
	pub fn dot(&mut self, at: [i32; 2], size: u32, value: T) {
		let from = [at[0] - (size as i32 - 1) / 2, at[1] - (size as i32 - 1) / 2];
		for y in 0..size as i32 {
			for x in 0..size as i32 {
				self.set([from[0] + x, from[1] + y], value);
			}
		}
	}

	/// A line of dots.
	pub fn line(&mut self, a: [i32; 2], b: [i32; 2], size: u32, value: T) {
		for at in line(a, b) {
			self.dot(at, size, value);
		}
	}

	pub fn rect(&mut self, area: Area, filled: bool, value: T) {
		self.each(area, |[x, y], cell| {
			if filled || x == area.min[0] || x == area.max[0] || y == area.min[1] || y == area.max[1] {
				*cell = value;
			}
		});
	}

	/// The ellipse that just fits into `area`.
	pub fn ellipse(&mut self, area: Area, filled: bool, value: T) {
		let [w, h] = area.size().map(|s| s as f32);
		let inside = |x: i32, y: i32| {
			let (dx, dy) = (((x - area.min[0]) as f32 + 0.5) / w * 2.0 - 1.0, ((y - area.min[1]) as f32 + 0.5) / h * 2.0 - 1.0);
			dx * dx + dy * dy <= 1.0
		};
		self.each(area, |[x, y], cell| {
			let edge = || !(inside(x - 1, y) && inside(x + 1, y) && inside(x, y - 1) && inside(x, y + 1));
			if inside(x, y) && (filled || edge()) {
				*cell = value;
			}
		});
	}

	/// Fills the connected cells that are like the one at `at`; with `everywhere`, all cells like it.
	pub fn fill(&mut self, at: [i32; 2], everywhere: bool, value: T) {
		let Some(old) = self.get(at).filter(|old| *old != value) else { return };
		if everywhere {
			self.cells.iter_mut().filter(|c| **c == old).for_each(|c| *c = value);
			return;
		}
		let mut open = vec![at];
		while let Some([x, y]) = open.pop() {
			if self.get([x, y]) == Some(old) {
				self.set([x, y], value);
				open.extend([[x + 1, y], [x - 1, y], [x, y + 1], [x, y - 1]]);
			}
		}
	}

	/// Calls `f` for the cells of `area` that exist.
	pub fn each(&mut self, area: Area, mut f: impl FnMut([i32; 2], &mut T)) {
		for y in area.min[1].max(0)..=area.max[1].min(self.height as i32 - 1) {
			for x in area.min[0].max(0)..=area.max[0].min(self.width as i32 - 1) {
				f([x, y], &mut self.cells[y as usize * self.width as usize + x as usize]);
			}
		}
	}

	/// A copy of `area`; what lies outside of the grid is empty.
	pub fn copy(&self, area: Area) -> Self {
		let [w, h] = area.size();
		let mut out = Self::new(w, h);
		out.each(out.all(), |[x, y], cell| *cell = self.get([area.min[0] + x, area.min[1] + y]).unwrap_or_default());
		out
	}

	/// Puts `other` with its top left at `at`. Its empty cells change nothing if `over`.
	pub fn paste(&mut self, other: &Self, at: [i32; 2], over: bool) {
		let area = Area { min: at, max: [at[0] + other.width as i32 - 1, at[1] + other.height as i32 - 1] };
		self.each(area, |[x, y], cell| {
			let new = other.cells[(y - at[1]) as usize * other.width as usize + (x - at[0]) as usize];
			if !over || new != T::default() {
				*cell = new;
			}
		});
	}

	/// The same cells in a grid of another size, moved by `offset`.
	pub fn resized(&self, width: u32, height: u32, offset: [i32; 2]) -> Self {
		let mut out = Self::new(width, height);
		out.paste(self, offset, false);
		out
	}

	pub fn turned(&self, turn: Turn) -> Self {
		let (w, h) = (self.width as i32, self.height as i32);
		let (width, height) = if turn == Turn::Clockwise { (self.height, self.width) } else { (self.width, self.height) };
		let mut out = Self::new(width, height);
		out.each(out.all(), |[x, y], cell| {
			let from = match turn {
				Turn::FlipX => [w - 1 - x, y],
				Turn::FlipY => [x, h - 1 - y],
				Turn::Clockwise => [y, h - 1 - x],
			};
			*cell = self.get(from).unwrap_or_default();
		});
		out
	}
}

/// The cells between two, with both of them.
fn line(a: [i32; 2], b: [i32; 2]) -> Vec<[i32; 2]> {
	let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
	let steps = dx.abs().max(dy.abs()).max(1);
	let at = |from: i32, d: i32, i: i32| from + (f64::from(d) * f64::from(i) / f64::from(steps)).round() as i32;
	(0..=steps).map(|i| [at(a[0], dx, i), at(a[1], dy, i)]).collect()
}


#[cfg(test)]
mod tests {
	use super::*;

	fn text(g: &Grid<u32>) -> String {
		g.cells().chunks(g.width() as usize).map(|r| r.iter().map(u32::to_string).collect::<String>()).collect::<Vec<_>>().join("/")
	}

	#[test]
	fn shapes_stay_inside_the_grid() {
		let mut g = Grid::new(4, 3);
		g.line([-2, 0], [3, 0], 1, 1);
		g.rect(Area::new([5, 2], [2, 1]), true, 2);
		assert_eq!(text(&g), "1111/0022/0022");
		let mut g = Grid::new(4, 4);
		g.rect(g.all(), false, 1);
		assert_eq!(text(&g), "1111/1001/1001/1111");
		let mut g = Grid::new(4, 4);
		g.ellipse(g.all(), true, 1);
		assert_eq!(text(&g), "0110/1111/1111/0110");
		let mut g = Grid::new(3, 3);
		g.dot([1, 1], 3, 1);
		assert_eq!(text(&g), "111/111/111");
	}

	#[test]
	fn fill_stops_at_other_cells() {
		let mut g = Grid::from_cells(4, 2, vec![0, 1, 0, 0, 0, 1, 1, 0]).unwrap();
		g.fill([0, 0], false, 5);
		assert_eq!(text(&g), "5100/5110");
		g.fill([3, 0], true, 7);
		assert_eq!(text(&g), "5177/5117");
	}

	#[test]
	fn parts_are_copied_turned_and_pasted() {
		let g = Grid::from_cells(3, 2, vec![1, 2, 3, 4, 5, 6]).unwrap();
		assert_eq!(text(&g.copy(Area::new([1, 0], [3, 1]))), "230/560");
		assert_eq!(text(&g.turned(Turn::Clockwise)), "41/52/63");
		assert_eq!(text(&g.turned(Turn::FlipX)), "321/654");
		assert_eq!(text(&g.turned(Turn::FlipY)), "456/123");
		assert_eq!(text(&g.resized(2, 3, [-1, 1])), "00/23/56");
		let mut over = g.clone();
		over.paste(&Grid::from_cells(2, 1, vec![0, 9]).unwrap(), [0, 0], true);
		assert_eq!(text(&over), "193/456");
	}
}
