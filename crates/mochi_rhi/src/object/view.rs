// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use std::debug_assert_matches;

use crate::{Allocator, AsAny, Format, Image2, ImageAspect, ImageSubresourceRange, View2Type};


/// Image2 View Object
pub trait View2: AsAny + Send + Sync {
	fn builder(image: &dyn Image2, format: Format) -> View2Builder<'_>
	where
		Self: Sized,
	{
		View2Builder::new(image, format)
	}
}


/// Image2 View Builder
pub struct View2Builder<'a> {
	pub image: &'a dyn Image2,
	pub format: Format,
	pub view_type: Option<View2Type>,
	pub range: Option<ImageSubresourceRange>,
	pub aspect: Option<ImageAspect>,
}

impl<'a> View2Builder<'a> {
	pub fn new(image: &'a dyn Image2, format: Format) -> Self {
		Self {
			image,
			format,
			view_type: None,
			range: None,
			aspect: None,
		}
	}

	pub fn build(self, alloca: &dyn Allocator) -> Box<dyn View2> {
		alloca.alloc_view2(self)
	}


	pub fn view_type(mut self, view_type: View2Type) -> Self {
		debug_assert_matches!(self.view_type, None);
		self.view_type = Some(view_type);
		self
	}

	pub fn mip_range(mut self, base: u32, count: Option<u32>) -> Self {
		self.range.get_or_insert_default().base_mip_level = base;
		self.range.get_or_insert_default().level_count = count;
		self
	}

	pub fn layer_range(mut self, base: u32, count: Option<u32>) -> Self {
		self.range.get_or_insert_default().base_array_layer = base;
		self.range.get_or_insert_default().layer_count = count;
		self
	}

	pub fn range(mut self, range: ImageSubresourceRange) -> Self {
		debug_assert_matches!(self.range, None);
		self.range = Some(range);
		self
	}

	pub fn aspect(mut self, aspect: ImageAspect) -> Self {
		debug_assert_matches!(self.aspect, None);
		self.aspect = Some(aspect);
		self
	}
}
