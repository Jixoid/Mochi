// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use super::*;
use super::texture::*;


pub(super) fn cook_primitive(
	canon_root: &Path,
	canon_base: &Path,
	kind: &PrimitiveKind,
	raw: &RawAsset,
	compression: TextureCompression,
	writer: &mut MAssetWriter,
	ext_tex_cache: &mut HashMap<PathBuf, u32>,
) -> Result<(), RawAssetError> {
	let mut materials = vec![MaterialDesc {
		name: "Default".into(),
		..Default::default()
	}];
	apply_material_overrides(
		canon_root,
		canon_base,
		&raw.materials,
		&mut materials,
		raw.options.generate_mipmaps,
		compression,
		writer,
		ext_tex_cache,
	)?;
	for mat in materials {
		writer.add_material(mat);
	}

	let (positions, attrs, indices) = build_primitive_geometry(kind, raw.scale);

	let sub_idx = writer.add_submesh(SubmeshInput {
		name: &raw.name,
		material_index: 0,
		positions: &positions,
		attributes: &attrs,
		uv1: None,
		skin: None,
		indices: &indices,
	});

	writer.add_node(NodeDesc {
		name: raw.name.clone(),
		submesh_indices: vec![sub_idx],
		..Default::default()
	});

	Ok(())
}

fn build_primitive_geometry(kind: &PrimitiveKind, scale: f32) -> (Vec<Position>, Vec<VertexAttr>, Vec<u32>) {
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
		let uvs = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
		let n_oct = encode_oct_snorm16(normal);
		let t_oct = encode_oct_snorm16(tangent);
		for i in 0..4 {
			positions.push(Position {
				pos: [corners[i][0] * scale, corners[i][1] * scale, corners[i][2] * scale],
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

	match *kind {
		PrimitiveKind::Box { size } => {
			let (hx, hy, hz) = (size[0] * 0.5, size[1] * 0.5, size[2] * 0.5);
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
		PrimitiveKind::Plane { size, double_sided } => {
			let (hx, hz) = (size[0] * 0.5, size[1] * 0.5);
			push_quad(
				&mut positions,
				&mut attrs,
				&mut indices,
				[[-hx, 0.0, hz], [hx, 0.0, hz], [hx, 0.0, -hz], [-hx, 0.0, -hz]],
				[0.0, 1.0, 0.0],
				[1.0, 0.0, 0.0],
			);
			if double_sided {
				push_quad(
					&mut positions,
					&mut attrs,
					&mut indices,
					[[-hx, 0.0, -hz], [hx, 0.0, -hz], [hx, 0.0, hz], [-hx, 0.0, hz]],
					[0.0, -1.0, 0.0],
					[1.0, 0.0, 0.0],
				);
			}
		}
		PrimitiveKind::Sphere { radius, segments, rings } => {
			let segs = segments.max(3);
			let rngs = rings.max(2);
			let r = radius * scale;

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
						tangent_oct: encode_oct_snorm16([-theta.sin(), 0.0, theta.cos()]),
						uv: [u, v],
						color: [255, 255, 255, 255],
					});
				}
			}

			let stride = segs + 1;
			for y in 0..rngs {
				for x in 0..segs {
					let a = y * stride + x;
					let b = a + stride;
					indices.extend_from_slice(&[a, b, a + 1, a + 1, b, b + 1]);
				}
			}
		}
		PrimitiveKind::Cylinder { radius, height, segments } => {
			let segs = segments.max(3);
			let r = radius * scale;
			let hh = height * 0.5 * scale;

			// Yan yüzey
			let side_base = positions.len() as u32;
			for i in 0..=segs {
				let u = i as f32 / segs as f32;
				let theta = u * TAU;
				let (ct, st) = (theta.cos(), theta.sin());
				let n_oct = encode_oct_snorm16([ct, 0.0, st]);
				let t_oct = encode_oct_snorm16([-st, 0.0, ct]);

				positions.push(Position {
					pos: [ct * r, -hh, st * r],
				});
				attrs.push(VertexAttr {
					normal_oct: n_oct,
					tangent_oct: t_oct,
					uv: [u, 0.0],
					color: [255, 255, 255, 255],
				});

				positions.push(Position { pos: [ct * r, hh, st * r] });
				attrs.push(VertexAttr {
					normal_oct: n_oct,
					tangent_oct: t_oct,
					uv: [u, 1.0],
					color: [255, 255, 255, 255],
				});
			}
			for i in 0..segs {
				let a = side_base + i * 2;
				// Counter-clockwise seen from outside, matching the caps
				indices.extend_from_slice(&[a, a + 1, a + 2, a + 1, a + 3, a + 2]);
			}

			// Üst & alt kapaklar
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
						uv: [0.5 + ct * 0.5, 0.5 + st * 0.5],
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

	(positions, attrs, indices)
}


// Materyal ve Doku Yardımcıları

#[allow(clippy::too_many_arguments)]
pub(super) fn apply_material_overrides(
	canon_root: &Path,
	base_dir: &Path,
	overrides: &[RawMaterial],
	materials: &mut Vec<MaterialDesc>,
	generate_mipmaps: bool,
	compression: TextureCompression,
	writer: &mut MAssetWriter,
	ext_tex_cache: &mut HashMap<PathBuf, u32>,
) -> Result<(), RawAssetError> {
	for (ov_idx, ov) in overrides.iter().enumerate() {
		let target_idx = if let Some(target_name) = &ov.target {
			materials.iter().position(|m| &m.name == target_name)
		} else if ov_idx < materials.len() {
			Some(ov_idx)
		} else {
			None
		};

		let base_color_tex = load_optional_ext_tex(
			canon_root,
			base_dir,
			ov.base_color_texture.as_deref(),
			true,
			generate_mipmaps,
			compression,
			writer,
			ext_tex_cache,
		)?;
		let normal_tex = load_optional_ext_tex(
			canon_root,
			base_dir,
			ov.normal_texture.as_deref(),
			false,
			generate_mipmaps,
			compression,
			writer,
			ext_tex_cache,
		)?;
		let mr_tex = load_optional_ext_tex(
			canon_root,
			base_dir,
			ov.metallic_roughness_texture.as_deref(),
			false,
			generate_mipmaps,
			compression,
			writer,
			ext_tex_cache,
		)?;
		let occ_tex = load_optional_ext_tex(
			canon_root,
			base_dir,
			ov.occlusion_texture.as_deref(),
			false,
			generate_mipmaps,
			compression,
			writer,
			ext_tex_cache,
		)?;
		let em_tex = load_optional_ext_tex(
			canon_root,
			base_dir,
			ov.emissive_texture.as_deref(),
			true,
			generate_mipmaps,
			compression,
			writer,
			ext_tex_cache,
		)?;

		if let Some(idx) = target_idx {
			let dst = &mut materials[idx];
			dst.name = ov.name.clone();
			dst.base_color = ov.base_color;
			dst.roughness = ov.roughness;
			dst.metallic = ov.metallic;
			dst.emissive = ov.emissive;
			dst.alpha_mode = ov.alpha_mode;
			dst.alpha_cutoff = ov.alpha_cutoff;
			dst.double_sided = ov.double_sided;
			if base_color_tex.is_some() {
				dst.base_color_texture = base_color_tex;
			}
			if normal_tex.is_some() {
				dst.normal_texture = normal_tex;
			}
			if mr_tex.is_some() {
				dst.metallic_roughness_texture = mr_tex;
			}
			if occ_tex.is_some() {
				dst.occlusion_texture = occ_tex;
			}
			if em_tex.is_some() {
				dst.emissive_texture = em_tex;
			}
			if ov.shader.is_some() {
				dst.shader_asset = ov.shader.clone();
			}
		} else {
			materials.push(MaterialDesc {
				name: ov.name.clone(),
				base_color: ov.base_color,
				roughness: ov.roughness,
				metallic: ov.metallic,
				emissive: ov.emissive,
				alpha_mode: ov.alpha_mode,
				alpha_cutoff: ov.alpha_cutoff,
				double_sided: ov.double_sided,
				base_color_texture: base_color_tex,
				normal_texture: normal_tex,
				metallic_roughness_texture: mr_tex,
				occlusion_texture: occ_tex,
				emissive_texture: em_tex,
				shader_asset: ov.shader.clone(),
			});
		}
	}

	Ok(())
}

#[allow(clippy::too_many_arguments)]
fn load_optional_ext_tex(
	canon_root: &Path,
	base_dir: &Path,
	rel_opt: Option<&str>,
	srgb: bool,
	generate_mipmaps: bool,
	compression: TextureCompression,
	writer: &mut MAssetWriter,
	cache: &mut HashMap<PathBuf, u32>,
) -> Result<Option<u32>, RawAssetError> {
	let Some(rel) = rel_opt else { return Ok(None) };
	let path = resolve_relative_in_project(canon_root, base_dir, rel)?;

	if let Some(&cached_idx) = cache.get(&path) {
		return Ok(Some(cached_idx));
	}

	let dyn_img = image::open(&path).map_err(|e| RawAssetError::Image(format!("{}: {e}", path.display())))?;
	let rgba = dyn_img.to_rgba8();
	let (w, h) = rgba.dimensions();
	let tex_name = path
		.file_name()
		.map(|n| n.to_string_lossy().to_string())
		.unwrap_or_else(|| rel.to_string());
	let idx = push_rgba_texture(writer, tex_name, w, h, srgb, rgba.as_raw(), generate_mipmaps, compression);

	cache.insert(path, idx);
	Ok(Some(idx))
}
