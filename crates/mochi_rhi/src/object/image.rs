/*
	This file is part of QAOS

	This file is licensed under the GNU General Public License version 3 (GPL3).

	You should have received a copy of the GNU General Public License
	along with QAOS. If not, see <https://www.gnu.org/licenses/>.

	Copyright (c) 2025-2026 by Kadir Aydın.
*/


use std::debug_assert_matches;

use crate::{AllocationCreate, AllocationLocation, Allocator, AsAny, Format, ImageTiling, ImageUsage, MsaaSamples};


/// Image2 Object
pub trait Image2: AsAny + Send + Sync {
	fn builder(width: u32, height: u32, format: Format) -> Image2Builder
	where
		Self: Sized,
	{
		Image2Builder::new(width, height, format)
	}


	fn extent(&self) -> (u32, u32);
	fn format(&self) -> Format;
}


/// Image2 Builder
pub struct Image2Builder {
	pub width: u32,
	pub height: u32,
	pub format: Format,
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
			format,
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
