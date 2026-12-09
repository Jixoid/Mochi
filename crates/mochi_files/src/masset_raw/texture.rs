// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use super::*;


pub(super) fn gltf_image_to_rgba8(img: &gltf::image::Data) -> Vec<u8> {
	let pixel_count = (img.width as usize) * (img.height as usize);
	match img.format {
		gltf::image::Format::R8G8B8A8 => img.pixels.clone(),
		gltf::image::Format::R8G8B8 => {
			let mut out = Vec::with_capacity(pixel_count * 4);
			for &[r, g, b] in img.pixels.as_chunks::<3>().0 {
				out.extend_from_slice(&[r, g, b, 255]);
			}
			out
		}
		gltf::image::Format::R8 => {
			let mut out = Vec::with_capacity(pixel_count * 4);
			for &v in &img.pixels {
				out.extend_from_slice(&[v, v, v, 255]);
			}
			out
		}
		gltf::image::Format::R8G8 => {
			let mut out = Vec::with_capacity(pixel_count * 4);
			for &[r, g] in img.pixels.as_chunks::<2>().0 {
				out.extend_from_slice(&[r, g, 0, 255]);
			}
			out
		}
		gltf::image::Format::R16G16B16A16 => {
			let mut out = Vec::with_capacity(pixel_count * 4);
			for &ch in img.pixels.as_chunks::<2>().0 {
				out.push(ch[1]);
			}
			out
		}
		gltf::image::Format::R16G16B16 => {
			let mut out = Vec::with_capacity(pixel_count * 4);
			for &px in img.pixels.as_chunks::<6>().0 {
				out.extend_from_slice(&[px[1], px[3], px[5], 255]);
			}
			out
		}
		gltf::image::Format::R16 => {
			let mut out = Vec::with_capacity(pixel_count * 4);
			for &ch in img.pixels.as_chunks::<2>().0 {
				out.extend_from_slice(&[ch[1], ch[1], ch[1], 255]);
			}
			out
		}
		gltf::image::Format::R16G16 => {
			let mut out = Vec::with_capacity(pixel_count * 4);
			for &px in img.pixels.as_chunks::<4>().0 {
				out.extend_from_slice(&[px[1], px[3], 0, 255]);
			}
			out
		}
		gltf::image::Format::R32G32B32FLOAT => {
			let mut out = Vec::with_capacity(pixel_count * 4);
			for &px in img.pixels.as_chunks::<12>().0 {
				let r = f32::from_le_bytes(px[0..4].try_into().unwrap()).clamp(0.0, 1.0);
				let g = f32::from_le_bytes(px[4..8].try_into().unwrap()).clamp(0.0, 1.0);
				let b = f32::from_le_bytes(px[8..12].try_into().unwrap()).clamp(0.0, 1.0);
				out.extend_from_slice(&[(r * 255.0) as u8, (g * 255.0) as u8, (b * 255.0) as u8, 255]);
			}
			out
		}
		gltf::image::Format::R32G32B32A32FLOAT => {
			let mut out = Vec::with_capacity(pixel_count * 4);
			for &ch in img.pixels.as_chunks::<4>().0 {
				let v = f32::from_le_bytes(ch).clamp(0.0, 1.0);
				out.push((v * 255.0) as u8);
			}
			out
		}
	}
}

#[allow(clippy::too_many_arguments)]
pub(super) fn push_rgba_texture(
	writer: &mut MAssetWriter,
	name: String,
	width: u32,
	height: u32,
	srgb: bool,
	mip0: &[u8],
	generate_mipmaps: bool,
	compression: TextureCompression,
) -> u32 {
	// Önce sıkıştırmasız RGBA8 mip zincirini üret
	let mut rgba_mips: Vec<(u32, u32, Vec<u8>)> = vec![(width, height, mip0.to_vec())];
	if generate_mipmaps && (width > 1 || height > 1) {
		let (mut w, mut h) = (width, height);
		while w > 1 || h > 1 {
			let nw = (w / 2).max(1);
			let nh = (h / 2).max(1);
			let prev = &rgba_mips.last().unwrap().2;
			let mut next = vec![0u8; (nw * nh * 4) as usize];

			for y in 0..nh {
				for x in 0..nw {
					let sx0 = (x * 2).min(w - 1);
					let sx1 = (x * 2 + 1).min(w - 1);
					let sy0 = (y * 2).min(h - 1);
					let sy1 = (y * 2 + 1).min(h - 1);

					let i00 = ((sy0 * w + sx0) * 4) as usize;
					let i10 = ((sy0 * w + sx1) * 4) as usize;
					let i01 = ((sy1 * w + sx0) * 4) as usize;
					let i11 = ((sy1 * w + sx1) * 4) as usize;
					let dst = ((y * nw + x) * 4) as usize;

					for c in 0..4 {
						let sum = prev[i00 + c] as u16 + prev[i10 + c] as u16 + prev[i01 + c] as u16 + prev[i11 + c] as u16;
						next[dst + c] = (sum / 4) as u8;
					}
				}
			}

			rgba_mips.push((nw, nh, next));
			w = nw;
			h = nh;
		}
	}

	// İstenen hedefe göre blok sıkıştırma uygula (compress feature aktifse)
	#[cfg(feature = "compress")]
	match compression {
		TextureCompression::Bc7 => {
			let format = if srgb { TextureFormat::Bc7Srgb } else { TextureFormat::Bc7Unorm };
			let compressed: Vec<Vec<u8>> = rgba_mips.iter().map(|(w, h, data)| compress_rgba_bc7(*w, *h, data)).collect();
			let refs: Vec<&[u8]> = compressed.iter().map(Vec::as_slice).collect();
			return writer.add_texture(name, width, height, format, &refs);
		}
		TextureCompression::Astc4x4 => {
			let format = if srgb {
				TextureFormat::Astc4x4Srgb
			} else {
				TextureFormat::Astc4x4Unorm
			};
			let compressed: Vec<Vec<u8>> = rgba_mips
				.iter()
				.map(|(w, h, data)| compress_rgba_astc4x4(*w, *h, data, srgb))
				.collect();
			let refs: Vec<&[u8]> = compressed.iter().map(Vec::as_slice).collect();
			return writer.add_texture(name, width, height, format, &refs);
		}
		TextureCompression::None => {}
	}

	#[cfg(not(feature = "compress"))]
	let _ = compression;

	let format = if srgb {
		TextureFormat::Rgba8Srgb
	} else {
		TextureFormat::Rgba8Unorm
	};
	let refs: Vec<&[u8]> = rgba_mips.iter().map(|(_, _, b)| b.as_slice()).collect();
	writer.add_texture(name, width, height, format, &refs)
}

#[cfg(feature = "compress")]
pub(super) fn pad_rgba_to_multiple_of_4(width: u32, height: u32, rgba: &[u8]) -> (u32, u32, std::borrow::Cow<'_, [u8]>) {
	let pw = width.div_ceil(4) * 4;
	let ph = height.div_ceil(4) * 4;
	if pw == width && ph == height {
		return (pw, ph, std::borrow::Cow::Borrowed(rgba));
	}
	let mut out = vec![0u8; (pw * ph * 4) as usize];
	for y in 0..ph {
		let sy = y.min(height - 1);
		for x in 0..pw {
			let sx = x.min(width - 1);
			let src = ((sy * width + sx) * 4) as usize;
			let dst = ((y * pw + x) * 4) as usize;
			out[dst..dst + 4].copy_from_slice(&rgba[src..src + 4]);
		}
	}
	(pw, ph, std::borrow::Cow::Owned(out))
}

#[cfg(feature = "compress")]
pub(super) fn compress_rgba_bc7(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
	let (pw, ph, padded) = pad_rgba_to_multiple_of_4(width, height, rgba);
	let surface = intel_tex_2::RgbaSurface {
		data: padded.as_ref(),
		width: pw,
		height: ph,
		stride: pw * 4,
	};
	intel_tex_2::bc7::compress_blocks(&intel_tex_2::bc7::alpha_ultra_fast_settings(), &surface)
}

#[cfg(feature = "compress")]
pub(super) fn compress_rgba_astc4x4(width: u32, height: u32, rgba: &[u8], srgb: bool) -> Vec<u8> {
	let profile = if srgb {
		ctt_astcenc::Profile::LdrSrgb
	} else {
		ctt_astcenc::Profile::Ldr
	};
	let config = ctt_astcenc::config_init(profile, 4, 4, 1, ctt_astcenc::Preset::Fast, ctt_astcenc::Flags::USE_DECODE_UNORM8)
		.expect("astcenc config_init failed");
	let mut ctx = ctt_astcenc::Context::new(&config).expect("astcenc context creation failed");

	let mut slice_ptr = rgba.as_ptr() as *mut std::ffi::c_void;
	let mut img = ctt_astcenc::bindings::astcenc_image {
		dim_x: width,
		dim_y: height,
		dim_z: 1,
		data_type: ctt_astcenc::bindings::astcenc_type_ASTCENC_TYPE_U8,
		data: &mut slice_ptr as *mut *mut std::ffi::c_void,
	};

	let blocks_x = width.div_ceil(4) as usize;
	let blocks_y = height.div_ceil(4) as usize;
	let mut out = vec![0u8; blocks_x * blocks_y * 16];

	ctx
		.compress(&mut img, ctt_astcenc::Swizzle::default(), &mut out)
		.expect("astcenc compress failed");
	out
}


// Sıkıştırma Yardımcıları

pub(super) fn encode_oct_snorm16(v: [f32; 3]) -> [i16; 2] {
	let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
	let (x, y, z) = if len > 1e-6 {
		(v[0] / len, v[1] / len, v[2] / len)
	} else {
		(0.0, 1.0, 0.0)
	};

	let l1 = x.abs() + y.abs() + z.abs();
	let mut ox = x / l1;
	let mut oy = y / l1;

	if z < 0.0 {
		let old_x = ox;
		ox = (1.0 - oy.abs()) * if old_x >= 0.0 { 1.0 } else { -1.0 };
		oy = (1.0 - old_x.abs()) * if oy >= 0.0 { 1.0 } else { -1.0 };
	}

	[
		(ox.clamp(-1.0, 1.0) * 32767.0).round() as i16,
		(oy.clamp(-1.0, 1.0) * 32767.0).round() as i16,
	]
}

pub(super) fn build_orm_rgba8(occ_img: Option<&gltf::image::Data>, mr_img: Option<&gltf::image::Data>) -> (u32, u32, Vec<u8>) {
	let primary = mr_img.or(occ_img).expect("at least one of occ_img or mr_img must be Some");
	let (w, h) = (primary.width, primary.height);
	let pixel_count = (w as usize) * (h as usize);

	let occ_rgba = occ_img.map(gltf_image_to_rgba8);
	let mr_rgba = mr_img.map(gltf_image_to_rgba8);

	let mut out = Vec::with_capacity(pixel_count * 4);
	for i in 0..pixel_count {
		let r = occ_rgba
			.as_ref()
			.and_then(|buf| {
				if occ_img.is_some_and(|o| o.width == w && o.height == h) {
					buf.get(i * 4).copied()
				} else {
					let o = occ_img?;
					let x = (i % w as usize) * (o.width as usize) / (w as usize);
					let y = (i / w as usize) * (o.height as usize) / (h as usize);
					buf.get((y * o.width as usize + x) * 4).copied()
				}
			})
			.unwrap_or(255);
		let g = mr_rgba.as_ref().and_then(|buf| buf.get(i * 4 + 1).copied()).unwrap_or(255);
		let b = mr_rgba.as_ref().and_then(|buf| buf.get(i * 4 + 2).copied()).unwrap_or(255);
		out.extend_from_slice(&[r, g, b, 255]);
	}
	(w, h, out)
}

pub(super) fn compute_tangents(positions: &[[f32; 3]], normals: &[[f32; 3]], uvs: &[[f32; 2]], indices: &[u32]) -> Vec<[f32; 4]> {
	let n_verts = positions.len();
	let mut tan_acc = vec![[0.0f32; 3]; n_verts];

	for tri in indices.as_chunks::<3>().0 {
		let (i0, i1, i2) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
		if i0 >= n_verts || i1 >= n_verts || i2 >= n_verts {
			continue;
		}
		let p0 = positions[i0];
		let p1 = positions[i1];
		let p2 = positions[i2];
		let uv0 = uvs[i0];
		let uv1 = uvs[i1];
		let uv2 = uvs[i2];

		let e1 = [p1[0] - p0[0], p1[1] - p0[1], p1[2] - p0[2]];
		let e2 = [p2[0] - p0[0], p2[1] - p0[1], p2[2] - p0[2]];
		let duv1 = [uv1[0] - uv0[0], uv1[1] - uv0[1]];
		let duv2 = [uv2[0] - uv0[0], uv2[1] - uv0[1]];

		let det = duv1[0] * duv2[1] - duv2[0] * duv1[1];
		if det.abs() < 1e-8 {
			continue;
		}
		let inv_det = 1.0 / det;
		let t = [
			inv_det * (duv2[1] * e1[0] - duv1[1] * e2[0]),
			inv_det * (duv2[1] * e1[1] - duv1[1] * e2[1]),
			inv_det * (duv2[1] * e1[2] - duv1[1] * e2[2]),
		];

		for idx in [i0, i1, i2] {
			tan_acc[idx][0] += t[0];
			tan_acc[idx][1] += t[1];
			tan_acc[idx][2] += t[2];
		}
	}

	(0..n_verts)
		.map(|i| {
			let n = normals[i];
			let t = tan_acc[i];
			// Gram-Schmidt orthogonalization: T' = normalize(T - N * dot(N, T))
			let ndt = n[0] * t[0] + n[1] * t[1] + n[2] * t[2];
			let ox = t[0] - n[0] * ndt;
			let oy = t[1] - n[1] * ndt;
			let oz = t[2] - n[2] * ndt;
			let len = (ox * ox + oy * oy + oz * oz).sqrt();
			if len > 1e-6 {
				[ox / len, oy / len, oz / len, 1.0]
			} else {
				fallback_tangent(n)
			}
		})
		.collect()
}

pub(super) fn fallback_tangent(n: [f32; 3]) -> [f32; 4] {
	let up = if n[1].abs() < 0.999 { [0.0, 1.0, 0.0] } else { [1.0, 0.0, 0.0] };
	// cross(up, n)
	let tx = up[1] * n[2] - up[2] * n[1];
	let ty = up[2] * n[0] - up[0] * n[2];
	let tz = up[0] * n[1] - up[1] * n[0];
	let len = (tx * tx + ty * ty + tz * tz).sqrt().max(1e-6);
	[tx / len, ty / len, tz / len, 1.0]
}

pub(super) fn pack_weights_u8(w: [f32; 4]) -> [u8; 4] {
	let sum = w[0] + w[1] + w[2] + w[3];
	if sum <= 1e-6 {
		return [255, 0, 0, 0];
	}
	[
		((w[0] / sum).clamp(0.0, 1.0) * 255.0).round() as u8,
		((w[1] / sum).clamp(0.0, 1.0) * 255.0).round() as u8,
		((w[2] / sum).clamp(0.0, 1.0) * 255.0).round() as u8,
		((w[3] / sum).clamp(0.0, 1.0) * 255.0).round() as u8,
	]
}

/// Converts a finite f32 value to IEEE-754 binary16 (half-float) bits.
pub(super) fn f32_to_f16(value: f32) -> u16 {
	let clamped = if value.is_finite() { value.clamp(-65504.0, 65504.0) } else { 0.0 };
	let bits = clamped.to_bits();
	let sign = ((bits >> 16) & 0x8000) as u16;
	let exp = ((bits >> 23) & 0xFF) as i32 - 127;
	let frac = bits & 0x007F_FFFF;

	if exp < -24 {
		return sign;
	}
	if exp < -14 {
		let shift = (-14 - exp) as u32;
		let sub = (frac | 0x0080_0000) >> (shift + 13);
		return sign | (sub as u16);
	}
	if exp > 15 {
		return sign | 0x7BFF;
	}
	let h_exp = ((exp + 15) as u16) << 10;
	let h_frac = (frac >> 13) as u16;
	sign | h_exp | h_frac
}

/// Cooks a plain image file into a single sRGB RGBA8 (optionally block-compressed) texture.
pub(super) fn cook_image(
	path: &Path,
	generate_mipmaps: bool,
	compression: TextureCompression,
	writer: &mut MAssetWriter,
) -> Result<u32, RawAssetError> {
	let rgba = image::open(path)
		.map_err(|e| RawAssetError::Image(format!("{}: {e}", path.display())))?
		.to_rgba8();
	let (w, h) = rgba.dimensions();
	let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
	Ok(push_rgba_texture(
		writer,
		name,
		w,
		h,
		true,
		rgba.as_raw(),
		generate_mipmaps,
		compression,
	))
}

/// Cooks a Radiance `.hdr` (and in the future `.exr`) environment image into a linear RGBA16F texture inside `.masset`.
pub(super) fn cook_hdri(hdri_path: &Path, name: &str, writer: &mut MAssetWriter) -> Result<u32, RawAssetError> {
	let dyn_img = image::open(hdri_path).map_err(|e| RawAssetError::Image(format!("{}: {e}", hdri_path.display())))?;
	let rgb32 = dyn_img.into_rgb32f();
	let (width, height) = rgb32.dimensions();

	let one_f16 = f32_to_f16(1.0).to_le_bytes();
	let mut rgba16_bytes = Vec::with_capacity((width as usize) * (height as usize) * 8);
	for px in rgb32.pixels() {
		let r = f32_to_f16(px.0[0].max(0.0)).to_le_bytes();
		let g = f32_to_f16(px.0[1].max(0.0)).to_le_bytes();
		let b = f32_to_f16(px.0[2].max(0.0)).to_le_bytes();
		rgba16_bytes.extend_from_slice(&r);
		rgba16_bytes.extend_from_slice(&g);
		rgba16_bytes.extend_from_slice(&b);
		rgba16_bytes.extend_from_slice(&one_f16);
	}

	let tex_id = writer.add_texture(name, width, height, TextureFormat::Rgba16F, &[&rgba16_bytes]);
	Ok(tex_id)
}
