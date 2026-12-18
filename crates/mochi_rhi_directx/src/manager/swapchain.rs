// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::sync::{
	Arc, Mutex,
	atomic::{AtomicU64, Ordering},
};

use mochi_rhi::{Command, Format, LoadOp, MsaaSamples, RenderTarget, RhiError, RhiResult, Surface, Swapchain};
use raw_window_handle::{RawWindowHandle, WindowHandle};
use windows::{
	Win32::{
		Foundation::HWND,
		Graphics::{
			Direct3D12::{
				D3D12_DEPTH_STENCIL_VIEW_DESC, D3D12_DEPTH_STENCIL_VIEW_DESC_0, D3D12_DSV_DIMENSION_TEXTURE2D,
				D3D12_DSV_DIMENSION_TEXTURE2DMS, D3D12_DSV_FLAG_NONE, D3D12_FENCE_FLAG_NONE, D3D12_HEAP_FLAG_NONE,
				D3D12_HEAP_TYPE_DEFAULT, D3D12_RENDER_TARGET_VIEW_DESC, D3D12_RENDER_TARGET_VIEW_DESC_0,
				D3D12_RESOURCE_DESC, D3D12_RESOURCE_DIMENSION_TEXTURE2D, D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL,
				D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET, D3D12_RESOURCE_STATE_DEPTH_WRITE, D3D12_RESOURCE_STATE_RENDER_TARGET,
				D3D12_RTV_DIMENSION_TEXTURE2D, D3D12_RTV_DIMENSION_TEXTURE2DMS, D3D12_TEX2D_DSV, D3D12_TEX2D_RTV,
				D3D12_TEX2DMS_DSV, D3D12_TEX2DMS_RTV, D3D12_TEXTURE_LAYOUT_UNKNOWN, ID3D12CommandQueue, ID3D12Device,
				ID3D12Fence, ID3D12Resource,
			},
			Dxgi::{
				Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_D32_FLOAT, DXGI_SAMPLE_DESC},
				DXGI_PRESENT, DXGI_SCALING_STRETCH, DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_CHAIN_FLAG, DXGI_SWAP_EFFECT_FLIP_DISCARD,
				DXGI_USAGE_RENDER_TARGET_OUTPUT, IDXGIFactory6, IDXGISwapChain3,
			},
		},
		System::Threading::{CreateEventW, INFINITE, WaitForSingleObject},
	},
	core::Interface,
};

use crate::{
	CpuDescriptorPool, DxColorTarget, DxDepthTarget, DxRenderTarget, SendHandle, default_heap_props, msaa_count,
};


pub(crate) struct DxSurface {
	pub hwnd: HWND,
}

unsafe impl Send for DxSurface {}
unsafe impl Sync for DxSurface {}

impl DxSurface {
	pub(crate) fn new(window: WindowHandle<'_>) -> RhiResult<Self> {
		match window.as_raw() {
			RawWindowHandle::Win32(h) => Ok(Self {
				hwnd: HWND(h.hwnd.get() as *mut _),
			}),
			_ => Err(RhiError::Unsupported("DirectX 12 surface requires a Win32 HWND".to_string())),
		}
	}
}

impl Surface for DxSurface {
	fn handle(&self) -> u64 {
		self.hwnd.0 as u64
	}
}

const BACKBUFFER_COUNT: u32 = 2;

pub(crate) struct DxSwapchain {
	device: ID3D12Device,
	queue: ID3D12CommandQueue,
	rtv_pool: Arc<CpuDescriptorPool>,
	dsv_pool: Arc<CpuDescriptorPool>,
	swapchain: IDXGISwapChain3,
	width: u32,
	height: u32,
	vsync: bool,
	samples: MsaaSamples,
	backbuffers: Vec<ID3D12Resource>,
	backbuffer_rtvs: Vec<u32>,
	msaa_color: Option<(ID3D12Resource, u32)>,
	depth_buf: Option<(ID3D12Resource, u32)>,
	render_targets: Vec<DxRenderTarget>,
	fence: ID3D12Fence,
	fence_value: AtomicU64,
	fence_event: Mutex<SendHandle>,
}

impl DxSwapchain {
	#[allow(clippy::too_many_arguments)]
	pub(crate) fn new(
		factory: IDXGIFactory6,
		device: ID3D12Device,
		queue: ID3D12CommandQueue,
		rtv_pool: Arc<CpuDescriptorPool>,
		dsv_pool: Arc<CpuDescriptorPool>,
		hwnd: HWND,
		width: u32,
		height: u32,
		vsync: bool,
	) -> RhiResult<Self> {
		let w = width.max(1);
		let h = height.max(1);
		let sc_desc = DXGI_SWAP_CHAIN_DESC1 {
			Width: w,
			Height: h,
			Format: DXGI_FORMAT_B8G8R8A8_UNORM,
			Stereo: false.into(),
			SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
			BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
			BufferCount: BACKBUFFER_COUNT,
			Scaling: DXGI_SCALING_STRETCH,
			SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
			AlphaMode: Default::default(),
			Flags: 0,
		};

		let sc1 = unsafe {
			factory
				.CreateSwapChainForHwnd(&queue, hwnd, &sc_desc, None, None)
				.map_err(|e| RhiError::SurfaceCreation(format!("DXGI CreateSwapChainForHwnd failed: {e}")))?
		};
		let swapchain: IDXGISwapChain3 = sc1
			.cast()
			.map_err(|e| RhiError::SurfaceCreation(format!("DXGI IDXGISwapChain3 cast failed: {e}")))?;

		let fence: ID3D12Fence = unsafe {
			device
				.CreateFence(0, D3D12_FENCE_FLAG_NONE)
				.map_err(|e| RhiError::SurfaceCreation(format!("D3D12 swapchain CreateFence failed: {e}")))?
		};
		let event = unsafe {
			CreateEventW(None, false, false, None)
				.map_err(|e| RhiError::SurfaceCreation(format!("Win32 CreateEventW failed: {e}")))?
		};

		let mut sc = Self {
			device,
			queue,
			rtv_pool,
			dsv_pool,
			swapchain,
			width: w,
			height: h,
			vsync,
			samples: MsaaSamples::Off,
			backbuffers: Vec::new(),
			backbuffer_rtvs: Vec::new(),
			msaa_color: None,
			depth_buf: None,
			render_targets: Vec::new(),
			fence,
			fence_value: AtomicU64::new(0),
			fence_event: Mutex::new(SendHandle(event)),
		};
		sc.rebuild_targets()?;
		Ok(sc)
	}

	fn wait_idle(&self) {
		let val = self.fence_value.fetch_add(1, Ordering::SeqCst) + 1;
		let event = self.fence_event.lock().unwrap();
		unsafe {
			if self.queue.Signal(&self.fence, val).is_ok() && self.fence.GetCompletedValue() < val {
				let _ = self.fence.SetEventOnCompletion(val, event.0);
				WaitForSingleObject(event.0, INFINITE);
			}
		}
	}

	fn release_targets(&mut self) {
		self.render_targets.clear();
		for s in self.backbuffer_rtvs.drain(..) {
			self.rtv_pool.free(s);
		}
		self.backbuffers.clear();
		if let Some((_, s)) = self.msaa_color.take() {
			self.rtv_pool.free(s);
		}
		if let Some((_, s)) = self.depth_buf.take() {
			self.dsv_pool.free(s);
		}
	}

	fn rebuild_targets(&mut self) -> RhiResult<()> {
		self.release_targets();

		let sample_cnt = msaa_count(self.samples);
		if sample_cnt > 1 {
			let msaa_desc = D3D12_RESOURCE_DESC {
				Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
				Alignment: 0,
				Width: self.width as u64,
				Height: self.height,
				DepthOrArraySize: 1,
				MipLevels: 1,
				Format: DXGI_FORMAT_B8G8R8A8_UNORM,
				SampleDesc: DXGI_SAMPLE_DESC {
					Count: sample_cnt,
					Quality: 0,
				},
				Layout: D3D12_TEXTURE_LAYOUT_UNKNOWN,
				Flags: D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
			};
			let heap_props = default_heap_props(D3D12_HEAP_TYPE_DEFAULT);
			let mut msaa_res: Option<ID3D12Resource> = None;
			unsafe {
				self.device
					.CreateCommittedResource(
						&heap_props,
						D3D12_HEAP_FLAG_NONE,
						&msaa_desc,
						D3D12_RESOURCE_STATE_RENDER_TARGET,
						None,
						&mut msaa_res,
					)
					.map_err(|e| RhiError::ResourceCreation(format!("D3D12 MSAA color failed: {e}")))?;
			}
			let msaa_res = msaa_res.unwrap();
			let rtv_slot = self.rtv_pool.alloc()?;
			let rtv_desc = D3D12_RENDER_TARGET_VIEW_DESC {
				Format: DXGI_FORMAT_B8G8R8A8_UNORM,
				ViewDimension: D3D12_RTV_DIMENSION_TEXTURE2DMS,
				Anonymous: D3D12_RENDER_TARGET_VIEW_DESC_0 {
					Texture2DMS: D3D12_TEX2DMS_RTV { UnusedField_NothingToDefine: 0 },
				},
			};
			unsafe {
				self.device
					.CreateRenderTargetView(&msaa_res, Some(&rtv_desc), self.rtv_pool.cpu_handle(rtv_slot));
			}
			self.msaa_color = Some((msaa_res, rtv_slot));
		}

		// Depth buffer
		let depth_desc = D3D12_RESOURCE_DESC {
			Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
			Alignment: 0,
			Width: self.width as u64,
			Height: self.height,
			DepthOrArraySize: 1,
			MipLevels: 1,
			Format: DXGI_FORMAT_D32_FLOAT,
			SampleDesc: DXGI_SAMPLE_DESC {
				Count: sample_cnt,
				Quality: 0,
			},
			Layout: D3D12_TEXTURE_LAYOUT_UNKNOWN,
			Flags: D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL,
		};
		let heap_props = default_heap_props(D3D12_HEAP_TYPE_DEFAULT);
		let mut depth_res: Option<ID3D12Resource> = None;
		unsafe {
			self.device
				.CreateCommittedResource(
					&heap_props,
					D3D12_HEAP_FLAG_NONE,
					&depth_desc,
					D3D12_RESOURCE_STATE_DEPTH_WRITE,
					None,
					&mut depth_res,
				)
				.map_err(|e| RhiError::ResourceCreation(format!("D3D12 swapchain depth failed: {e}")))?;
		}
		let depth_res = depth_res.unwrap();
		let dsv_slot = self.dsv_pool.alloc()?;
		let dsv_desc = D3D12_DEPTH_STENCIL_VIEW_DESC {
			Format: DXGI_FORMAT_D32_FLOAT,
			ViewDimension: if sample_cnt > 1 {
				D3D12_DSV_DIMENSION_TEXTURE2DMS
			} else {
				D3D12_DSV_DIMENSION_TEXTURE2D
			},
			Flags: D3D12_DSV_FLAG_NONE,
			Anonymous: if sample_cnt > 1 {
				D3D12_DEPTH_STENCIL_VIEW_DESC_0 {
					Texture2DMS: D3D12_TEX2DMS_DSV { UnusedField_NothingToDefine: 0 },
				}
			} else {
				D3D12_DEPTH_STENCIL_VIEW_DESC_0 {
					Texture2D: D3D12_TEX2D_DSV { MipSlice: 0 },
				}
			},
		};
		unsafe {
			self.device
				.CreateDepthStencilView(&depth_res, Some(&dsv_desc), self.dsv_pool.cpu_handle(dsv_slot));
		}
		let dsv_handle = self.dsv_pool.cpu_handle(dsv_slot);
		self.depth_buf = Some((depth_res.clone(), dsv_slot));

		for i in 0..BACKBUFFER_COUNT {
			let bb: ID3D12Resource = unsafe {
				self.swapchain
					.GetBuffer(i)
					.map_err(|e| RhiError::ResourceCreation(format!("DXGI GetBuffer({i}) failed: {e}")))?
			};
			let rtv_slot = self.rtv_pool.alloc()?;
			let rtv_desc = D3D12_RENDER_TARGET_VIEW_DESC {
				Format: DXGI_FORMAT_B8G8R8A8_UNORM,
				ViewDimension: D3D12_RTV_DIMENSION_TEXTURE2D,
				Anonymous: D3D12_RENDER_TARGET_VIEW_DESC_0 {
					Texture2D: D3D12_TEX2D_RTV {
						MipSlice: 0,
						PlaneSlice: 0,
					},
				},
			};
			unsafe {
				self.device
					.CreateRenderTargetView(&bb, Some(&rtv_desc), self.rtv_pool.cpu_handle(rtv_slot));
			}

			let color_target = if let Some((msaa_res, msaa_slot)) = &self.msaa_color {
				DxColorTarget {
					image: msaa_res.clone(),
					rtv_handle: self.rtv_pool.cpu_handle(*msaa_slot),
					format: Format::BGRA8Unorm,
					load_op: LoadOp::Clear,
					clear_color: [0.0, 0.0, 0.0, 1.0],
					resolve_image: Some(bb.clone()),
					tracked: None,
					resolve_tracked: None,
				}
			} else {
				DxColorTarget {
					image: bb.clone(),
					rtv_handle: self.rtv_pool.cpu_handle(rtv_slot),
					format: Format::BGRA8Unorm,
					load_op: LoadOp::Clear,
					clear_color: [0.0, 0.0, 0.0, 1.0],
					resolve_image: None,
					tracked: None,
					resolve_tracked: None,
				}
			};

			let depth_target = DxDepthTarget {
				image: depth_res.clone(),
				dsv_handle,
				format: Format::Depth32f,
				load_op: LoadOp::Clear,
				clear_depth: 1.0,
				clear_stencil: 0,
				read_only: false,
				tracked: None,
			};

			self.backbuffers.push(bb);
			self.backbuffer_rtvs.push(rtv_slot);
			self.render_targets.push(DxRenderTarget {
				width: self.width,
				height: self.height,
				samples: self.samples,
				colors: vec![color_target],
				depth: Some(depth_target),
			});
		}

		Ok(())
	}
}

impl Swapchain for DxSwapchain {
	fn resize(&mut self, width: u32, height: u32) {
		self.wait_idle();
		self.release_targets();
		self.width = width.max(1);
		self.height = height.max(1);
		unsafe {
			let _ = self
				.swapchain
				.ResizeBuffers(
					BACKBUFFER_COUNT,
					self.width,
					self.height,
					DXGI_FORMAT_B8G8R8A8_UNORM,
					DXGI_SWAP_CHAIN_FLAG(0),
				);
		}
		let _ = self.rebuild_targets();
	}

	fn set_msaa(&mut self, samples: MsaaSamples) {
		if self.samples != samples {
			self.wait_idle();
			self.samples = samples;
			let _ = self.rebuild_targets();
		}
	}

	fn msaa_samples(&self) -> MsaaSamples {
		self.samples
	}

	fn try_acquire_next_image(&mut self) -> RhiResult<u32> {
		Ok(unsafe { self.swapchain.GetCurrentBackBufferIndex() })
	}

	fn extent(&self) -> (u32, u32) {
		(self.width, self.height)
	}

	fn try_present(&mut self, _cmd: &dyn Command, _image_index: u32) -> RhiResult<()> {
		let sync_interval = if self.vsync { 1 } else { 0 };
		unsafe {
			self.swapchain
				.Present(sync_interval, DXGI_PRESENT(0))
				.ok()
				.map_err(|e| RhiError::BackendError(format!("DXGI Present failed: {e}")))?;
		}
		self.wait_idle();
		Ok(())
	}

	fn image_count(&self) -> u32 {
		BACKBUFFER_COUNT
	}

	fn render_target(&self, index: u32) -> Option<&dyn RenderTarget> {
		self.render_targets.get(index as usize).map(|rt| rt as &dyn RenderTarget)
	}

	fn vsync(&self) -> bool {
		self.vsync
	}

	fn color_format(&self) -> Format {
		Format::BGRA8Unorm
	}
}
