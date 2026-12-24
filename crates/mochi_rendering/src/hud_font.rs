// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::collections::HashMap;

use mochi_except::*;


static DEFAULT_FONT: &[u8] = include_bytes!("../../../res/fonts/DejaVuSans.ttf");
/// Drawn glyphs that are kept. A text whose size changes smoothly makes new ones all the time.
const MAX_GLYPHS: usize = 4096;


/// A glyph of a font at a size.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct GlyphKey {
	font: u32,
	index: u16,
	size: u32,
}

/// How much of each pixel a glyph covers, and where its box is from the pen on the base line.
pub(crate) struct Glyph {
	pub coverage: Vec<u8>,
	pub width: u32,
	pub height: u32,
	pub left: f32,
	pub top: f32,
}

/// A line of text with the glyphs that show something, each at its pen position.
struct Line {
	glyphs: Vec<(GlyphKey, f32)>,
	width: f32,
}

/// How a text is written.
#[derive(Copy, Clone, Debug)]
pub struct TextStyle<'a> {
	/// A `.ttf` or `.otf` file of the project; empty for the font of the engine.
	pub font: &'a str,
	/// In pixels.
	pub size: f32,
	/// The part of each line that is left of the position: 0 to begin there, 0.5 to be centered, 1 to end there.
	pub align: f32,
}

type ReadFont = Box<dyn Fn(&str) -> Option<Vec<u8>> + Send + Sync>;

/// The fonts of the HUD and their drawn glyphs.
#[derive(Default)]
pub struct HudFonts {
	read: Option<ReadFont>,
	/// The engine's font takes the place of one that can't be loaded.
	by_path: HashMap<String, u32>,
	fonts: Vec<fontdue::Font>,
	glyphs: HashMap<GlyphKey, Glyph>,
}

impl HudFonts {
	pub fn new(read: impl Fn(&str) -> Option<Vec<u8>> + Send + Sync + 'static) -> Self {
		Self { read: Some(Box::new(read)), ..Self::default() }
	}

	fn font(&mut self, path: &str) -> u32 {
		if let Some(&id) = self.by_path.get(path) {
			return id;
		}
		let load = |bytes: &[u8]| fontdue::Font::from_bytes(bytes, fontdue::FontSettings::default());
		let loaded = if path.is_empty() {
			Ok(load(DEFAULT_FONT).expect("the engine's font"))
		} else {
			match self.read.as_ref().and_then(|read| read(path)) {
				Some(bytes) => load(&bytes),
				None => Err("no such file"),
			}
		};
		let id = match loaded {
			Ok(font) => {
				self.fonts.push(font);
				self.fonts.len() as u32 - 1
			}
			Err(e) => {
				mochi_error!("HUD font '{path}': {e}");
				self.font("")
			}
		};
		self.by_path.insert(path.to_string(), id);
		id
	}

	fn lines(&mut self, style: TextStyle, text: &str) -> Vec<Line> {
		let id = self.font(style.font);
		let font = &self.fonts[id as usize];
		let line = |text: &str| {
			let mut line = Line { glyphs: Vec::new(), width: 0.0 };
			let mut last = None;
			for ch in text.chars() {
				let index = font.lookup_glyph_index(ch);
				if let Some(last) = last {
					line.width += font.horizontal_kern_indexed(last, index, style.size).unwrap_or(0.0);
				}
				last = Some(index);
				line.glyphs.push((GlyphKey { font: id, index, size: style.size.to_bits() }, line.width));
				line.width += font.metrics_indexed(index, style.size).advance_width;
			}
			line
		};
		text.lines().map(line).collect()
	}

	/// The base line of the first line from the top of the text, and the distance of two lines.
	fn heights(&mut self, style: TextStyle) -> (f32, f32) {
		let id = self.font(style.font);
		let metrics = self.fonts[id as usize].horizontal_line_metrics(style.size);
		metrics.map_or((style.size, style.size * 1.2), |m| (m.ascent, m.new_line_size))
	}

	/// The width of the longest line of `text`, and the height of all of them.
	pub fn measure(&mut self, style: TextStyle, text: &str) -> (f32, f32) {
		if !valid(style.size) {
			return (0.0, 0.0);
		}
		let lines = self.lines(style, text);
		let width = lines.iter().fold(0.0, |w: f32, line| w.max(line.width));
		(width, lines.len() as f32 * self.heights(style).1)
	}

	/// Calls `draw` with each glyph of `text` that shows something, and its box's top left from the position of the text.
	pub(crate) fn layout(&mut self, style: TextStyle, text: &str, mut draw: impl FnMut(GlyphKey, &Glyph, f32, f32)) {
		if !valid(style.size) {
			return;
		}
		if self.glyphs.len() > MAX_GLYPHS {
			self.glyphs.clear();
		}
		let (ascent, line_height) = self.heights(style);
		for (row, line) in self.lines(style, text).into_iter().enumerate() {
			let base = ascent + row as f32 * line_height;
			for (key, pen) in line.glyphs {
				let fonts = &self.fonts;
				let glyph = self.glyphs.entry(key).or_insert_with(|| {
					let (m, coverage) = fonts[key.font as usize].rasterize_indexed(key.index, style.size);
					Glyph {
						coverage,
						width: m.width as u32,
						height: m.height as u32,
						left: m.xmin as f32,
						top: -(m.ymin as f32 + m.height as f32),
					}
				});
				if !glyph.coverage.is_empty() {
					draw(key, glyph, pen - line.width * style.align + glyph.left, base + glyph.top);
				}
			}
		}
	}
}

/// Glyphs larger than this would take megabytes.
fn valid(size: f32) -> bool {
	size > 0.0 && size <= 1024.0
}


#[cfg(test)]
mod tests {
	use super::*;
	use crate::HudDraw;

	const STYLE: TextStyle = TextStyle { font: "", size: 24.0, align: 0.0 };

	#[test]
	fn lines_are_measured_and_aligned() {
		let mut fonts = HudFonts::default();
		let (short, line) = fonts.measure(STYLE, "iii");
		let (long, two) = fonts.measure(STYLE, "iii\nWWW");
		assert!(long > short * 2.0 && (two - line * 2.0).abs() < 0.01, "{short} {long} {line} {two}");

		let left = |fonts: &mut HudFonts, align| {
			let mut x = f32::MAX;
			fonts.layout(TextStyle { align, ..STYLE }, "WWW", |_, _, at, _| x = x.min(at));
			x
		};
		let begin = left(&mut fonts, 0.0);
		assert!((begin - left(&mut fonts, 1.0) - long).abs() < 0.01);
		assert_eq!(fonts.measure(TextStyle { size: f32::NAN, ..STYLE }, "a"), (0.0, 0.0));
	}

	#[test]
	fn letters_of_turkish_differ_and_a_missing_font_is_the_engines() {
		let mut fonts = HudFonts::new(|_| None);
		let mut keys = Vec::new();
		fonts.layout(STYLE, "ıiİIşsğgçc", |key, _, _, _| keys.push(key.index));
		keys.sort_unstable();
		keys.dedup();
		assert!(keys.len() == 10 && !keys.contains(&0), "{keys:?}");
		assert_eq!(fonts.measure(TextStyle { font: "fonts/none.ttf", ..STYLE }, "abc"), fonts.measure(STYLE, "abc"));
	}

	#[test]
	fn a_glyph_is_stored_once_and_stays_right_when_huds_are_joined() {
		let mut fonts = HudFonts::default();
		let mut draw = HudDraw::new();
		draw.write(&mut fonts, 10.2, 5.0, STYLE, [1.0; 4], "aa b");
		let quads = &draw.quads;
		assert_eq!(quads.len(), 3);
		assert_eq!(quads[0].glyph_lo, quads[1].glyph_lo);
		assert!(quads.iter().all(|q| q.rect.iter().all(|v| v.fract() == 0.0)));

		let mut whole = draw.clone();
		let words = draw.coverage.len() as u32;
		whole.append(draw, |_| None);
		assert_eq!(whole.quads[3].glyph_lo, whole.quads[0].glyph_lo + words);
		assert_eq!(whole.coverage.len() as u32, words * 2);
	}
}
