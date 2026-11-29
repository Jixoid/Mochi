/*
	This file is part of QAOS

	This file is licensed under the GNU General Public License version 3 (GPL3).

	You should have received a copy of the GNU General Public License
	along with QAOS. If not, see <https://www.gnu.org/licenses/>.

	Copyright (c) 2025-2026 by Kadir Aydın.
*/


use crate::{Allocator, AsAny, Format, Image2};


/// Image2 View Object
pub trait View2: AsAny + Send + Sync {
	fn new(image: &dyn Image2, format: Format) -> View2Builder<'_>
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
}

impl<'a> View2Builder<'a> {
	pub fn new(image: &'a dyn Image2, format: Format) -> Self {
		Self { image, format }
	}

	pub fn build(self, alloca: &dyn Allocator) -> Box<dyn View2> {
		alloca.alloc_view2(self)
	}
}
