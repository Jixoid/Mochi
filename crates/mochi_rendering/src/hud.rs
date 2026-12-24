// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::collections::HashMap;
use std::sync::Arc;
use mochi_except::*;
use mochi_rhi::{
	self as rhi, AllocationCreate, AllocationLocation, BufferBuilder, BufferUsage, Format, PipelineGraphics, PipelineGraphicsBuilder,
	PipelineLayout, PipelineLayoutBuilder, PushConstantSlot, TransferTime, UploadBufferBuilder, VT,
};


use crate::hud_font::{GlyphKey, HudFonts, TextStyle};
use crate::shaders::{HUD_FRAG, HUD_VERT};


#[repr(C, align(16))]
#[derive(Copy, Clone, Debug, Default)]
pub struct HudQuad {
	/// Screen-space rectangle `[x, y, w, h]` in pixels (top-left origin).
	pub rect: [f32; 4],
	/// Linear/sRGB RGBA color.
	pub color: [f32; 4],
	/// Rows 0..3 of an 8x8 bitmap glyph (row 0 in bits 0..7, bit 0 = leftmost pixel), the texture of an image, or
	/// where the coverage of a font's glyph begins.
	pub glyph_lo: u32,
	/// Rows 4..7 of an 8x8 bitmap glyph, or the width of a font's glyph.
	pub glyph_hi: u32,
	/// 0 = solid rectangle, 1 = 8x8 bitmap glyph, 2 = image, 3 = glyph of a font.
	pub kind: u32,
	pub _pad: u32,
}

unsafe impl rhi::NoUninit for HudQuad {}

const _: () = {
	assert!(std::mem::size_of::<HudQuad>() == 48);
};


#[repr(C)]
#[derive(Copy, Clone, Debug, Default)]
struct HudPushConstants {
	data_address: u64,
	screen_size: [f32; 2],
	coverage_address: u64,
}

unsafe impl rhi::NoUninit for HudPushConstants {}

const _: () = {
	assert!(std::mem::size_of::<HudPushConstants>() == 24);
};


/// Immediate-mode 2D HUD command buffer cleared at the end of every frame.
#[derive(Default, Clone)]
pub struct HudDraw {
	pub quads: Vec<HudQuad>,
	/// The texture files of the quads that show an image, each with the index of its quad.
	pub images: Vec<(usize, String)>,
	/// The coverage of the glyphs in use, a byte for each of their pixels, row by row.
	pub coverage: Vec<u32>,
	/// Where the coverage of a glyph begins.
	placed: HashMap<GlyphKey, u32>,
}

impl HudDraw {
	pub fn new() -> Self {
		Self::default()
	}

	pub fn clear(&mut self) {
		self.quads.clear();
		self.images.clear();
		self.coverage.clear();
		self.placed.clear();
	}

	pub fn is_empty(&self) -> bool {
		self.quads.is_empty()
	}

	pub fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: [f32; 4]) {
		if w <= 0.0 || h <= 0.0 || color[3] <= 0.0 {
			return;
		}
		self.quads.push(HudQuad {
			rect: [x, y, w, h],
			color,
			glyph_lo: 0,
			glyph_hi: 0,
			kind: 0,
			_pad: 0,
		});
	}

	/// The image file `path`, multiplied by `color`.
	pub fn image(&mut self, path: &str, x: f32, y: f32, w: f32, h: f32, color: [f32; 4]) {
		if w <= 0.0 || h <= 0.0 || color[3] <= 0.0 {
			return;
		}
		self.images.push((self.quads.len(), path.to_string()));
		self.quads.push(HudQuad { rect: [x, y, w, h], color, kind: 2, ..HudQuad::default() });
	}

	/// Adds what `other` draws on top. `texture` gives the texture of an image file; an image without one is left out.
	pub fn append(&mut self, mut other: Self, mut texture: impl FnMut(&str) -> Option<u32>) {
		for (index, path) in &other.images {
			let quad = &mut other.quads[*index];
			match texture(path) {
				Some(id) => quad.glyph_lo = id,
				None => (quad.kind, quad.color) = (0, [0.0; 4]),
			}
		}
		let base = self.coverage.len() as u32;
		for quad in other.quads.iter_mut().filter(|q| q.kind == 3) {
			quad.glyph_lo += base;
		}
		self.coverage.append(&mut other.coverage);
		self.quads.append(&mut other.quads);
	}

	pub fn rect_outline(&mut self, x: f32, y: f32, w: f32, h: f32, thickness: f32, color: [f32; 4]) {
		let t = thickness.max(1.0);
		self.rect(x, y, w, t, color);
		self.rect(x, y + h - t, w, t, color);
		self.rect(x, y + t, t, (h - 2.0 * t).max(0.0), color);
		self.rect(x + w - t, y + t, t, (h - 2.0 * t).max(0.0), color);
	}

	/// Draws crisp 8x8 bitmap text at `(x, y)` with `scale` pixels per texel.
	pub fn text(&mut self, x: f32, y: f32, scale: f32, color: [f32; 4], text: &str) {
		if scale <= 0.0 || color[3] <= 0.0 || text.is_empty() {
			return;
		}
		let glyph_size = 8.0 * scale;
		let advance = 8.0 * scale;
		let line_h = 10.0 * scale;
		let mut cx = x;
		let mut cy = y;

		for ch in text.chars() {
			if ch == '\n' {
				cx = x;
				cy += line_h;
				continue;
			}
			if ch == ' ' {
				cx += advance;
				continue;
			}
			let (lo, hi) = glyph_bits(ch);
			if lo != 0 || hi != 0 {
				self.quads.push(HudQuad {
					rect: [cx, cy, glyph_size, glyph_size],
					color,
					glyph_lo: lo,
					glyph_hi: hi,
					kind: 1,
					_pad: 0,
				});
			}
			cx += advance;
		}
	}

	/// Writes `text` with a font, its first line below `y`.
	pub fn write(&mut self, fonts: &mut HudFonts, x: f32, y: f32, style: TextStyle, color: [f32; 4], text: &str) {
		if color[3] <= 0.0 {
			return;
		}
		let Self { quads, coverage, placed, .. } = self;
		fonts.layout(style, text, |key, glyph, dx, dy| {
			let begin = *placed.entry(key).or_insert_with(|| {
				let begin = coverage.len() as u32;
				coverage.extend(glyph.coverage.chunks(4).map(|c| c.iter().rev().fold(0, |word, &b| word << 8 | b as u32) ));
				begin
			});
			// On whole pixels a glyph is as sharp as it was drawn.
			quads.push(HudQuad {
				rect: [(x + dx).round(), (y + dy).round(), glyph.width as f32, glyph.height as f32],
				color,
				glyph_lo: begin,
				glyph_hi: glyph.width,
				kind: 3,
				_pad: 0,
			});
		});
	}

	/// Draws 8x8 bitmap text with a 1-texel drop shadow for high readability over bright scenes.
	pub fn text_shadow(&mut self, x: f32, y: f32, scale: f32, color: [f32; 4], text: &str) {
		let off = scale.max(1.0);
		self.text(x + off, y + off, scale, [0.0, 0.0, 0.0, color[3] * 0.85], text);
		self.text(x, y, scale, color, text);
	}
}


pub struct HudRenderer {
	layout: Arc<dyn PipelineLayout>,
	pipeline: Option<Arc<dyn PipelineGraphics>>,
	color_format: Format,
	quad_buffers: [Option<Box<dyn rhi::Buffer>>; 2],
	buffer_sizes: [usize; 2],
	quad_counts: [u32; 2],
}

impl HudRenderer {
	pub fn new(pipemng: &dyn rhi::PipelineManager, color_format: Format) -> Self {
		let pc_type = vec![VT::new(std::mem::size_of::<HudPushConstants>() as u64, 4, Format::Undefined, 1)];
		let layout = PipelineLayoutBuilder::new(vec![PushConstantSlot {
			stage: rhi::ShaderStage::Vertex | rhi::ShaderStage::Pixel,
			types: pc_type,
		}])
		.build(pipemng)
		.expect("Failed to create HUD pipeline layout");

		let pipeline = Self::build_pipeline(pipemng, layout.as_ref(), color_format);

		Self {
			layout,
			pipeline,
			color_format,
			quad_buffers: [None, None],
			buffer_sizes: [0, 0],
			quad_counts: [0, 0],
		}
	}

	fn build_pipeline(
		pipemng: &dyn rhi::PipelineManager,
		layout: &dyn PipelineLayout,
		color_format: Format,
	) -> Option<Arc<dyn PipelineGraphics>> {
		if color_format == Format::Undefined {
			return None;
		}
		let vert = HUD_VERT.build(pipemng)
			.expect("Failed to create HUD vert shader");
		let frag = HUD_FRAG.build(pipemng)
			.expect("Failed to create HUD frag shader");

		match PipelineGraphicsBuilder::new(layout, vec![vert.as_ref(), frag.as_ref()])
			.topology(rhi::PrimitiveTopology::TriangleList)
			.color_targets(&[rhi::ColorTargetState::new(color_format, rhi::BlendState::ALPHA_BLEND)])
			.build(pipemng)
		{
			Ok(p) => Some(p),
			Err(e) => {
				mochi_warn!("HudRenderer: pipeline creation failed: {e}");
				None
			}
		}
	}

	pub fn ensure_format(&mut self, pipemng: &dyn rhi::PipelineManager, color_format: Format) {
		if color_format != Format::Undefined && (self.color_format != color_format || self.pipeline.is_none()) {
			self.color_format = color_format;
			self.pipeline = Self::build_pipeline(pipemng, self.layout.as_ref(), color_format);
		}
	}

	pub fn upload(&mut self, alloc: &dyn rhi::Allocator, uploader: &dyn rhi::Uploader, frame: usize, draw: &HudDraw) {
		self.quad_counts[frame] = draw.quads.len() as u32;
		if draw.quads.is_empty() {
			return;
		}
		// The quads, and the coverage of their glyphs after them.
		let bytes = [bytes_of(&draw.quads), bytes_of(&draw.coverage)].concat();
		if self.quad_buffers[frame].is_none() || self.buffer_sizes[frame] < bytes.len() {
			let size = bytes.len().max(8192).next_power_of_two();
			self.quad_buffers[frame] = Some(
				BufferBuilder::new(size as u64)
					.usage(BufferUsage::StorageBuffer | BufferUsage::DeviceAddress)
					.create(AllocationCreate::Mapped)
					.location(AllocationLocation::Auto)
					.build(alloc),
			);
			self.buffer_sizes[frame] = size;
		}
		if let Some(buf) = self.quad_buffers[frame].as_mut() {
			UploadBufferBuilder::new(buf.as_mut(), &bytes)
				.time(TransferTime::Now)
				.upload(uploader);
		}
	}

	pub fn record(&self, pass: &mut dyn rhi::RecordGraphics, width: u32, height: u32, frame: usize) {
		let count = self.quad_counts[frame];
		if count == 0 {
			return;
		}
		let Some(pipe) = &self.pipeline else {
			return;
		};
		let Some(buf) = &self.quad_buffers[frame] else {
			return;
		};

		pass.set_viewport_and_scissor(width, height);
		pass.bind_pipeline(pipe.as_ref());
		let pc = HudPushConstants {
			data_address: buf.address(),
			screen_size: [width as f32, height as f32],
			coverage_address: buf.address() + count as u64 * std::mem::size_of::<HudQuad>() as u64,
		};
		pass.push_constant(rhi::ShaderStage::Vertex | rhi::ShaderStage::Pixel, 0, &pc);
		pass.draw(6, count, 0, 0);
	}
}

fn bytes_of<T: rhi::NoUninit>(values: &[T]) -> &[u8] {
	// SAFETY: `NoUninit` types have no uninitialized bytes.
	unsafe { std::slice::from_raw_parts(values.as_ptr().cast(), std::mem::size_of_val(values)) }
}


// ============================================================================
// Embedded 8x8 Public-Domain Bitmap Font (ASCII 0x20..=0x7E, bit 0 = left)
// ============================================================================

fn glyph_bits(ch: char) -> (u32, u32) {
	// Map lowercase to uppercase for clean, bold retro-FPS HUD legibility,
	// while still supporting all ASCII punctuation and digits.
	let c = ch.to_ascii_uppercase();
	let rows: [u8; 8] = match c {
		' ' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00],
		'!' => [0x18, 0x3C, 0x3C, 0x18, 0x18, 0x00, 0x18, 0x00],
		'"' => [0x36, 0x36, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00],
		'#' => [0x36, 0x36, 0x7F, 0x36, 0x7F, 0x36, 0x36, 0x00],
		'$' => [0x0C, 0x3E, 0x03, 0x1E, 0x30, 0x1F, 0x0C, 0x00],
		'%' => [0x00, 0x63, 0x33, 0x18, 0x0C, 0x66, 0x63, 0x00],
		'&' => [0x1C, 0x36, 0x1C, 0x6E, 0x3B, 0x33, 0x6E, 0x00],
		'\'' => [0x06, 0x06, 0x03, 0x00, 0x00, 0x00, 0x00, 0x00],
		'(' => [0x18, 0x0C, 0x06, 0x06, 0x06, 0x0C, 0x18, 0x00],
		')' => [0x06, 0x0C, 0x18, 0x18, 0x18, 0x0C, 0x06, 0x00],
		'*' => [0x00, 0x66, 0x3C, 0xFF, 0x3C, 0x66, 0x00, 0x00],
		'+' => [0x00, 0x0C, 0x0C, 0x3F, 0x0C, 0x0C, 0x00, 0x00],
		',' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x0C, 0x0C, 0x06],
		'-' => [0x00, 0x00, 0x00, 0x3F, 0x00, 0x00, 0x00, 0x00],
		'.' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x0C, 0x0C, 0x00],
		'/' => [0x60, 0x30, 0x18, 0x0C, 0x06, 0x03, 0x01, 0x00],
		'0' => [0x3E, 0x63, 0x73, 0x7B, 0x6F, 0x67, 0x3E, 0x00],
		'1' => [0x0C, 0x0E, 0x0C, 0x0C, 0x0C, 0x0C, 0x3F, 0x00],
		'2' => [0x1E, 0x33, 0x30, 0x1C, 0x06, 0x33, 0x3F, 0x00],
		'3' => [0x1E, 0x33, 0x30, 0x1C, 0x30, 0x33, 0x1E, 0x00],
		'4' => [0x38, 0x3C, 0x36, 0x33, 0x7F, 0x30, 0x78, 0x00],
		'5' => [0x3F, 0x03, 0x1F, 0x30, 0x30, 0x33, 0x1E, 0x00],
		'6' => [0x1C, 0x06, 0x03, 0x1F, 0x33, 0x33, 0x1E, 0x00],
		'7' => [0x3F, 0x33, 0x30, 0x18, 0x0C, 0x0C, 0x0C, 0x00],
		'8' => [0x1E, 0x33, 0x33, 0x1E, 0x33, 0x33, 0x1E, 0x00],
		'9' => [0x1E, 0x33, 0x33, 0x3E, 0x30, 0x18, 0x0E, 0x00],
		':' => [0x00, 0x0C, 0x0C, 0x00, 0x00, 0x0C, 0x0C, 0x00],
		';' => [0x00, 0x0C, 0x0C, 0x00, 0x00, 0x0C, 0x0C, 0x06],
		'<' => [0x18, 0x0C, 0x06, 0x03, 0x06, 0x0C, 0x18, 0x00],
		'=' => [0x00, 0x00, 0x3F, 0x00, 0x00, 0x3F, 0x00, 0x00],
		'>' => [0x06, 0x0C, 0x18, 0x30, 0x18, 0x0C, 0x06, 0x00],
		'?' => [0x1E, 0x33, 0x30, 0x18, 0x0C, 0x00, 0x0C, 0x00],
		'@' => [0x3E, 0x63, 0x7B, 0x7B, 0x7B, 0x03, 0x1E, 0x00],
		'A' => [0x0C, 0x1E, 0x33, 0x33, 0x3F, 0x33, 0x33, 0x00],
		'B' => [0x3F, 0x66, 0x66, 0x3E, 0x66, 0x66, 0x3F, 0x00],
		'C' => [0x3C, 0x66, 0x03, 0x03, 0x03, 0x66, 0x3C, 0x00],
		'D' => [0x1F, 0x36, 0x66, 0x66, 0x66, 0x36, 0x1F, 0x00],
		'E' => [0x7F, 0x46, 0x16, 0x1E, 0x16, 0x46, 0x7F, 0x00],
		'F' => [0x7F, 0x46, 0x16, 0x1E, 0x16, 0x06, 0x0F, 0x00],
		'G' => [0x3C, 0x66, 0x03, 0x03, 0x73, 0x66, 0x7C, 0x00],
		'H' => [0x33, 0x33, 0x33, 0x3F, 0x33, 0x33, 0x33, 0x00],
		'I' => [0x1E, 0x0C, 0x0C, 0x0C, 0x0C, 0x0C, 0x1E, 0x00],
		'J' => [0x78, 0x30, 0x30, 0x30, 0x33, 0x33, 0x1E, 0x00],
		'K' => [0x67, 0x66, 0x36, 0x1E, 0x36, 0x66, 0x67, 0x00],
		'L' => [0x0F, 0x06, 0x06, 0x06, 0x46, 0x66, 0x7F, 0x00],
		'M' => [0x63, 0x77, 0x7F, 0x7F, 0x6B, 0x63, 0x63, 0x00],
		'N' => [0x63, 0x67, 0x6F, 0x7B, 0x73, 0x63, 0x63, 0x00],
		'O' => [0x1C, 0x36, 0x63, 0x63, 0x63, 0x36, 0x1C, 0x00],
		'P' => [0x3F, 0x66, 0x66, 0x3E, 0x06, 0x06, 0x0F, 0x00],
		'Q' => [0x1E, 0x33, 0x33, 0x33, 0x3B, 0x1E, 0x38, 0x00],
		'R' => [0x3F, 0x66, 0x66, 0x3E, 0x36, 0x66, 0x67, 0x00],
		'S' => [0x1E, 0x33, 0x07, 0x0E, 0x38, 0x33, 0x1E, 0x00],
		'T' => [0x3F, 0x2D, 0x0C, 0x0C, 0x0C, 0x0C, 0x1E, 0x00],
		'U' => [0x33, 0x33, 0x33, 0x33, 0x33, 0x33, 0x3F, 0x00],
		'V' => [0x33, 0x33, 0x33, 0x33, 0x33, 0x1E, 0x0C, 0x00],
		'W' => [0x63, 0x63, 0x63, 0x6B, 0x7F, 0x77, 0x63, 0x00],
		'X' => [0x63, 0x63, 0x36, 0x1C, 0x1C, 0x36, 0x63, 0x00],
		'Y' => [0x33, 0x33, 0x33, 0x1E, 0x0C, 0x0C, 0x1E, 0x00],
		'Z' => [0x7F, 0x63, 0x31, 0x18, 0x4C, 0x66, 0x7F, 0x00],
		'[' => [0x1E, 0x06, 0x06, 0x06, 0x06, 0x06, 0x1E, 0x00],
		'\\' => [0x03, 0x06, 0x0C, 0x18, 0x30, 0x60, 0x40, 0x00],
		']' => [0x1E, 0x18, 0x18, 0x18, 0x18, 0x18, 0x1E, 0x00],
		'^' => [0x08, 0x1C, 0x36, 0x63, 0x00, 0x00, 0x00, 0x00],
		'_' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xFF],
		'|' => [0x18, 0x18, 0x18, 0x00, 0x18, 0x18, 0x18, 0x00],
		_ => [0x3F, 0x33, 0x33, 0x33, 0x33, 0x33, 0x3F, 0x00],
	};

	let lo = (rows[0] as u32) | ((rows[1] as u32) << 8) | ((rows[2] as u32) << 16) | ((rows[3] as u32) << 24);
	let hi = (rows[4] as u32) | ((rows[5] as u32) << 8) | ((rows[6] as u32) << 16) | ((rows[7] as u32) << 24);
	(lo, hi)
}
