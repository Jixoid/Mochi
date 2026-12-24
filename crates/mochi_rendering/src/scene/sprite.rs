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

/// A flat image on the entity's XY plane. It is not lit. Sprites are drawn by `layer`, then by `order`, then from the
/// farthest to the nearest, and 3D objects in front of them hide them.
#[derive(Component, Clone, Debug, PartialEq)]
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
