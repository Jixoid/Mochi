// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::debug_assert_matches;

use crate::{AllocationCreate, AllocationLocation, Allocator, AsAny, Format, ImageCreateFlags, ImageTiling, ImageUsage, MsaaSamples};


/// Image2 Object
pub trait Image2: AsAny + Send + Sync {
	fn builder(width: u32, height: u32, format: Format) -> Image2Builder
	where
		Self: Sized,
	{
		Image2Builder::new(width, height, format)
	}


	fn extent(&self) -> (u32, u32);
	/// The size of a 3D image along z, 1 for others.
	fn depth(&self) -> u32 {
		1
	}
	fn format(&self) -> Format;
	fn mip_levels(&self) -> u32;
	fn array_layers(&self) -> u32;
	fn samples(&self) -> MsaaSamples;
}


/// Image2 Builder
pub struct Image2Builder {
	pub width: u32,
	pub height: u32,
	/// Set for a 3D image.
	pub depth: Option<u32>,
	pub format: Format,
	pub mip_levels: Option<u32>,
	pub array_layers: Option<u32>,
	pub flags: ImageCreateFlags,
	pub usage: Option<ImageUsage>,
	pub tiling: Option<ImageTiling>,
	pub create: Option<AllocationCreate>,
	pub location: Option<AllocationLocation>,
	pub samples: Option<MsaaSamples>,
}

impl Image2Builder {
	pub fn new(width: u32, height: u32, format: Format) -> Self {
		Self {
			width,
			height,
			depth: None,
			format,
			mip_levels: None,
			array_layers: None,
			flags: ImageCreateFlags::empty(),
			usage: None,
			tiling: None,
			create: None,
			location: None,
			samples: None,
		}
	}

	pub fn build(self, alloca: &dyn Allocator) -> Box<dyn Image2> {
		alloca.alloc_image2(self)
	}


	pub fn mip_levels(mut self, mip_levels: u32) -> Self {
		debug_assert_matches!(self.mip_levels, None);
		self.mip_levels = Some(mip_levels.max(1));
		self
	}

	/// Makes a 3D image of this many layers along z. Shaders see it through a [`View2Type::D3`](crate::View2Type) view.
	pub fn volume(mut self, depth: u32) -> Self {
		debug_assert_matches!(self.array_layers, None);
		self.depth = Some(depth.max(1));
		self
	}

	pub fn mip_levels_auto(mut self) -> Self {
		debug_assert_matches!(self.mip_levels, None);
		self.mip_levels = Some(((self.width.max(self.height).max(self.depth.unwrap_or(1)).max(1) as f32).log2().floor() as u32) + 1);
		self
	}

	pub fn array_layers(mut self, array_layers: u32) -> Self {
		debug_assert_matches!(self.array_layers, None);
		self.array_layers = Some(array_layers.max(1));
		self
	}

	pub fn flags(mut self, flags: ImageCreateFlags) -> Self {
		self.flags = flags;
		self
	}

	pub fn cubemap(mut self) -> Self {
		debug_assert_matches!(self.array_layers, None);
		self.array_layers = Some(6);
		self.flags |= ImageCreateFlags::CubeCompatible;
		self
	}

	pub fn usage(mut self, usage: ImageUsage) -> Self {
		debug_assert_matches!(self.usage, None);
		self.usage = Some(usage);
		self
	}

	pub fn tiling(mut self, tiling: ImageTiling) -> Self {
		debug_assert_matches!(self.tiling, None);
		self.tiling = Some(tiling);
		self
	}

	pub fn create(mut self, create: AllocationCreate) -> Self {
		debug_assert_matches!(self.create, None);
		self.create = Some(create);
		self
	}

	pub fn location(mut self, location: AllocationLocation) -> Self {
		debug_assert_matches!(self.location, None);
		self.location = Some(location);
		self
	}

	pub fn samples(mut self, samples: MsaaSamples) -> Self {
		debug_assert_matches!(self.samples, None);
		self.samples = Some(samples);
		self
	}
}
