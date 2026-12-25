// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::sync::{Arc, Mutex};

use mochi_rhi::{
	AllocationCreate, AllocationLocation, Allocator, AllocatorStatisticsHelper, Buffer, BufferBuilder, BufferUsage, Image2,
	Image2Builder, ImageAspect, ImageUsage, MsaaSamples, RhiError, RhiResult, Sampler2, Sampler2Builder, SamplerMipmapMode,
	View2, View2Builder, View2Type,
};
use windows::Win32::Graphics::{
	Direct3D12::{
		D3D12_CPU_PAGE_PROPERTY_UNKNOWN, D3D12_DEPTH_STENCIL_VIEW_DESC, D3D12_DEPTH_STENCIL_VIEW_DESC_0,
		D3D12_DSV_DIMENSION_TEXTURE2D, D3D12_DSV_DIMENSION_TEXTURE2DARRAY, D3D12_DSV_DIMENSION_TEXTURE2DMS,
		D3D12_DSV_DIMENSION_TEXTURE2DMSARRAY, D3D12_DSV_FLAG_NONE, D3D12_RTV_DIMENSION_TEXTURE2DARRAY,
		D3D12_RTV_DIMENSION_TEXTURE2DMSARRAY, D3D12_TEX2D_ARRAY_DSV, D3D12_TEX2D_ARRAY_RTV, D3D12_TEX2DMS_ARRAY_DSV,
		D3D12_TEX2DMS_ARRAY_RTV, D3D12_HEAP_FLAG_NONE,
		D3D12_HEAP_PROPERTIES, D3D12_HEAP_TYPE, D3D12_HEAP_TYPE_DEFAULT, D3D12_HEAP_TYPE_READBACK, D3D12_HEAP_TYPE_UPLOAD,
		D3D12_MEMORY_POOL_UNKNOWN, D3D12_RENDER_TARGET_VIEW_DESC, D3D12_RENDER_TARGET_VIEW_DESC_0,
		D3D12_RESOURCE_DESC, D3D12_RESOURCE_DIMENSION_BUFFER, D3D12_RESOURCE_DIMENSION_TEXTURE2D, D3D12_RESOURCE_DIMENSION_TEXTURE3D,
		D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL, D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
		D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS, D3D12_RESOURCE_FLAG_NONE, D3D12_RESOURCE_STATE_COMMON,
		D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_GENERIC_READ, D3D12_RTV_DIMENSION_TEXTURE2D,
		D3D12_RTV_DIMENSION_TEXTURE2DMS, D3D12_SAMPLER_DESC, D3D12_TEX2D_DSV, D3D12_TEX2D_RTV, D3D12_TEX2DMS_DSV,
		D3D12_TEX2DMS_RTV, D3D12_TEXTURE_LAYOUT_ROW_MAJOR, D3D12_TEXTURE_LAYOUT_UNKNOWN, ID3D12Device, ID3D12Resource,
	},
	Dxgi::Common::{DXGI_FORMAT_UNKNOWN, DXGI_SAMPLE_DESC},
};

use crate::{
	BindlessHeaps, CpuDescriptorPool, DxBuffer, DxImage2, ImageStates, DxSampler2, DxView2, is_depth_format, msaa_count,
	to_d3d12_address_mode, to_d3d12_border_color, to_d3d12_compare_func, to_d3d12_filter, to_dxgi_format,
	to_dxgi_typeless_depth,
};


pub(crate) struct DxAllocator {
	device: ID3D12Device,
	rtv_pool: Arc<CpuDescriptorPool>,
	dsv_pool: Arc<CpuDescriptorPool>,
	bindless: Arc<BindlessHeaps>,
}

impl DxAllocator {
	pub(crate) fn new(
		device: ID3D12Device,
		rtv_pool: Arc<CpuDescriptorPool>,
		dsv_pool: Arc<CpuDescriptorPool>,
		bindless: Arc<BindlessHeaps>,
	) -> Self {
		Self {
			device,
			rtv_pool,
			dsv_pool,
			bindless,
		}
	}
}

pub(crate) fn default_heap_props(ty: D3D12_HEAP_TYPE) -> D3D12_HEAP_PROPERTIES {
	D3D12_HEAP_PROPERTIES {
		Type: ty,
		CPUPageProperty: D3D12_CPU_PAGE_PROPERTY_UNKNOWN,
		MemoryPoolPreference: D3D12_MEMORY_POOL_UNKNOWN,
		CreationNodeMask: 1,
		VisibleNodeMask: 1,
	}
}

impl Allocator for DxAllocator {
	fn try_alloc_buffer(&self, desc: BufferBuilder) -> RhiResult<Box<dyn Buffer>> {
		let usage = desc.usage.unwrap_or(BufferUsage::empty());
		let loc = desc.location.unwrap_or(AllocationLocation::PreferDevice);
		let create_flags = desc.create.unwrap_or(AllocationCreate::empty());
		let heap_type = match loc {
			AllocationLocation::PreferHost if create_flags.contains(AllocationCreate::HostRandomAccess) => D3D12_HEAP_TYPE_READBACK,
			AllocationLocation::PreferHost => D3D12_HEAP_TYPE_UPLOAD,
			_ if create_flags.contains(AllocationCreate::HostSequentialWrite)
				|| create_flags.contains(AllocationCreate::Mapped) =>
			{
				D3D12_HEAP_TYPE_UPLOAD
			}
			_ => D3D12_HEAP_TYPE_DEFAULT,
		};

		let aligned_size = desc.size.max(4);
		let allow_uav = heap_type == D3D12_HEAP_TYPE_DEFAULT
			&& (usage.contains(BufferUsage::StorageBuffer) || usage.contains(BufferUsage::DeviceAddress));
		let flags = if allow_uav {
			D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS
		} else {
			D3D12_RESOURCE_FLAG_NONE
		};

		let initial_state = match heap_type {
			D3D12_HEAP_TYPE_UPLOAD => D3D12_RESOURCE_STATE_GENERIC_READ,
			D3D12_HEAP_TYPE_READBACK => D3D12_RESOURCE_STATE_COPY_DEST,
			_ => D3D12_RESOURCE_STATE_COMMON,
		};

		let res_desc = D3D12_RESOURCE_DESC {
			Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
			Alignment: 0,
			Width: aligned_size,
			Height: 1,
			DepthOrArraySize: 1,
			MipLevels: 1,
			Format: DXGI_FORMAT_UNKNOWN,
			SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
			Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
			Flags: flags,
		};

		let heap_props = default_heap_props(heap_type);
		let mut resource: Option<ID3D12Resource> = None;
		unsafe {
			self.device
				.CreateCommittedResource(&heap_props, D3D12_HEAP_FLAG_NONE, &res_desc, initial_state, None, &mut resource)
				.map_err(|e| RhiError::ResourceCreation(format!("D3D12 buffer CreateCommittedResource failed: {e}")))?;
		}
		let resource = resource.ok_or_else(|| RhiError::ResourceCreation("D3D12 buffer resource was null".to_string()))?;

		let bda_address = if usage.contains(BufferUsage::DeviceAddress) || usage.contains(BufferUsage::StorageBuffer) {
			let idx = self.bindless.alloc_bda_pair();
			self.bindless
				.write_bda_descriptors(&self.device, idx, &resource, desc.size, allow_uav);
			(idx as u64) << 32
		} else {
			0
		};

		Ok(Box::new(DxBuffer {
			resource,
			size: desc.size,
			bda_address,
			host_visible: heap_type != D3D12_HEAP_TYPE_DEFAULT,
			mapped_ptr: Mutex::new(None),
		}))
	}

	fn try_alloc_image2(&self, desc: Image2Builder) -> RhiResult<Box<dyn Image2>> {
		let usage = desc.usage.unwrap_or(ImageUsage::Sampled);
		let mip_levels = desc.mip_levels.unwrap_or(1).max(1);
		let array_layers = desc.array_layers.unwrap_or(1).max(1);
		let samples = desc.samples.unwrap_or(MsaaSamples::Off);

		let is_depth = is_depth_format(desc.format);
		let dxgi_fmt = if is_depth && usage.contains(ImageUsage::Sampled) {
			to_dxgi_typeless_depth(desc.format)
		} else {
			to_dxgi_format(desc.format)
		};

		let mut flags = D3D12_RESOURCE_FLAG_NONE;
		if usage.contains(ImageUsage::ColorAttachment) {
			flags |= D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET;
		}
		if usage.contains(ImageUsage::DepthStencilAttachment) || is_depth {
			flags |= D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL;
		}
		if usage.contains(ImageUsage::Storage) {
			flags |= D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS;
		}

		let res_desc = D3D12_RESOURCE_DESC {
			Dimension: if desc.depth.is_some() { D3D12_RESOURCE_DIMENSION_TEXTURE3D } else { D3D12_RESOURCE_DIMENSION_TEXTURE2D },
			Alignment: 0,
			Width: desc.width.max(1) as u64,
			Height: desc.height.max(1),
			DepthOrArraySize: desc.depth.unwrap_or(array_layers) as u16,
			MipLevels: mip_levels as u16,
			Format: dxgi_fmt,
			SampleDesc: DXGI_SAMPLE_DESC {
				Count: msaa_count(samples),
				Quality: 0,
			},
			Layout: D3D12_TEXTURE_LAYOUT_UNKNOWN,
			Flags: flags,
		};

		// Attachments start readable: an implicit COMMON promotion on an early read would desync the tracker.
		let is_attachment = (flags.0 & (D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET.0 | D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL.0)) != 0;
		let initial = if is_attachment {
			ImageStates::new(mip_levels, array_layers, is_depth, D3D12_RESOURCE_STATE_COMMON).rest()
		} else {
			D3D12_RESOURCE_STATE_COMMON
		};

		let heap_props = default_heap_props(D3D12_HEAP_TYPE_DEFAULT);
		let mut resource: Option<ID3D12Resource> = None;
		unsafe {
			self.device
				.CreateCommittedResource(
					&heap_props,
					D3D12_HEAP_FLAG_NONE,
					&res_desc,
					initial,
					None,
					&mut resource,
				)
				.map_err(|e| RhiError::ResourceCreation(format!("D3D12 image2 CreateCommittedResource failed: {e}")))?;
		}
		let resource = resource.ok_or_else(|| RhiError::ResourceCreation("D3D12 image2 resource was null".to_string()))?;

		Ok(Box::new(DxImage2 {
			resource,
			width: desc.width,
			height: desc.height,
			format: desc.format,
			mip_levels,
			array_layers,
			depth: desc.depth.unwrap_or(1),
			samples,
			states: Arc::new(ImageStates::new(mip_levels, array_layers, is_depth, initial)),
		}))
	}

	fn try_alloc_sampler2(&self, desc: Sampler2Builder) -> RhiResult<Box<dyn Sampler2>> {
		let has_cmp = desc.compare_op.is_some();
		let mip_mode = desc.mipmap_mode.unwrap_or(SamplerMipmapMode::Linear);
		let sampler_desc = D3D12_SAMPLER_DESC {
			Filter: to_d3d12_filter(desc.mag_filter, desc.min_filter, mip_mode, has_cmp),
			AddressU: to_d3d12_address_mode(desc.address_mode[0]),
			AddressV: to_d3d12_address_mode(desc.address_mode[1]),
			AddressW: to_d3d12_address_mode(desc.address_mode[2]),
			MipLODBias: desc.mip_lod_bias.unwrap_or(0.0),
			MaxAnisotropy: desc.anisotropy.unwrap_or(1.0).clamp(1.0, 16.0) as u32,
			ComparisonFunc: to_d3d12_compare_func(desc.compare_op.unwrap_or(mochi_rhi::CompareOp::Never)),
			BorderColor: to_d3d12_border_color(desc.border_color.unwrap_or_default()),
			MinLOD: desc.min_lod.unwrap_or(0.0),
			MaxLOD: desc.max_lod.unwrap_or(f32::MAX),
		};
		Ok(Box::new(DxSampler2 { desc: sampler_desc }))
	}

	fn try_alloc_view2(&self, desc: View2Builder) -> RhiResult<Box<dyn View2>> {
		let img = desc
			.image
			.as_any()
			.downcast_ref::<DxImage2>()
			.ok_or_else(|| RhiError::ResourceCreation("Invalid Image2 type for DirectX 12 View2".to_string()))?;

		let view_type = desc.view_type.unwrap_or(View2Type::D2);
		let range = desc.range.unwrap_or_default();
		let aspect = desc.aspect.unwrap_or(if is_depth_format(desc.format) {
			ImageAspect::Depth
		} else {
			ImageAspect::Color
		});

		let res_desc = unsafe { img.resource.GetDesc() };
		let is_msaa = res_desc.SampleDesc.Count > 1;
		let is_array = res_desc.DepthOrArraySize > 1;
		let first_layer = range.base_array_layer;
		let layer_count = range
			.layer_count
			.unwrap_or_else(|| (res_desc.DepthOrArraySize as u32).saturating_sub(first_layer))
			.max(1);
		let mut rtv_slot = None;
		let mut dsv_slot = None;

		if aspect.contains(ImageAspect::Depth) || is_depth_format(desc.format) {
			if (res_desc.Flags.0 & D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL.0) != 0 {
				let slot = self.dsv_pool.alloc()?;
				let mut dsv_desc = D3D12_DEPTH_STENCIL_VIEW_DESC {
					Format: to_dxgi_format(desc.format),
					ViewDimension: match (is_msaa, is_array) {
						(true, true) => D3D12_DSV_DIMENSION_TEXTURE2DMSARRAY,
						(true, false) => D3D12_DSV_DIMENSION_TEXTURE2DMS,
						(false, true) => D3D12_DSV_DIMENSION_TEXTURE2DARRAY,
						(false, false) => D3D12_DSV_DIMENSION_TEXTURE2D,
					},
					Flags: D3D12_DSV_FLAG_NONE,
					Anonymous: Default::default(),
				};
				if is_msaa && is_array {
					dsv_desc.Anonymous = D3D12_DEPTH_STENCIL_VIEW_DESC_0 {
						Texture2DMSArray: D3D12_TEX2DMS_ARRAY_DSV {
							FirstArraySlice: first_layer,
							ArraySize: layer_count,
						},
					};
				} else if is_array {
					dsv_desc.Anonymous = D3D12_DEPTH_STENCIL_VIEW_DESC_0 {
						Texture2DArray: D3D12_TEX2D_ARRAY_DSV {
							MipSlice: range.base_mip_level,
							FirstArraySlice: first_layer,
							ArraySize: layer_count,
						},
					};
				} else if is_msaa {
					dsv_desc.Anonymous = D3D12_DEPTH_STENCIL_VIEW_DESC_0 {
						Texture2DMS: D3D12_TEX2DMS_DSV { UnusedField_NothingToDefine: 0 },
					};
				} else {
					dsv_desc.Anonymous = D3D12_DEPTH_STENCIL_VIEW_DESC_0 {
						Texture2D: D3D12_TEX2D_DSV {
							MipSlice: range.base_mip_level,
						},
					};
				}
				unsafe {
					self.device
						.CreateDepthStencilView(&img.resource, Some(&dsv_desc), self.dsv_pool.cpu_handle(slot));
				}
				dsv_slot = Some(slot);
			}
		} else if (res_desc.Flags.0 & D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET.0) != 0 {
			let slot = self.rtv_pool.alloc()?;
			let mut rtv_desc = D3D12_RENDER_TARGET_VIEW_DESC {
				Format: to_dxgi_format(desc.format),
				ViewDimension: match (is_msaa, is_array) {
					(true, true) => D3D12_RTV_DIMENSION_TEXTURE2DMSARRAY,
					(true, false) => D3D12_RTV_DIMENSION_TEXTURE2DMS,
					(false, true) => D3D12_RTV_DIMENSION_TEXTURE2DARRAY,
					(false, false) => D3D12_RTV_DIMENSION_TEXTURE2D,
				},
				Anonymous: Default::default(),
			};
			if is_msaa && is_array {
				rtv_desc.Anonymous = D3D12_RENDER_TARGET_VIEW_DESC_0 {
					Texture2DMSArray: D3D12_TEX2DMS_ARRAY_RTV {
						FirstArraySlice: first_layer,
						ArraySize: layer_count,
					},
				};
			} else if is_array {
				rtv_desc.Anonymous = D3D12_RENDER_TARGET_VIEW_DESC_0 {
					Texture2DArray: D3D12_TEX2D_ARRAY_RTV {
						MipSlice: range.base_mip_level,
						FirstArraySlice: first_layer,
						ArraySize: layer_count,
						PlaneSlice: 0,
					},
				};
			} else if is_msaa {
				rtv_desc.Anonymous = D3D12_RENDER_TARGET_VIEW_DESC_0 {
					Texture2DMS: D3D12_TEX2DMS_RTV { UnusedField_NothingToDefine: 0 },
				};
			} else {
				rtv_desc.Anonymous = D3D12_RENDER_TARGET_VIEW_DESC_0 {
					Texture2D: D3D12_TEX2D_RTV {
						MipSlice: range.base_mip_level,
						PlaneSlice: 0,
					},
				};
			}
			unsafe {
				self.device
					.CreateRenderTargetView(&img.resource, Some(&rtv_desc), self.rtv_pool.cpu_handle(slot));
			}
			rtv_slot = Some(slot);
		}

		Ok(Box::new(DxView2 {
			resource: img.resource.clone(),
			format: desc.format,
			view_type,
			range,
			rtv_slot,
			dsv_slot,
			rtv_pool: self.rtv_pool.clone(),
			dsv_pool: self.dsv_pool.clone(),
		}))
	}

	fn get_statistics(&self) -> Option<AllocatorStatisticsHelper> {
		None
	}
}
