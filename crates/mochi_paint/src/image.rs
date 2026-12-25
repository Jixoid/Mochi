// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::collections::HashMap;
use std::path::Path;

use crate::Grid;


/// Red, green, blue and alpha, as in the file. An empty pixel is four zeros.
pub type Color = [u8; 4];
pub type Pixels = Grid<Color>;

pub fn load(path: &Path) -> Result<Pixels, String> {
	let image = image::open(path).map_err(|e| format!("{}: {e}", path.display()))?.into_rgba8();
	let (width, height) = image.dimensions();
	Pixels::from_cells(width, height, image.into_raw().as_chunks::<4>().0.to_vec()).ok_or_else(|| "broken image".to_string())
}

/// The bytes of a PNG file.
pub fn save_bytes(pixels: &Pixels) -> Result<Vec<u8>, String> {
	let mut out = std::io::Cursor::new(Vec::new());
	let raw = pixels.cells().as_flattened();
	image::write_buffer_with_format(&mut out, raw, pixels.width(), pixels.height(), image::ExtendedColorType::Rgba8, image::ImageFormat::Png)
		.map_err(|e| e.to_string())?;
	Ok(out.into_inner())
}

/// `#rgb`, `#rrggbb` or `#rrggbbaa`; `clear` is an empty pixel.
pub fn parse_color(text: &str) -> Option<Color> {
	let text = text.trim();
	if text.eq_ignore_ascii_case("clear") {
		return Some([0; 4]);
	}
	let hex = text.strip_prefix('#').unwrap_or(text);
	let full: String = if hex.len() == 3 { hex.chars().flat_map(|c| [c, c]).collect() } else { hex.to_string() };
	if !matches!(full.len(), 6 | 8) || !full.chars().all(|c| c.is_ascii_hexdigit()) {
		return None;
	}
	let part = |i: usize| full.get(i * 2..i * 2 + 2).map_or(Some(255), |p| u8::from_str_radix(p, 16).ok());
	Some([part(0)?, part(1)?, part(2)?, part(3)?])
}

/// The colors of an image, the most used first.
pub fn palette(pixels: &Pixels, most: usize) -> Vec<Color> {
	let mut count: HashMap<Color, usize> = HashMap::new();
	for color in pixels.cells().iter().filter(|c| c[3] > 0) {
		*count.entry(*color).or_default() += 1;
	}
	let mut colors: Vec<_> = count.into_iter().collect();
	colors.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
	colors.into_iter().take(most).map(|(color, _)| color).collect()
}

/// Draws around what is opaque.
pub fn outline(pixels: &mut Pixels, color: Color) {
	let old = pixels.clone();
	let solid = |x: i32, y: i32| old.get([x, y]).is_some_and(|c| c[3] > 0);
	pixels.each(old.all(), |[x, y], pixel| {
		if pixel[3] == 0 && (solid(x - 1, y) || solid(x + 1, y) || solid(x, y - 1) || solid(x, y + 1)) {
			*pixel = color;
		}
	});
}

/// Guesses a normal map (OpenGL style, +Y up) for a sprite: its silhouette is round and its bright parts are higher.
/// `cell` keeps the frames of a sheet apart; `strength` is 1 for a usual sprite.
pub fn normal_map(pixels: &Pixels, cell: Option<[u32; 2]>, strength: f32) -> Pixels {
	const ROUND: i32 = 4;
	let all = pixels.all();
	let frame = |[x, y]: [i32; 2]| match cell {
		Some([w, h]) if w > 0 && h > 0 => [x.div_euclid(w as i32), y.div_euclid(h as i32)],
		_ => [0, 0],
	};
	let solid = |at: [i32; 2], home: [i32; 2]| frame(at) == home && pixels.get(at).is_some_and(|c| c[3] > 127);
	let mut height = Grid::<f32>::new(pixels.width(), pixels.height());
	height.each(all, |at, out| {
		let home = frame(at);
		if !solid(at, home) {
			return;
		}
		// How deep inside of the silhouette, up to ROUND pixels.
		let deep = (1..ROUND).take_while(|&r| (-r..=r).all(|d| [[d, -r], [d, r], [-r, d], [r, d]].iter().all(|o| solid([at[0] + o[0], at[1] + o[1]], home)))).count();
		let [r, g, b, _] = pixels.get(at).unwrap_or_default().map(f32::from);
		let light = (0.299 * r + 0.587 * g + 0.114 * b) / 255.0;
		let round = (deep as f32 + 0.5) / ROUND as f32;
		*out = (round * (2.0 - round)) * 1.6 + light * 1.2;
	});
	let mut out = Pixels::new(pixels.width(), pixels.height());
	out.each(all, |at, normal| {
		let home = frame(at);
		if !solid(at, home) {
			*normal = [128, 128, 255, 0];
			return;
		}
		let here = height.get(at).unwrap_or_default();
		let beside = |dx: i32, dy: i32| {
			let p = [at[0] + dx, at[1] + dy];
			if solid(p, home) { height.get(p).unwrap_or(here) } else { here - 0.8 }
		};
		let x = (beside(-1, 0) - beside(1, 0)) * 0.5 * strength;
		let y = (beside(0, 1) - beside(0, -1)) * 0.5 * strength;
		let length = (x * x + y * y + 1.0).sqrt();
		let byte = |v: f32| ((v / length * 0.5 + 0.5) * 255.0).round() as u8;
		*normal = [byte(x), byte(y), byte(1.0), 255];
	});
	out
}


#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn colors_are_read() {
		assert_eq!(parse_color("#f80"), Some([255, 136, 0, 255]));
		assert_eq!(parse_color("10203040"), Some([16, 32, 48, 64]));
		assert_eq!(parse_color("clear"), Some([0; 4]));
		assert_eq!((parse_color("#12"), parse_color("#ggg")), (None, None));
	}

	#[test]
	fn normals_lean_away_from_the_middle() {
		let mut p = Pixels::new(20, 10);
		p.rect(crate::Area::new([1, 1], [8, 8]), true, [200, 200, 200, 255]);
		p.rect(crate::Area::new([10, 0], [19, 9]), true, [200, 200, 200, 255]);
		let n = normal_map(&p, Some([10, 10]), 1.0);
		let at = |x, y| n.get([x, y]).unwrap();
		assert_eq!(at(0, 0)[3], 0);
		assert!(at(1, 4)[0] < 110 && at(8, 4)[0] > 145, "left and right edges lean left and right");
		assert!(at(4, 1)[1] > 145 && at(4, 8)[1] < 110, "the top leans up");
		assert!(at(10, 5)[0] < 110, "the next frame has its own edge");
	}

	#[test]
	fn an_image_is_read_back_as_written() {
		let mut p = Pixels::new(3, 2);
		p.set([2, 1], [1, 2, 3, 200]);
		let path = std::env::temp_dir().join(format!("mochi_paint_{}.png", std::process::id()));
		std::fs::write(&path, save_bytes(&p).unwrap()).unwrap();
		assert_eq!(load(&path).unwrap(), p);
		std::fs::remove_file(path).unwrap();
	}
}
