/*
	This file is part of QAOS

	This file is licensed under the GNU General Public License version 3 (GPL3).

	You should have received a copy of the GNU General Public License
	along with QAOS. If not, see <https://www.gnu.org/licenses/>.

	Copyright (c) 2025-2026 by Kadir Aydın.
*/


use ash::vk;

use mochi_rhi::{Format, MsaaSamples, RenderTarget, RenderTargetBuilder};

use crate::object::{VkImage2, VkView2};


#[derive(Clone, Copy)]
pub struct VkRenderTarget {
	pub color_image: vk::Image,
	pub color_view: vk::ImageView,
	pub resolve_image: vk::Image,
	pub resolve_view: vk::ImageView,
	pub color_format: Format,
	pub depth_image: vk::Image,
	pub depth_view: vk::ImageView,
	pub resolve_depth_image: vk::Image,
	pub resolve_depth_view: vk::ImageView,
	pub depth_format: Format,
	pub extent: vk::Extent2D,
	pub final_layout: vk::ImageLayout,
	pub samples: MsaaSamples,
}

unsafe impl Send for VkRenderTarget {}
unsafe impl Sync for VkRenderTarget {}

impl VkRenderTarget {
	pub fn new_from_builder(desc: RenderTargetBuilder<'_>) -> Self {
		let img_handle = |img: Option<&dyn mochi_rhi::Image2>| {
			img
				.and_then(|i| i.as_any().downcast_ref::<VkImage2>())
				.map(|i| i.handle())
				.unwrap_or(vk::Image::null())
		};
		let view_handle = |view: Option<&dyn mochi_rhi::View2>| {
			view
				.and_then(|v| v.as_any().downcast_ref::<VkView2>())
				.map(|v| v.handle())
				.unwrap_or(vk::ImageView::null())
		};

		let (color_image, color_view, resolve_image, resolve_view, has_msaa_color) =
			if desc.msaa_color_image.is_some() && desc.msaa_color_view.is_some() {
				(
					img_handle(desc.msaa_color_image),
					view_handle(desc.msaa_color_view),
					img_handle(desc.color_image),
					view_handle(desc.color_view),
					true,
				)
			} else {
				(
					img_handle(desc.color_image),
					view_handle(desc.color_view),
					vk::Image::null(),
					vk::ImageView::null(),
					false,
				)
			};

		let (depth_image, depth_view, resolve_depth_image, resolve_depth_view, has_msaa_depth) =
			if desc.msaa_depth_image.is_some() && desc.msaa_depth_view.is_some() {
				(
					img_handle(desc.msaa_depth_image),
					view_handle(desc.msaa_depth_view),
					img_handle(desc.depth_image),
					view_handle(desc.depth_view),
					true,
				)
			} else {
				(
					img_handle(desc.depth_image),
					view_handle(desc.depth_view),
					vk::Image::null(),
					vk::ImageView::null(),
					false,
				)
			};

		let samples = if has_msaa_color || has_msaa_depth {
			desc.samples.unwrap_or(MsaaSamples::Off)
		} else {
			MsaaSamples::Off
		};

		Self {
			color_image,
			color_view,
			resolve_image,
			resolve_view,
			color_format: desc.color_format.unwrap_or(Format::Undefined),
			depth_image,
			depth_view,
			resolve_depth_image,
			resolve_depth_view,
			depth_format: desc.depth_format.unwrap_or(Format::Undefined),
			extent: vk::Extent2D {
				width: desc.width,
				height: desc.height,
			},
			final_layout: vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
			samples,
		}
	}
}

impl RenderTarget for VkRenderTarget {
	fn color_format(&self) -> Format {
		self.color_format
	}

	fn depth_format(&self) -> Format {
		self.depth_format
	}

	fn without_depth(&self) -> Box<dyn RenderTarget> {
		Box::new(Self {
			depth_image: vk::Image::null(),
			depth_view: vk::ImageView::null(),
			resolve_depth_image: vk::Image::null(),
			resolve_depth_view: vk::ImageView::null(),
			depth_format: Format::Undefined,
			..*self
		})
	}
}
