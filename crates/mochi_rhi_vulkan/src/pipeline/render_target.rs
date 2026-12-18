// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use ash::vk;

use mochi_rhi::{Format, Image2, LoadOp, MsaaSamples, RenderTarget, RenderTargetBuilder, StoreOp, View2};

use crate::object::{VkImage2, VkView2};


#[derive(Clone, Copy)]
pub(crate) struct VkColorAttachment {
	pub image: vk::Image,
	pub view: vk::ImageView,
	pub format: Format,
	pub resolve: (vk::Image, vk::ImageView),
	pub load_op: LoadOp,
	pub store_op: StoreOp,
	pub clear_color: [f32; 4],
	pub base_mip_level: u32,
	pub base_array_layer: u32,
}

#[derive(Clone, Copy)]
pub(crate) struct VkDepthAttachment {
	pub image: vk::Image,
	pub view: vk::ImageView,
	pub format: Format,
	pub resolve: (vk::Image, vk::ImageView),
	pub load_op: LoadOp,
	pub store_op: StoreOp,
	pub clear_depth: f32,
	pub clear_stencil: u32,
	pub base_mip_level: u32,
	pub base_array_layer: u32,
}


#[derive(Clone)]
pub(crate) struct VkRenderTarget {
	pub extent: vk::Extent2D,
	pub samples: MsaaSamples,
	pub color: Vec<VkColorAttachment>,
	pub depth: Option<VkDepthAttachment>,
	pub final_layout: vk::ImageLayout,
}

unsafe impl Send for VkRenderTarget {}
unsafe impl Sync for VkRenderTarget {}

impl VkRenderTarget {
	pub(crate) fn new_from_builder(desc: RenderTargetBuilder<'_>) -> Self {
		let img_handle = |img: &dyn Image2| img.as_any().downcast_ref::<VkImage2>().expect("RHI: expected VkImage2").handle();

		fn view_obj(view: &dyn View2) -> &VkView2 {
			view.as_any().downcast_ref::<VkView2>().expect("RHI: expected VkView2")
		}

		let color = desc
			.colors
			.unwrap_or_default()
			.iter()
			.map(|color| {
				let resolve = color
					.resolve
					.map(|(res_img, res_view)| (img_handle(res_img), view_obj(res_view).handle()))
					.unwrap_or((vk::Image::null(), vk::ImageView::null()));
				let vk_view = view_obj(color.view);

				VkColorAttachment {
					image: img_handle(color.image),
					view: vk_view.handle(),
					resolve,
					clear_color: color.clear_color,
					format: color.format,
					load_op: color.load_op,
					store_op: color.store_op,
					base_mip_level: vk_view.base_mip_level(),
					base_array_layer: vk_view.base_array_layer(),
				}
			})
			.collect();

		let depth = desc.depth.map(|depth| {
			let resolve = depth
				.resolve
				.map(|(res_img, res_view)| (img_handle(res_img), view_obj(res_view).handle()))
				.unwrap_or((vk::Image::null(), vk::ImageView::null()));
			let vk_view = view_obj(depth.view);

			VkDepthAttachment {
				image: img_handle(depth.image),
				view: vk_view.handle(),
				resolve,
				format: depth.format,
				load_op: depth.load_op,
				store_op: depth.store_op,
				clear_depth: depth.clear_depth,
				clear_stencil: depth.clear_stencil,
				base_mip_level: vk_view.base_mip_level(),
				base_array_layer: vk_view.base_array_layer(),
			}
		});

		let samples = desc.samples.unwrap_or(MsaaSamples::Off);

		Self {
			extent: vk::Extent2D {
				width: desc.width,
				height: desc.height,
			},
			color,
			depth,
			final_layout: vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
			samples,
		}
	}
}

impl RenderTarget for VkRenderTarget {
	fn extent(&self) -> (u32, u32) {
		(self.extent.width, self.extent.height)
	}

	fn samples(&self) -> MsaaSamples {
		self.samples
	}

	fn color_formats(&self) -> Vec<Format> {
		self.color.iter().map(|c| c.format).collect()
	}

	fn depth_format(&self) -> Option<Format> {
		self.depth.map(|d| d.format)
	}

	fn without_depth(&self) -> Box<dyn RenderTarget> {
		Box::new(Self {
			extent: self.extent,
			samples: self.samples,
			color: self.color.clone(),
			depth: None,
			final_layout: self.final_layout,
		})
	}

	fn clear_color(&self, color: [f32; 4]) -> Box<dyn RenderTarget> {
		let mut colors = self.color.clone();
		for c in &mut colors {
			c.clear_color = color;
			c.load_op = LoadOp::Clear;
		}
		Box::new(Self {
			extent: self.extent,
			samples: self.samples,
			color: colors,
			depth: self.depth,
			final_layout: self.final_layout,
		})
	}

	fn preserve_color(&self) -> Box<dyn RenderTarget> {
		let mut colors = self.color.clone();
		for c in &mut colors {
			c.load_op = LoadOp::Load;
		}
		Box::new(Self {
			extent: self.extent,
			samples: self.samples,
			color: colors,
			depth: None,
			final_layout: self.final_layout,
		})
	}
}
