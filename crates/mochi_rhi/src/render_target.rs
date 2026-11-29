/*
	This file is part of QAOS

	This file is licensed under the GNU General Public License version 3 (GPL3).

	You should have received a copy of the GNU General Public License
	along with QAOS. If not, see <https://www.gnu.org/licenses/>.

	Copyright (c) 2025-2026 by Kadir Aydın.
*/


use std::debug_assert_matches;

use crate::{AsAny, Format};
use crate::{Image2, View2};
use crate::Device;
use crate::MsaaSamples;


/// Render Target Object
pub trait RenderTarget: AsAny + Send + Sync {
	fn builder<'a>(width: u32, height: u32) -> RenderTargetBuilder<'a>
	where
		Self: Sized,
	{
		RenderTargetBuilder::new(width, height)
	}

	fn color_format(&self) -> Format;
	fn depth_format(&self) -> Format;

	fn without_depth(&self) -> Box<dyn RenderTarget>;
}


/// Render Target Builder
pub struct RenderTargetBuilder<'a> {
	pub width: u32,
	pub height: u32,
	pub color_image: Option<&'a dyn Image2>,
	pub color_view: Option<&'a dyn View2>,
	pub color_format: Option<Format>,
	pub depth_image: Option<&'a dyn Image2>,
	pub depth_view: Option<&'a dyn View2>,
	pub depth_format: Option<Format>,
	pub samples: Option<MsaaSamples>,
	pub msaa_color_image: Option<&'a dyn Image2>,
	pub msaa_color_view: Option<&'a dyn View2>,
	pub msaa_depth_image: Option<&'a dyn Image2>,
	pub msaa_depth_view: Option<&'a dyn View2>,
}

impl<'a> RenderTargetBuilder<'a> {
	pub fn new(width: u32, height: u32) -> Self {
		Self {
			width,
			height,
			color_image: None,
			color_view: None,
			color_format: None,
			msaa_color_image: None,
			msaa_color_view: None,
			depth_image: None,
			depth_view: None,
			depth_format: None,
			msaa_depth_image: None,
			msaa_depth_view: None,
			samples: None,
		}
	}

	pub fn build(self, device: &dyn Device) -> Box<dyn RenderTarget> {
		device.create_render_target(self)
	}


	pub fn color(mut self, image: &'a dyn Image2, view: &'a dyn View2, format: Format) -> Self {
		debug_assert!(self.color_image.is_none());
		debug_assert!(self.color_view.is_none());
		debug_assert_matches!(self.color_format, None);
		self.color_image = Some(image);
		self.color_view = Some(view);
		self.color_format = Some(format);
		self
	}

	pub fn depth(mut self, image: &'a dyn Image2, view: &'a dyn View2, format: Format) -> Self {
		debug_assert!(self.depth_image.is_none());
		debug_assert!(self.depth_view.is_none());
		debug_assert_matches!(self.depth_format, None);
		self.depth_image = Some(image);
		self.depth_view = Some(view);
		self.depth_format = Some(format);
		self
	}

	pub fn samples(mut self, samples: MsaaSamples) -> Self {
		debug_assert_matches!(self.samples, None);
		self.samples = Some(samples);
		self
	}

	pub fn multisample_color(mut self, image: &'a dyn Image2, view: &'a dyn View2) -> Self {
		debug_assert_matches!(self.samples, Some(..));
		debug_assert!(self.msaa_color_image.is_none());
		debug_assert!(self.msaa_color_view.is_none());
		self.msaa_color_image = Some(image);
		self.msaa_color_view = Some(view);
		self
	}

	pub fn multisample_depth(mut self, image: &'a dyn Image2, view: &'a dyn View2) -> Self {
		debug_assert_matches!(self.samples, Some(..));
		debug_assert!(self.msaa_depth_image.is_none());
		debug_assert!(self.msaa_depth_view.is_none());
		self.msaa_depth_image = Some(image);
		self.msaa_depth_view = Some(view);
		self
	}
}
