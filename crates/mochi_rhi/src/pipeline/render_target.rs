// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use std::debug_assert_matches;

use crate::{AsAny, ColorAttachment, DepthAttachment, Format};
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

	fn extent(&self) -> (u32, u32);
	fn samples(&self) -> MsaaSamples;
	fn color_formats(&self) -> Vec<Format>;
	fn depth_format(&self) -> Option<Format>;

	fn without_depth(&self) -> Box<dyn RenderTarget>;
	fn clear_color(&self, color: [f32; 4]) -> Box<dyn RenderTarget>;
	fn preserve_color(&self) -> Box<dyn RenderTarget>;
}


/// Render Target Builder
pub struct RenderTargetBuilder<'a> {
	pub width: u32,
	pub height: u32,
	pub samples: Option<MsaaSamples>,
	pub colors: Option<Vec<ColorAttachment<'a>>>,
	pub depth: Option<DepthAttachment<'a>>,
}

impl<'a> RenderTargetBuilder<'a> {
	pub fn new(width: u32, height: u32) -> Self {
		Self {
			width,
			height,
			samples: None,
			colors: None,
			depth: None,
		}
	}

	pub fn build(self, device: &dyn Device) -> Box<dyn RenderTarget> {
		device.create_render_target(self)
	}


	pub fn samples(mut self, samples: MsaaSamples) -> Self {
		debug_assert_matches!(self.samples, None);
		self.samples = Some(samples);
		self
	}

	pub fn colors(mut self, color_attach: &[ColorAttachment<'a>]) -> Self {
		debug_assert!(self.colors.is_none());
		self.colors = Some(color_attach.to_vec());
		self
	}

	pub fn depth(mut self, depth_attach: DepthAttachment<'a>) -> Self {
		debug_assert!(self.depth.is_none());
		self.depth = Some(depth_attach);
		self
	}
}
