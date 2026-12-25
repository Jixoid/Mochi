// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::f32::consts::{PI, TAU};

use mochi_math::{Vec2, Vec3};
use mochi_reflect::Reflect;

use crate::mmesh::{Position, VertexAttr};


/// The geometry a `Model` draws: a mesh file or a shape built at load time. A shape's zero (unset) sizes and counts
/// take a default: 1 m sides and heights, 0.5 m radii, 32 segments (a plane: 1), 16 rings.
#[derive(Reflect, Clone, Debug, PartialEq)]
pub enum MeshSource {
	/// A model file (`models/car.glb`).
	Asset {
		#[reflect(asset = "mesh")]
		path: String,
	},
	Box {
		size: Vec3<f32>,
	},
	/// A horizontal plane facing +Y.
	Plane {
		size: Vec2<f32>,
		double_sided: bool,
		/// Squares along each side; a vertex shader that bends the plane needs many.
		#[reflect(range(1, 256))]
		segments: u32,
	},
	Sphere {
		radius: f32,
		#[reflect(range(3, 256))]
		segments: u32,
		#[reflect(range(2, 256))]
		rings: u32,
	},
	Cylinder {
		radius: f32,
		height: f32,
		#[reflect(range(3, 256))]
		segments: u32,
	},
}

impl Default for MeshSource {
	fn default() -> Self {
		Self::asset("")
	}
}

/// Vertices and triangle indices of a built shape.
pub struct MeshData {
	pub positions: Vec<Position>,
	pub attributes: Vec<VertexAttr>,
	pub indices: Vec<u32>,
}

impl MeshSource {
	pub fn asset(path: impl Into<String>) -> Self {
		Self::Asset { path: path.into() }
	}

	pub fn cube(size: f32) -> Self {
		Self::Box {
			size: Vec3::new(size, size, size),
		}
	}

	/// The mesh file, for `Asset` sources.
	pub fn path(&self) -> Option<&str> {
		match self {
			Self::Asset { path } if !path.is_empty() => Some(path),
			_ => None,
		}
	}

	/// The built geometry of a shape; `None` for `Asset` sources.
	pub fn shape_geometry(&self) -> Option<MeshData> {
		let mut positions = Vec::new();
		let mut attrs = Vec::new();
		let mut indices = Vec::new();

		let push_quad = |positions: &mut Vec<Position>,
		                 attrs: &mut Vec<VertexAttr>,
		                 indices: &mut Vec<u32>,
		                 corners: [[f32; 3]; 4],
		                 normal: [f32; 3],
		                 tangent: [f32; 3]| {
			let base = positions.len() as u32;
			let uvs = [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]];
			let n_oct = encode_oct_snorm16(normal);
			let t_oct = encode_oct_snorm16(tangent);
			for i in 0..4 {
				positions.push(Position {
					pos: corners[i],
				});
				attrs.push(VertexAttr {
					normal_oct: n_oct,
					tangent_oct: t_oct,
					uv: uvs[i],
					color: [255, 255, 255, 255],
				});
			}
			indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
		};

		match *self {
			Self::Asset { .. } => return None,
			Self::Box { size } => {
				let (hx, hy, hz) = (or(size.x, 1.0) * 0.5, or(size.y, 1.0) * 0.5, or(size.z, 1.0) * 0.5);
				// +Z
				push_quad(
					&mut positions,
					&mut attrs,
					&mut indices,
					[[-hx, -hy, hz], [hx, -hy, hz], [hx, hy, hz], [-hx, hy, hz]],
					[0.0, 0.0, 1.0],
					[1.0, 0.0, 0.0],
				);
				// -Z
				push_quad(
					&mut positions,
					&mut attrs,
					&mut indices,
					[[hx, -hy, -hz], [-hx, -hy, -hz], [-hx, hy, -hz], [hx, hy, -hz]],
					[0.0, 0.0, -1.0],
					[-1.0, 0.0, 0.0],
				);
				// +Y
				push_quad(
					&mut positions,
					&mut attrs,
					&mut indices,
					[[-hx, hy, hz], [hx, hy, hz], [hx, hy, -hz], [-hx, hy, -hz]],
					[0.0, 1.0, 0.0],
					[1.0, 0.0, 0.0],
				);
				// -Y
				push_quad(
					&mut positions,
					&mut attrs,
					&mut indices,
					[[-hx, -hy, -hz], [hx, -hy, -hz], [hx, -hy, hz], [-hx, -hy, hz]],
					[0.0, -1.0, 0.0],
					[1.0, 0.0, 0.0],
				);
				// +X
				push_quad(
					&mut positions,
					&mut attrs,
					&mut indices,
					[[hx, -hy, hz], [hx, -hy, -hz], [hx, hy, -hz], [hx, hy, hz]],
					[1.0, 0.0, 0.0],
					[0.0, 0.0, -1.0],
				);
				// -X
				push_quad(
					&mut positions,
					&mut attrs,
					&mut indices,
					[[-hx, -hy, -hz], [-hx, -hy, hz], [-hx, hy, hz], [-hx, hy, -hz]],
					[-1.0, 0.0, 0.0],
					[0.0, 0.0, 1.0],
				);
			}
			Self::Plane { size, double_sided, segments } => {
				let (width, depth, segments) = (or(size.x, 1.0), or(size.y, 1.0), segments.max(1));
				let sides: &[f32] = if double_sided { &[1.0, -1.0] } else { &[1.0] };
				for &side in sides {
					let base = positions.len() as u32;
					for y in 0..=segments {
						for x in 0..=segments {
							let (u, v) = (x as f32 / segments as f32, y as f32 / segments as f32);
							positions.push(Position { pos: [(u - 0.5) * width, 0.0, (0.5 - v) * depth * side] });
							attrs.push(VertexAttr {
								normal_oct: encode_oct_snorm16([0.0, side, 0.0]),
								tangent_oct: encode_oct_snorm16([1.0, 0.0, 0.0]),
								uv: [u, 1.0 - v],
								color: [255, 255, 255, 255],
							});
						}
					}
					let stride = segments + 1;
					for y in 0..segments {
						for x in 0..segments {
							let a = base + y * stride + x;
							indices.extend_from_slice(&[a, a + 1, a + stride + 1, a, a + stride + 1, a + stride]);
						}
					}
				}
			}
			Self::Sphere { radius, segments, rings } => {
				let segs = if segments == 0 { 32 } else { segments.max(3) };
				let rngs = if rings == 0 { 16 } else { rings.max(2) };
				let r = or(radius, 0.5);

				for y in 0..=rngs {
					let v = y as f32 / rngs as f32;
					let phi = v * PI;
					let sin_phi = phi.sin();
					let cos_phi = phi.cos();

					for x in 0..=segs {
						let u = x as f32 / segs as f32;
						let theta = u * TAU;
						let nx = sin_phi * theta.cos();
						let ny = cos_phi;
						let nz = sin_phi * theta.sin();

						positions.push(Position {
							pos: [nx * r, ny * r, nz * r],
						});
						attrs.push(VertexAttr {
							normal_oct: encode_oct_snorm16([nx, ny, nz]),
							tangent_oct: encode_oct_snorm16([theta.sin(), 0.0, -theta.cos()]),
							uv: [1.0 - u, v],
							color: [255, 255, 255, 255],
						});
					}
				}

				let stride = segs + 1;
				for y in 0..rngs {
					for x in 0..segs {
						let a = y * stride + x;
						let b = a + stride;
						indices.extend_from_slice(&[a, a + 1, b, a + 1, b + 1, b]);
					}
				}
			}
			Self::Cylinder { radius, height, segments } => {
				let segs = if segments == 0 { 32 } else { segments.max(3) };
				let r = or(radius, 0.5);
				let hh = or(height, 1.0) * 0.5;

				let side_base = positions.len() as u32;
				for i in 0..=segs {
					let u = i as f32 / segs as f32;
					let theta = u * TAU;
					let (ct, st) = (theta.cos(), theta.sin());
					let n_oct = encode_oct_snorm16([ct, 0.0, st]);
					let t_oct = encode_oct_snorm16([st, 0.0, -ct]);

					positions.push(Position {
						pos: [ct * r, -hh, st * r],
					});
					attrs.push(VertexAttr {
						normal_oct: n_oct,
						tangent_oct: t_oct,
						uv: [1.0 - u, 1.0],
						color: [255, 255, 255, 255],
					});

					positions.push(Position { pos: [ct * r, hh, st * r] });
					attrs.push(VertexAttr {
						normal_oct: n_oct,
						tangent_oct: t_oct,
						uv: [1.0 - u, 0.0],
						color: [255, 255, 255, 255],
					});
				}
				for i in 0..segs {
					let a = side_base + i * 2;
					// Counter-clockwise seen from outside, matching the caps
					indices.extend_from_slice(&[a, a + 1, a + 2, a + 1, a + 3, a + 2]);
				}

				for &(y, ny) in &[(hh, 1.0f32), (-hh, -1.0f32)] {
					let center = positions.len() as u32;
					let n_oct = encode_oct_snorm16([0.0, ny, 0.0]);
					let t_oct = encode_oct_snorm16([1.0, 0.0, 0.0]);
					positions.push(Position { pos: [0.0, y, 0.0] });
					attrs.push(VertexAttr {
						normal_oct: n_oct,
						tangent_oct: t_oct,
						uv: [0.5, 0.5],
						color: [255, 255, 255, 255],
					});

					for i in 0..=segs {
						let theta = (i as f32 / segs as f32) * TAU;
						let (ct, st) = (theta.cos(), theta.sin());
						positions.push(Position { pos: [ct * r, y, st * r] });
						attrs.push(VertexAttr {
							normal_oct: n_oct,
							tangent_oct: t_oct,
							uv: [0.5 + ct * 0.5, 0.5 + st * 0.5 * ny],
							color: [255, 255, 255, 255],
						});
					}
					for i in 0..segs {
						if ny > 0.0 {
							indices.extend_from_slice(&[center, center + 1 + i + 1, center + 1 + i]);
						} else {
							indices.extend_from_slice(&[center, center + 1 + i, center + 1 + i + 1]);
						}
					}
				}
			}
		}

		Some(MeshData {
			positions,
			attributes: attrs,
			indices,
		})
	}
}

/// `value`, or `default` when it is zero.
pub(crate) fn or(value: f32, default: f32) -> f32 {
	if value == 0.0 { default } else { value }
}

pub fn encode_oct_snorm16(v: [f32; 3]) -> [i16; 2] {
	let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
	let (x, y, z) = if len > 1e-6 { (v[0] / len, v[1] / len, v[2] / len) } else { (0.0, 1.0, 0.0) };

	let l1 = x.abs() + y.abs() + z.abs();
	let mut ox = x / l1;
	let mut oy = y / l1;
	if z < 0.0 {
		let old_x = ox;
		ox = (1.0 - oy.abs()) * if old_x >= 0.0 { 1.0 } else { -1.0 };
		oy = (1.0 - old_x.abs()) * if oy >= 0.0 { 1.0 } else { -1.0 };
	}
	[(ox.clamp(-1.0, 1.0) * 32767.0).round() as i16, (oy.clamp(-1.0, 1.0) * 32767.0).round() as i16]
}

pub fn decode_oct_snorm16(oct: [i16; 2]) -> [f32; 3] {
	let mut x = (oct[0] as f32 / 32767.0).clamp(-1.0, 1.0);
	let mut y = (oct[1] as f32 / 32767.0).clamp(-1.0, 1.0);
	let z = 1.0 - x.abs() - y.abs();
	if z < 0.0 {
		let old_x = x;
		x = (1.0 - y.abs()) * if old_x >= 0.0 { 1.0 } else { -1.0 };
		y = (1.0 - old_x.abs()) * if y >= 0.0 { 1.0 } else { -1.0 };
	}
	let len = (x * x + y * y + z * z).sqrt().max(1e-6);
	[x / len, y / len, z / len]
}


#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn a_plane_has_a_grid_on_each_side() {
		let build = |double_sided, segments| MeshSource::Plane { size: Vec2::new(4.0, 2.0), double_sided, segments }.shape_geometry().unwrap();
		let quad = build(false, 0);
		assert_eq!((quad.positions.len(), quad.indices.len()), (4, 6));
		assert_eq!((quad.positions[0].pos, quad.positions[3].pos), ([-2.0, 0.0, 1.0], [2.0, 0.0, -1.0]));

		let grid = build(true, 3);
		assert_eq!((grid.positions.len(), grid.indices.len()), (32, 108));
	}

	fn shapes() -> [MeshSource; 4] {
		[
			MeshSource::cube(2.0),
			MeshSource::Plane { size: Vec2::new(4.0, 2.0), double_sided: true, segments: 3 },
			MeshSource::Sphere { radius: 1.0, segments: 0, rings: 0 },
			MeshSource::Cylinder { radius: 1.0, height: 2.0, segments: 0 },
		]
	}

	/// The right of an image is along the tangent, and its top along the bitangent of the shaders.
	#[test]
	fn shapes_show_images_upright() {
		for shape in shapes() {
			let mesh = shape.shape_geometry().unwrap();
			for triangle in mesh.indices.as_chunks::<3>().0 {
				let [a, b, c] = triangle.map(|i| Vec3::from(mesh.positions[i as usize].pos));
				let [ta, tb, tc] = triangle.map(|i| mesh.attributes[i as usize].uv);
				let (e1, e2) = (b - a, c - a);
				let (u1, v1, u2, v2) = (tb[0] - ta[0], tb[1] - ta[1], tc[0] - ta[0], tc[1] - ta[1]);
				let det = u1 * v2 - u2 * v1;
				if e1.cross(&e2).length() < 1e-4 || det.abs() < 1e-9 {
					continue;
				}
				let (right, down) = ((e1 * v2 - e2 * v1) * det.signum(), (e2 * u1 - e1 * u2) * det.signum());
				let at = &mesh.attributes[triangle[0] as usize];
				let (normal, tangent) = (Vec3::from(decode_oct_snorm16(at.normal_oct)), Vec3::from(decode_oct_snorm16(at.tangent_oct)));
				assert!(right.dot(&tangent) > 0.0 && down.dot(&normal.cross(&tangent)) < 0.0, "{shape:?}");
			}
		}
	}

	/// Every triangle turns to the side of its normals.
	#[test]
	fn shapes_show_their_outside() {
		for shape in shapes() {
			let mesh = shape.shape_geometry().unwrap();
			for triangle in mesh.indices.as_chunks::<3>().0 {
				let [a, b, c] = triangle.map(|i| Vec3::from(mesh.positions[i as usize].pos));
				let normal = Vec3::from(decode_oct_snorm16(mesh.attributes[triangle[0] as usize].normal_oct));
				// The triangles at the poles of a sphere have no area.
				assert!((b - a).cross(&(c - a)).dot(&normal) > -1e-4, "{shape:?}");
			}
			let area: f32 = mesh.indices.as_chunks::<3>().0.iter().map(|t| {
				let [a, b, c] = t.map(|i| Vec3::from(mesh.positions[i as usize].pos));
				(b - a).cross(&(c - a)).length() * 0.5
			}).sum();
			assert!(area > 1.0, "{shape:?}");
		}
	}
}
