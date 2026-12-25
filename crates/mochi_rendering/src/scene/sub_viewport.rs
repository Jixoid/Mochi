// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use mochi_ecs::Component;
use mochi_reflect::Reflect;


/// When a [`SubViewport`] draws its image.
#[derive(Reflect, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ViewUpdate {
	#[default]
	Always,
	/// Until the image has settled, and again after [`SubViewport::redraw`].
	Once,
	/// Keeps the image as it is.
	Never,
}

/// Lets the camera of its entity draw into an image instead of the window. Everything that takes a texture can show the
/// image as `view://` and its name.
#[derive(Component, Debug, Clone, PartialEq)]
#[component(category = "Rendering")]
pub struct SubViewport {
	pub name: String,
	/// The size of the image in pixels.
	#[reflect(range(8, 4096))]
	pub width: u32,
	#[reflect(range(8, 4096))]
	pub height: u32,
	pub update: ViewUpdate,
	/// Draws only every n-th frame.
	#[reflect(range(1, 60))]
	pub every: u32,
	#[reflect(skip)]
	redraws: u32,
}

impl Default for SubViewport {
	fn default() -> Self {
		Self { name: String::new(), width: 512, height: 512, update: ViewUpdate::Always, every: 1, redraws: 0 }
	}
}

impl SubViewport {
	pub fn new(name: impl Into<String>, width: u32, height: u32) -> Self {
		Self { name: name.into(), width, height, ..Default::default() }
	}

	/// Draws the image anew with [`ViewUpdate::Once`].
	pub fn redraw(&mut self) {
		self.redraws = self.redraws.wrapping_add(1);
	}

	pub(crate) fn redraws(&self) -> u32 {
		self.redraws
	}
}
