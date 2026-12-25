// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use mochi_ecs::Component;
use mochi_reflect::Reflect;


#[derive(Reflect, Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum SpriteFilter {
	/// Smooth between pixels.
	#[default]
	Linear,
	/// Hard pixels, for pixel art.
	Nearest,
}

/// A flat image on the entity's XY plane. Lights only change it if the entity has a [`LitSprite`] too. Sprites are drawn by `layer`, then by `order`, then from the
/// farthest to the nearest, and 3D objects in front of them hide them.
#[derive(Component, Clone, Debug, PartialEq)]
#[component(category = "2D")]
pub struct Sprite {
	/// Without an image the sprite is a rectangle of its color.
	#[reflect(asset = "texture")]
	pub texture: String,
	/// The part of the image that is shown, in pixels from its top left: x, y, width, height. All of it if the width or
	/// the height is 0.
	pub region: [f32; 4],
	/// Width and height in world units. If one is 0, it follows from the shape of the image.
	pub size: [f32; 2],
	/// The point of the sprite that is at the entity, from (0, 0) at the bottom left to (1, 1) at the top right.
	pub pivot: [f32; 2],
	/// Multiplies the image. Values above 1 glow with bloom.
	#[reflect(color)]
	pub color: [f32; 4],
	pub flip_x: bool,
	pub flip_y: bool,
	/// Sprites of a higher layer are drawn over those of a lower one.
	pub layer: i32,
	/// Like `layer`, among the sprites of one layer.
	pub order: i32,
	pub filter: SpriteFilter,
	pub visible: bool,
}

impl Default for Sprite {
	fn default() -> Self {
		Self {
			texture: String::new(),
			region: [0.0; 4],
			size: [1.0, 0.0],
			pivot: [0.5, 0.5],
			color: [1.0; 4],
			flip_x: false,
			flip_y: false,
			layer: 0,
			order: 0,
			filter: SpriteFilter::Linear,
			visible: true,
		}
	}
}

/// Lets the lights of the scene fall on the [`Sprite`] of the entity. With [`SpriteFilter::Nearest`], light has the same
/// hard pixels as the image.
#[derive(Component, Clone, Debug, PartialEq)]
#[component(category = "2D")]
pub struct LitSprite {
	/// Which way each pixel of the image faces: red to the right, green up, blue out of the image. Laid out like
	/// [`Sprite::texture`], as are the other maps.
	#[reflect(asset = "texture")]
	pub normal_map: String,
	/// Occlusion in red, roughness in green and metallic in blue; multiplies `roughness` and `metallic`.
	#[reflect(asset = "texture")]
	pub surface_map: String,
	/// What glows by itself, also in the dark.
	#[reflect(asset = "texture")]
	pub emissive_map: String,
	/// Multiplies `emissive_map`. Values above 1 glow with bloom.
	pub emissive: f32,
	/// Without a normal map, how round the edges of the image's shape are lit. 0 is flat.
	#[reflect(range(0.0, 1.0))]
	pub volume: f32,
	#[reflect(range(0.0, 1.0))]
	pub roughness: f32,
	#[reflect(range(0.0, 1.0))]
	pub metallic: f32,
	/// Steps of light between dark and full brightness, as if shaded by hand. 0 is smooth.
	pub tones: u32,
	/// Breaks up the edges between the steps of `tones` with a pattern of pixels.
	#[reflect(range(0.0, 1.0))]
	pub dither: f32,
	/// An image with one color in each pixel of a row. The lit sprite only has these colors.
	#[reflect(asset = "texture")]
	pub palette: String,
	/// Whether the image keeps the light of shadow-casting lights from what is behind it.
	pub cast_shadows: bool,
}

impl Default for LitSprite {
	fn default() -> Self {
		Self {
			normal_map: String::new(),
			surface_map: String::new(),
			emissive_map: String::new(),
			emissive: 1.0,
			volume: 0.0,
			roughness: 0.8,
			metallic: 0.0,
			tones: 0,
			dither: 0.0,
			palette: String::new(),
			cast_shadows: false,
		}
	}
}

impl LitSprite {
	/// The images, in the order of [`LitSpriteTextures::ids`], and whether they hold colors.
	pub fn images(&self) -> [(&str, bool); 4] {
		[(&self.normal_map, false), (&self.surface_map, false), (&self.emissive_map, true), (&self.palette, true)]
	}
}

/// The loaded images of a [`LitSprite`], added by the asset manager.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LitSpriteTextures {
	/// The [`LitSprite::images`] these were loaded for.
	pub paths: [String; 4],
	/// `None` if there is no image, or it could not be loaded.
	pub ids: [Option<u32>; 4],
	pub palette_size: u32,
}

/// The loaded image of a [`Sprite`], added by the asset manager.
#[derive(Clone, Debug, PartialEq)]
pub struct SpriteTexture {
	/// The [`Sprite::texture`] this was loaded for.
	pub path: String,
	/// `None` if it could not be loaded.
	pub texture_id: Option<u32>,
	pub width: u32,
	pub height: u32,
}

impl Sprite {
	pub fn new(texture: impl Into<String>) -> Self {
		Self {
			texture: texture.into(),
			..Self::default()
		}
	}

	/// Width and height in world units with its loaded image; a sprite without an image has its `size`.
	pub fn shown_size(&self, texture: Option<&SpriteTexture>) -> [f32; 2] {
		let [_, _, w, h] = texture.map_or([1.0; 4], |t| self.pixels(t.width as f32, t.height as f32));
		self.world_size(w.max(1.0), h.max(1.0))
	}

	/// The shown part of an image of `width` x `height` pixels: x, y, width, height.
	pub(crate) fn pixels(&self, width: f32, height: f32) -> [f32; 4] {
		let [_, _, w, h] = self.region;
		if w > 0.0 && h > 0.0 { self.region } else { [0.0, 0.0, width, height] }
	}

	/// Width and height in world units, for a shown part of `width` x `height` pixels.
	pub(crate) fn world_size(&self, width: f32, height: f32) -> [f32; 2] {
		let [w, h] = self.size.map(|v| v.max(0.0));
		match (w > 0.0, h > 0.0) {
			(true, false) => [w, w * height / width],
			(false, true) => [h * width / height, h],
			_ => [w, h],
		}
	}
}
