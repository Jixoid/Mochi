// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::sync::Arc;

use mochi_rhi::{Format, LoadOp, MsaaSamples, RenderTarget, RenderTargetBuilder};
use windows::Win32::Graphics::Direct3D12::{D3D12_CPU_DESCRIPTOR_HANDLE, ID3D12Resource};

use crate::{DxImage2, DxView2, ImageStates, SubRange};


#[derive(Clone)]
pub(crate) struct Tracked {
	pub states: Arc<ImageStates>,
	pub sub: SubRange,
}

impl Tracked {
	pub(crate) fn attachment(img: &DxImage2, view: &DxView2) -> Self {
		let mut sub = img.states.range(&view.range);
		sub.mip_count = 1;
		Self {
			states: img.states.clone(),
			sub,
		}
	}
}


#[derive(Clone)]
pub(crate) struct DxColorTarget {
	#[allow(dead_code)]
	pub image: ID3D12Resource,
	pub rtv_handle: D3D12_CPU_DESCRIPTOR_HANDLE,
	pub format: Format,
	pub load_op: LoadOp,
	pub clear_color: [f32; 4],
	pub resolve_image: Option<ID3D12Resource>,
	pub tracked: Option<Tracked>,
	pub resolve_tracked: Option<Tracked>,
}

#[derive(Clone)]
pub(crate) struct DxDepthTarget {
	#[allow(dead_code)]
	pub image: ID3D12Resource,
	pub dsv_handle: D3D12_CPU_DESCRIPTOR_HANDLE,
	pub format: Format,
	pub load_op: LoadOp,
	pub clear_depth: f32,
	pub clear_stencil: u32,
	#[allow(dead_code)]
	pub read_only: bool,
	pub tracked: Option<Tracked>,
}

#[derive(Clone)]
pub(crate) struct DxRenderTarget {
	pub width: u32,
	pub height: u32,
	pub samples: MsaaSamples,
	pub colors: Vec<DxColorTarget>,
	pub depth: Option<DxDepthTarget>,
}

impl DxRenderTarget {
	pub(crate) fn from_builder(desc: RenderTargetBuilder) -> Self {
		let mut colors = Vec::new();
		if let Some(cs) = desc.colors {
			for c in cs {
				let img = c
					.image
					.as_any()
					.downcast_ref::<DxImage2>()
					.expect("DxRenderTarget: invalid color Image2");
				let view = c
					.view
					.as_any()
					.downcast_ref::<DxView2>()
					.expect("DxRenderTarget: invalid color View2");
				let rtv_slot = view.rtv_slot.expect("DxRenderTarget: color View2 has no RTV");
				let rtv_handle = view_rtv_handle(view, rtv_slot);
				let resolve = c.resolve.map(|(ri, rv)| {
					let ri = ri
						.as_any()
						.downcast_ref::<DxImage2>()
						.expect("DxRenderTarget: invalid resolve Image2");
					let rv = rv
						.as_any()
						.downcast_ref::<DxView2>()
						.expect("DxRenderTarget: invalid resolve View2");
					(ri.resource.clone(), Tracked::attachment(ri, rv))
				});
				let (resolve_image, resolve_tracked) = match resolve {
					Some((res, tracked)) => (Some(res), Some(tracked)),
					None => (None, None),
				};
				colors.push(DxColorTarget {
					image: img.resource.clone(),
					rtv_handle,
					format: c.format,
					load_op: c.load_op,
					clear_color: c.clear_color,
					resolve_image,
					tracked: Some(Tracked::attachment(img, view)),
					resolve_tracked,
				});
			}
		}

		let depth = desc.depth.map(|d| {
			let img = d
				.image
				.as_any()
				.downcast_ref::<DxImage2>()
				.expect("DxRenderTarget: invalid depth Image2");
			let view = d
				.view
				.as_any()
				.downcast_ref::<DxView2>()
				.expect("DxRenderTarget: invalid depth View2");
			let dsv_slot = view.dsv_slot.expect("DxRenderTarget: depth View2 has no DSV");
			let dsv_handle = view_dsv_handle(view, dsv_slot);
			DxDepthTarget {
				image: img.resource.clone(),
				dsv_handle,
				format: d.format,
				load_op: d.load_op,
				clear_depth: d.clear_depth,
				clear_stencil: d.clear_stencil,
				read_only: d.read_only,
				tracked: Some(Tracked::attachment(img, view)),
			}
		});

		Self {
			width: desc.width,
			height: desc.height,
			samples: desc.samples.unwrap_or(MsaaSamples::Off),
			colors,
			depth,
		}
	}
}

fn view_rtv_handle(view: &DxView2, slot: u32) -> D3D12_CPU_DESCRIPTOR_HANDLE {
	view.rtv_cpu_handle(slot)
}

fn view_dsv_handle(view: &DxView2, slot: u32) -> D3D12_CPU_DESCRIPTOR_HANDLE {
	view.dsv_cpu_handle(slot)
}

impl RenderTarget for DxRenderTarget {
	fn extent(&self) -> (u32, u32) {
		(self.width, self.height)
	}

	fn samples(&self) -> MsaaSamples {
		self.samples
	}

	fn color_formats(&self) -> Vec<Format> {
		self.colors.iter().map(|c| c.format).collect()
	}

	fn depth_format(&self) -> Option<Format> {
		self.depth.as_ref().map(|d| d.format)
	}

	fn without_depth(&self) -> Box<dyn RenderTarget> {
		let mut clone = self.clone();
		clone.depth = None;
		Box::new(clone)
	}

	fn clear_color(&self, color: [f32; 4]) -> Box<dyn RenderTarget> {
		let mut clone = self.clone();
		for c in &mut clone.colors {
			c.load_op = LoadOp::Clear;
			c.clear_color = color;
		}
		Box::new(clone)
	}

	fn preserve_color(&self) -> Box<dyn RenderTarget> {
		let mut clone = self.clone();
		for c in &mut clone.colors {
			c.load_op = LoadOp::Load;
		}
		Box::new(clone)
	}
}
