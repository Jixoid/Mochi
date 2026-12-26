// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::collections::HashMap;
use std::sync::Mutex;
use ash::vk;

use mochi_rhi::{Format, RhiError, RhiResult};

use crate::{to_vk_format, to_vk_load_op, to_vk_sample_count, to_vk_store_op};
use crate::VkRenderTarget;


#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct RenderPassKey {
	pub color_format: vk::Format,
	pub depth_format: vk::Format,
	pub samples: vk::SampleCountFlags,
	pub has_color_resolve: bool,
	pub color_load: vk::AttachmentLoadOp,
	pub color_store: vk::AttachmentStoreOp,
	pub depth_load: vk::AttachmentLoadOp,
	pub depth_store: vk::AttachmentStoreOp,
}

impl RenderPassKey {
	pub(crate) fn for_pipeline(color_format: vk::Format, depth_format: vk::Format, samples: vk::SampleCountFlags) -> Self {
		Self {
			color_format,
			depth_format,
			samples,
			has_color_resolve: samples != vk::SampleCountFlags::TYPE_1 && color_format != vk::Format::UNDEFINED,
			color_load: vk::AttachmentLoadOp::CLEAR,
			color_store: vk::AttachmentStoreOp::STORE,
			depth_load: vk::AttachmentLoadOp::CLEAR,
			depth_store: vk::AttachmentStoreOp::STORE,
		}
	}

	pub(crate) fn for_target(target: &VkRenderTarget) -> Self {
		let color = target.color.first();
		let depth = target.depth.as_ref();
		Self {
			color_format: color.map_or(vk::Format::UNDEFINED, |c| to_vk_format(c.format)),
			depth_format: depth.map_or(vk::Format::UNDEFINED, |d| to_vk_format(d.format)),
			samples: to_vk_sample_count(target.samples),
			has_color_resolve: color.is_some_and(|c| c.resolve.1 != vk::ImageView::null()),
			color_load: color.map_or(vk::AttachmentLoadOp::DONT_CARE, |c| to_vk_load_op(c.load_op)),
			color_store: color.map_or(vk::AttachmentStoreOp::DONT_CARE, |c| to_vk_store_op(c.store_op)),
			depth_load: depth.map_or(vk::AttachmentLoadOp::DONT_CARE, |d| to_vk_load_op(d.load_op)),
			depth_store: depth.map_or(vk::AttachmentStoreOp::DONT_CARE, |d| to_vk_store_op(d.store_op)),
		}
	}
}


#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct FramebufferKey {
	pub render_pass: vk::RenderPass,
	pub color_view: vk::ImageView,
	pub resolve_view: vk::ImageView,
	pub depth_view: vk::ImageView,
	pub width: u32,
	pub height: u32,
}


#[derive(Default)]
struct RenderPassCacheInner {
	render_passes: HashMap<RenderPassKey, vk::RenderPass>,
	framebuffers: HashMap<FramebufferKey, vk::Framebuffer>,
}

#[derive(Default)]
pub(crate) struct RenderPassCache {
	inner: Mutex<RenderPassCacheInner>,
}

impl RenderPassCache {
	pub(crate) fn new() -> Self {
		Self::default()
	}

	pub(crate) fn get_or_create_render_pass(&self, device: &ash::Device, key: RenderPassKey) -> RhiResult<vk::RenderPass> {
		let mut guard = self.inner.lock().unwrap();
		if let Some(&rp) = guard.render_passes.get(&key) {
			return Ok(rp);
		}

		let mut attachments = Vec::with_capacity(3);
		let mut color_ref = None;
		let mut resolve_ref = None;
		let mut depth_ref = None;

		if key.color_format != vk::Format::UNDEFINED {
			let idx = attachments.len() as u32;
			attachments.push(
				vk::AttachmentDescription::default()
					.format(key.color_format)
					.samples(key.samples)
					.load_op(key.color_load)
					.store_op(key.color_store)
					.stencil_load_op(vk::AttachmentLoadOp::DONT_CARE)
					.stencil_store_op(vk::AttachmentStoreOp::DONT_CARE)
					.initial_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
					.final_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL),
			);
			color_ref = Some(
				vk::AttachmentReference::default()
					.attachment(idx)
					.layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL),
			);
		}

		if key.has_color_resolve {
			let idx = attachments.len() as u32;
			let resolve_fmt = if key.color_format != vk::Format::UNDEFINED {
				key.color_format
			} else {
				to_vk_format(Format::V4Norm8U)
			};
			attachments.push(
				vk::AttachmentDescription::default()
					.format(resolve_fmt)
					.samples(vk::SampleCountFlags::TYPE_1)
					.load_op(vk::AttachmentLoadOp::DONT_CARE)
					.store_op(vk::AttachmentStoreOp::STORE)
					.stencil_load_op(vk::AttachmentLoadOp::DONT_CARE)
					.stencil_store_op(vk::AttachmentStoreOp::DONT_CARE)
					.initial_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
					.final_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL),
			);
			resolve_ref = Some(
				vk::AttachmentReference::default()
					.attachment(idx)
					.layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL),
			);
		}

		if key.depth_format != vk::Format::UNDEFINED {
			let idx = attachments.len() as u32;
			attachments.push(
				vk::AttachmentDescription::default()
					.format(key.depth_format)
					.samples(key.samples)
					.load_op(key.depth_load)
					.store_op(key.depth_store)
					.stencil_load_op(vk::AttachmentLoadOp::DONT_CARE)
					.stencil_store_op(vk::AttachmentStoreOp::DONT_CARE)
					.initial_layout(vk::ImageLayout::DEPTH_STENCIL_ATTACHMENT_OPTIMAL)
					.final_layout(vk::ImageLayout::DEPTH_STENCIL_ATTACHMENT_OPTIMAL),
			);
			depth_ref = Some(
				vk::AttachmentReference::default()
					.attachment(idx)
					.layout(vk::ImageLayout::DEPTH_STENCIL_ATTACHMENT_OPTIMAL),
			);
		}

		let color_refs = color_ref.into_iter().collect::<Vec<_>>();
		let resolve_refs = resolve_ref.into_iter().collect::<Vec<_>>();

		let mut subpass = vk::SubpassDescription::default()
			.pipeline_bind_point(vk::PipelineBindPoint::GRAPHICS)
			.color_attachments(&color_refs);
		if !resolve_refs.is_empty() {
			subpass = subpass.resolve_attachments(&resolve_refs);
		}
		if let Some(d_ref) = &depth_ref {
			subpass = subpass.depth_stencil_attachment(d_ref);
		}

		let subpasses = [subpass];
		let rp_info = vk::RenderPassCreateInfo::default().attachments(&attachments).subpasses(&subpasses);

		let rp = unsafe {
			device
				.create_render_pass(&rp_info, None)
				.map_err(|e| RhiError::BackendError(format!("Failed to create render pass: {e}")))?
		};

		guard.render_passes.insert(key, rp);
		Ok(rp)
	}

	pub(crate) fn get_or_create_framebuffer(&self, device: &ash::Device, key: FramebufferKey) -> RhiResult<vk::Framebuffer> {
		let mut guard = self.inner.lock().unwrap();
		if let Some(&fb) = guard.framebuffers.get(&key) {
			return Ok(fb);
		}

		let mut views = Vec::with_capacity(3);
		if key.color_view != vk::ImageView::null() {
			views.push(key.color_view);
		}
		if key.resolve_view != vk::ImageView::null() {
			views.push(key.resolve_view);
		}
		if key.depth_view != vk::ImageView::null() {
			views.push(key.depth_view);
		}

		let fb_info = vk::FramebufferCreateInfo::default()
			.render_pass(key.render_pass)
			.attachments(&views)
			.width(key.width.max(1))
			.height(key.height.max(1))
			.layers(1);

		let fb = unsafe {
			device
				.create_framebuffer(&fb_info, None)
				.map_err(|e| RhiError::BackendError(format!("Failed to create framebuffer: {e}")))?
		};

		guard.framebuffers.insert(key, fb);
		Ok(fb)
	}

	pub(crate) fn clear_framebuffers(&self, device: &ash::Device) {
		let mut guard = self.inner.lock().unwrap();
		for (_, fb) in guard.framebuffers.drain() {
			unsafe {
				device.destroy_framebuffer(fb, None);
			}
		}
	}

	pub(crate) fn destroy_all(&self, device: &ash::Device) {
		let mut guard = self.inner.lock().unwrap();
		for (_, fb) in guard.framebuffers.drain() {
			unsafe {
				device.destroy_framebuffer(fb, None);
			}
		}
		for (_, rp) in guard.render_passes.drain() {
			unsafe {
				device.destroy_render_pass(rp, None);
			}
		}
	}
}


#[cfg(test)]
mod tests {
	use mochi_rhi::{LoadOp, MsaaSamples, StoreOp};

	use super::*;
	use crate::pipeline::{VkColorAttachment, VkDepthAttachment};

	#[test]
	fn a_pass_clears_the_color_and_keeps_the_depth() {
		let nothing = (vk::Image::null(), vk::ImageView::null());
		let target = VkRenderTarget {
			extent: vk::Extent2D { width: 4, height: 4 },
			samples: MsaaSamples::Off,
			color: vec![VkColorAttachment {
				image: nothing.0,
				view: nothing.1,
				format: Format::V4Norm8U,
				resolve: nothing,
				load_op: LoadOp::Clear,
				store_op: StoreOp::Store,
				clear_color: [0.0; 4],
				base_mip_level: 0,
				base_array_layer: 0,
			}],
			depth: Some(VkDepthAttachment {
				image: nothing.0,
				view: nothing.1,
				format: Format::Depth32f,
				resolve: nothing,
				load_op: LoadOp::Load,
				store_op: StoreOp::DontCare,
				clear_depth: 1.0,
				clear_stencil: 0,
				base_mip_level: 0,
				base_array_layer: 0,
			}),
			final_layout: vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
		};
		let key = RenderPassKey::for_target(&target);
		assert_eq!((key.color_load, key.color_store), (vk::AttachmentLoadOp::CLEAR, vk::AttachmentStoreOp::STORE));
		assert_eq!((key.depth_load, key.depth_store), (vk::AttachmentLoadOp::LOAD, vk::AttachmentStoreOp::DONT_CARE));
	}
}
