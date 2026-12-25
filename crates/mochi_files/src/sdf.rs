// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use serde::{Deserialize, Serialize};

use crate::primitive::{MeshSource, or};


/// Most cells along one side.
const MAX_CELLS: u32 = 40;
const MIN_CELLS: u32 = 4;

/// Where the cells of a [`MeshSdf`] are.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, Default, PartialEq)]
pub struct SdfGrid {
	pub dims: [u32; 3],
	/// The middle of the first cell.
	pub origin: [f32; 3],
	/// The size of a cell; flat meshes have flat cells.
	pub cell: [f32; 3],
	/// The distance that a cell's 0 and 255 stand for, inside and outside.
	pub range: f32,
}

impl SdfGrid {
	/// A grid around the box from `min` to `max`, with one cell of space at each side.
	fn around(min: [f32; 3], max: [f32; 3], most: u32) -> Self {
		let extent = [0, 1, 2].map(|i| max[i] - min[i]);
		let longest = extent.iter().fold(0.0f32, |a, &b| a.max(b)).max(1e-4);
		let target = longest / most.clamp(MIN_CELLS, MAX_CELLS) as f32;
		let mut grid = Self { range: longest * 0.25, ..Self::default() };
		for i in 0..3 {
			let extent = extent[i].max(longest * 0.002);
			let inside = ((extent / target).ceil() as u32).clamp(MIN_CELLS, MAX_CELLS);
			let middle = (min[i] + max[i]) * 0.5;
			grid.cell[i] = extent / inside as f32;
			grid.dims[i] = inside + 2;
			grid.origin[i] = middle - extent * 0.5 - grid.cell[i] * 0.5;
		}
		grid
	}

	pub fn cell_count(&self) -> usize {
		self.dims.iter().map(|&n| n as usize).product()
	}

	fn index(&self, c: [usize; 3]) -> usize {
		c[0] + self.dims[0] as usize * (c[1] + self.dims[1] as usize * c[2])
	}

	fn center(&self, c: [usize; 3]) -> [f32; 3] {
		[0, 1, 2].map(|i| self.origin[i] + self.cell[i] * c[i] as f32)
	}

	fn cells(&self) -> impl Iterator<Item = [usize; 3]> + use<> {
		let [x, y, z] = self.dims.map(|n| n as usize);
		(0..z).flat_map(move |k| (0..y).flat_map(move |j| (0..x).map(move |i| [i, j, k])))
	}

	fn encode(&self, distance: f32) -> u8 {
		((distance / self.range * 0.5 + 0.5).clamp(0.0, 1.0) * 255.0).round() as u8
	}
}

/// The distance to the surface of a mesh around it, negative inside. Global illumination traces rays through it.
#[derive(Debug, Clone, PartialEq)]
pub struct MeshSdf {
	pub grid: SdfGrid,
	/// One byte per cell, x first.
	pub data: Vec<u8>,
}

impl MeshSdf {
	/// Samples `distance` in a grid around the box from `min` to `max`.
	fn sample(min: [f32; 3], max: [f32; 3], most: u32, distance: impl Fn([f32; 3]) -> f32) -> Self {
		let grid = SdfGrid::around(min, max, most);
		let data = grid.cells().map(|c| grid.encode(distance(grid.center(c)))).collect();
		Self { grid, data }
	}

	/// The field of a triangle mesh, or `None` without triangles. The inside of a closed mesh is negative; a mesh with
	/// holes has no inside.
	pub fn build(positions: &[[f32; 3]], indices: &[u32]) -> Option<Self> {
		let triangles: Vec<[[f32; 3]; 3]> = indices
			.as_chunks::<3>()
			.0
			.iter()
			.filter_map(|t| Some([*positions.get(t[0] as usize)?, *positions.get(t[1] as usize)?, *positions.get(t[2] as usize)?]))
			.filter(|t| t.iter().flatten().all(|v| v.is_finite()))
			.collect();
		let first = triangles.first()?[0];
		let (min, max) = triangles.iter().flatten().fold((first, first), |(min, max), p| {
			([0, 1, 2].map(|i| min[i].min(p[i])), [0, 1, 2].map(|i| max[i].max(p[i])))
		});
		let most = 8 + 3 * triangles.len().ilog2();
		let grid = SdfGrid::around(min, max, most);

		let nearest = nearest_points(&grid, &triangles);
		let inside = inside_votes(&grid, &triangles);
		let data = grid
			.cells()
			.map(|c| {
				let i = grid.index(c);
				let d = length(sub(grid.center(c), nearest[i]));
				grid.encode(if inside[i] >= 2 { -d } else { d })
			})
			.collect();
		Some(Self { grid, data })
	}

	/// The distance at `p`; around the grid it is a little less than the real one.
	pub fn distance(&self, p: [f32; 3]) -> f32 {
		let g = &self.grid;
		let mut base = [0usize; 3];
		let mut part = [0.0f32; 3];
		let mut away = [0.0f32; 3];
		for i in 0..3 {
			let at = (p[i] - g.origin[i]) / g.cell[i];
			let clamped = at.clamp(0.0, (g.dims[i] - 1) as f32);
			away[i] = (at - clamped) * g.cell[i];
			base[i] = (clamped as usize).min(g.dims[i] as usize - 2);
			part[i] = clamped - base[i] as f32;
		}
		let mut sum = 0.0;
		for corner in 0..8usize {
			let c = [corner & 1, (corner >> 1) & 1, corner >> 2];
			let weight: f32 = (0..3).map(|i| if c[i] == 1 { part[i] } else { 1.0 - part[i] }).product();
			sum += weight * f32::from(self.data[g.index([base[0] + c[0], base[1] + c[1], base[2] + c[2]])]);
		}
		let inner = (sum / 255.0 * 2.0 - 1.0) * g.range;
		let away = length(away);
		if away > 0.0 { away.max(inner) } else { inner }
	}
}

impl MeshSource {
	/// The distance field of a built shape; `None` for `Asset` sources, whose files hold theirs.
	pub fn shape_sdf(&self) -> Option<MeshSdf> {
		let outside = |d: [f32; 3]| length(d.map(|v| v.max(0.0))) + d.iter().fold(f32::MIN, |a, &b| a.max(b)).min(0.0);
		let field = |half: [f32; 3], most: u32, distance: &dyn Fn([f32; 3]) -> f32| Some(MeshSdf::sample(half.map(|v| -v), half, most, distance));
		match *self {
			Self::Asset { .. } => None,
			Self::Box { size } => {
				let half = [or(size.x, 1.0) * 0.5, or(size.y, 1.0) * 0.5, or(size.z, 1.0) * 0.5];
				field(half, 12, &|p| outside([0, 1, 2].map(|i| p[i].abs() - half[i])))
			}
			Self::Plane { size, .. } => {
				let half = [or(size.x, 1.0) * 0.5, 0.0, or(size.y, 1.0) * 0.5];
				field(half, 12, &|p| length([0, 1, 2].map(|i| (p[i].abs() - half[i]).max(0.0))))
			}
			Self::Sphere { radius, .. } => {
				let r = or(radius, 0.5);
				field([r; 3], 16, &|p| length(p) - r)
			}
			Self::Cylinder { radius, height, .. } => {
				let (r, h) = (or(radius, 0.5), or(height, 1.0) * 0.5);
				field([r, h, r], 16, &|p| outside([(p[0] * p[0] + p[2] * p[2]).sqrt() - r, p[1].abs() - h, f32::MIN]))
			}
		}
	}
}

/// The point of the surface that is closest to the middle of each cell: exact around the triangles, carried on from cell to
/// cell further away.
fn nearest_points(grid: &SdfGrid, triangles: &[[[f32; 3]; 3]]) -> Vec<[f32; 3]> {
	let mut nearest = vec![[f32::MAX; 3]; grid.cell_count()];
	let mut best = vec![f32::MAX; grid.cell_count()];
	for t in triangles {
		let cell = |v: f32, i: usize| (v - grid.origin[i]) / grid.cell[i];
		let bounds = [0, 1, 2].map(|i| {
			let (lo, hi) = t.iter().fold((f32::MAX, f32::MIN), |(lo, hi), p| (lo.min(p[i]), hi.max(p[i])));
			let last = grid.dims[i] as usize - 1;
			((cell(lo, i) - 1.0).floor().max(0.0) as usize, ((cell(hi, i) + 1.0).ceil().max(0.0) as usize).min(last))
		});
		for z in bounds[2].0..=bounds[2].1 {
			for y in bounds[1].0..=bounds[1].1 {
				for x in bounds[0].0..=bounds[0].1 {
					let p = grid.center([x, y, z]);
					let at = closest_on_triangle(p, t);
					let d = length_squared(sub(p, at));
					let i = grid.index([x, y, z]);
					if d < best[i] {
						(best[i], nearest[i]) = (d, at);
					}
				}
			}
		}
	}

	let dims = grid.dims.map(|n| n as usize);
	for _ in 0..2 {
		for direction in 0..8usize {
			let back = [direction & 1 == 1, direction & 2 == 2, direction & 4 == 4];
			for c in grid.cells() {
				let c = [0, 1, 2].map(|i| if back[i] { dims[i] - 1 - c[i] } else { c[i] });
				let (p, i) = (grid.center(c), grid.index(c));
				for axis in 0..3 {
					let mut from = c;
					if back[axis] {
						from[axis] += 1;
						if from[axis] >= dims[axis] {
							continue;
						}
					} else if from[axis] == 0 {
						continue;
					} else {
						from[axis] -= 1;
					}
					let from = grid.index(from);
					if best[from] < f32::MAX {
						let d = length_squared(sub(p, nearest[from]));
						if d < best[i] {
							(best[i], nearest[i]) = (d, nearest[from]);
						}
					}
				}
			}
		}
	}
	nearest
}

/// For each cell, along how many of the three axes it is inside: behind an odd number of surfaces. A line that crosses an
/// odd number of surfaces in all goes through a hole and does not count.
fn inside_votes(grid: &SdfGrid, triangles: &[[[f32; 3]; 3]]) -> Vec<u8> {
	let dims = grid.dims.map(|n| n as usize);
	let mut votes = vec![0u8; grid.cell_count()];
	for axis in 0..3 {
		let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
		let mut crossings: Vec<Vec<f32>> = vec![Vec::new(); dims[u] * dims[v]];
		// Off the middle, so that the lines do not go exactly through the edges of regular meshes.
		let line = |i: usize, axis: usize| grid.origin[axis] + grid.cell[axis] * (i as f32 + if axis == u { 0.0137 } else { 0.0291 });
		for t in triangles {
			let [a, b, c] = t.map(|p| [p[u], p[v]]);
			let area = cross2(a, b, c);
			if area == 0.0 {
				continue;
			}
			let span = |axis: usize, k: usize| {
				let (lo, hi) = (a[k].min(b[k]).min(c[k]), a[k].max(b[k]).max(c[k]));
				let cell = |v: f32| (v - grid.origin[axis]) / grid.cell[axis];
				(cell(lo).floor().max(0.0) as usize, (cell(hi).ceil().max(0.0) as usize).min(dims[axis] - 1))
			};
			let (us, vs) = (span(u, 0), span(v, 1));
			for j in vs.0..=vs.1 {
				for i in us.0..=us.1 {
					let p = [line(i, u), line(j, v)];
					let w = [cross2(b, c, p) / area, cross2(c, a, p) / area, cross2(a, b, p) / area];
					if w.iter().all(|&w| w >= 0.0) {
						crossings[i + j * dims[u]].push(w[0] * t[0][axis] + w[1] * t[1][axis] + w[2] * t[2][axis]);
					}
				}
			}
		}
		for j in 0..dims[v] {
			for i in 0..dims[u] {
				let list = &crossings[i + j * dims[u]];
				if list.is_empty() || !list.len().is_multiple_of(2) {
					continue;
				}
				for k in 0..dims[axis] {
					let at = grid.origin[axis] + grid.cell[axis] * k as f32;
					if !list.iter().filter(|&&x| x < at).count().is_multiple_of(2) {
						let mut c = [0; 3];
						(c[axis], c[u], c[v]) = (k, i, j);
						votes[grid.index(c)] += 1;
					}
				}
			}
		}
	}
	votes
}

fn cross2(a: [f32; 2], b: [f32; 2], c: [f32; 2]) -> f32 {
	(b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
	[a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
	a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn length_squared(a: [f32; 3]) -> f32 {
	dot(a, a)
}

fn length(a: [f32; 3]) -> f32 {
	length_squared(a).sqrt()
}

/// Real-Time Collision Detection (Ericson), 5.1.5.
fn closest_on_triangle(p: [f32; 3], &[a, b, c]: &[[f32; 3]; 3]) -> [f32; 3] {
	let along = |from: [f32; 3], dir: [f32; 3], t: f32| [0, 1, 2].map(|i| from[i] + dir[i] * t);
	let (ab, ac, ap) = (sub(b, a), sub(c, a), sub(p, a));
	let (d1, d2) = (dot(ab, ap), dot(ac, ap));
	if d1 <= 0.0 && d2 <= 0.0 {
		return a;
	}
	let bp = sub(p, b);
	let (d3, d4) = (dot(ab, bp), dot(ac, bp));
	if d3 >= 0.0 && d4 <= d3 {
		return b;
	}
	let vc = d1 * d4 - d3 * d2;
	if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
		return along(a, ab, d1 / (d1 - d3));
	}
	let cp = sub(p, c);
	let (d5, d6) = (dot(ab, cp), dot(ac, cp));
	if d6 >= 0.0 && d5 <= d6 {
		return c;
	}
	let vb = d5 * d2 - d1 * d6;
	if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
		return along(a, ac, d2 / (d2 - d6));
	}
	let va = d3 * d6 - d5 * d4;
	if va <= 0.0 && d4 - d3 >= 0.0 && d5 - d6 >= 0.0 {
		return along(b, sub(c, b), (d4 - d3) / ((d4 - d3) + (d5 - d6)));
	}
	let sum = va + vb + vc;
	if sum == 0.0 {
		return a;
	}
	along(along(a, ab, vb / sum), ac, vc / sum)
}


#[cfg(test)]
mod tests {
	use super::*;
	use mochi_math::{Vec2, Vec3};

	fn built(source: &MeshSource) -> MeshSdf {
		let mesh = source.shape_geometry().unwrap();
		let positions: Vec<[f32; 3]> = mesh.positions.iter().map(|p| p.pos).collect();
		MeshSdf::build(&positions, &mesh.indices).unwrap()
	}

	fn assert_close(sdf: &MeshSdf, p: [f32; 3], want: f32, tolerance: f32) {
		let got = sdf.distance(p);
		assert!((got - want).abs() < tolerance, "{p:?}: {got} instead of {want}");
	}

	#[test]
	fn a_triangle_mesh_has_the_field_of_its_shape() {
		let sphere = MeshSource::Sphere { radius: 1.0, segments: 32, rings: 16 };
		for sdf in [built(&sphere), sphere.shape_sdf().unwrap()] {
			assert_close(&sdf, [0.0, 0.0, 0.0], -0.5, 0.05);
			assert_close(&sdf, [0.7, 0.0, 0.0], -0.3, 0.06);
			assert_close(&sdf, [0.8, 0.8, 0.0], 0.131, 0.06);
		}
	}

	#[test]
	fn thin_walls_keep_an_inside() {
		let wall = MeshSource::Box { size: Vec3::new(12.0, 4.0, 0.2) };
		for sdf in [built(&wall), wall.shape_sdf().unwrap()] {
			assert_close(&sdf, [2.0, 1.0, 0.0], -0.1, 0.04);
			assert_close(&sdf, [2.0, 1.0, 0.3], 0.2, 0.06);
		}
	}

	#[test]
	fn open_meshes_have_no_inside() {
		let plane = MeshSource::Plane { size: Vec2::new(4.0, 4.0), double_sided: false, segments: 1 };
		for sdf in [built(&plane), plane.shape_sdf().unwrap()] {
			assert!(sdf.data.iter().all(|&d| d >= 127), "no negative distances");
			assert_close(&sdf, [0.5, 1.0, 0.5], 1.0, 0.1);
		}
	}

	#[test]
	fn meshes_without_triangles_have_no_field() {
		assert_eq!(MeshSdf::build(&[], &[]), None);
	}
}
