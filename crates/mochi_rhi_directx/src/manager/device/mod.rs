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

use mochi_rhi::{
	Allocator, Buffer, CommandManager, Device, DeviceBuilder, DeviceOptions, ExportableTarget, ExternalMemoryHandle, Format,
	ImportedTexture, PipelineManager, QueryPool, Queue, QueueGroup, RenderTarget, RenderTargetBuilder, RhiError, RhiResult,
	Sampler2, ShaderFormat, Surface, Swapchain, Uploader, View2,
};
use raw_window_handle::{DisplayHandle, WindowHandle};
use windows::{
	Win32::{
		Foundation::{CloseHandle, HANDLE},
		Graphics::{
			Direct3D::D3D_FEATURE_LEVEL_12_0,
			Direct3D12::{
				D3D12_COMMAND_LIST_TYPE_DIRECT, D3D12_COMMAND_QUEUE_DESC, D3D12_COMMAND_QUEUE_FLAG_NONE,
				D3D12_DESCRIPTOR_HEAP_TYPE_DSV, D3D12_DESCRIPTOR_HEAP_TYPE_RTV, D3D12_FENCE_FLAG_NONE, D3D12GetDebugInterface,
				D3D12CreateDevice, ID3D12CommandQueue, ID3D12Debug, ID3D12Device, ID3D12Fence,
			},
			Dxgi::{
				CreateDXGIFactory2, DXGI_ADAPTER_FLAG_SOFTWARE, DXGI_CREATE_FACTORY_DEBUG, DXGI_CREATE_FACTORY_FLAGS,
				DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE, IDXGIAdapter1, IDXGIFactory6,
			},
		},
		System::Threading::{CreateEventW, INFINITE, WaitForSingleObject},
	},
};

use crate::{
	DxAllocator, DxCommandManager, DxExportableTarget, DxPipelineManager, DxQueryPool, DxRenderTarget, DxSampler2, DxSurface, DxSwapchain,
	DxUploader, DxView2,
};


mod bindless;
pub(crate) use bindless::*;


#[derive(Default)]
pub struct DxDeviceBuilder;

impl DeviceBuilder for DxDeviceBuilder {
	fn name(&self) -> &'static str {
		"DirectX 12"
	}

	fn build(
		&self,
		_app_name: &str,
		_major: u16,
		_minor: u16,
		_patch: u16,
		options: DeviceOptions,
	) -> RhiResult<Box<dyn Device>> {
		let mut factory_flags = DXGI_CREATE_FACTORY_FLAGS(0);
		if options.validation {
			let mut debug: Option<ID3D12Debug> = None;
			if unsafe { D3D12GetDebugInterface(&mut debug) }.is_ok()
				&& let Some(dbg) = debug
			{
				unsafe { dbg.EnableDebugLayer() };
				factory_flags |= DXGI_CREATE_FACTORY_DEBUG;
			}
		}

		let factory: IDXGIFactory6 = unsafe {
			CreateDXGIFactory2(factory_flags)
				.map_err(|e| RhiError::InitializationFailed(format!("DXGI CreateDXGIFactory2 failed: {e}")))?
		};

		let mut chosen_device: Option<ID3D12Device> = None;
		let mut idx = 0u32;
		while let Ok(adapter) = unsafe { factory.EnumAdapterByGpuPreference::<IDXGIAdapter1>(idx, DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE) } {
			idx += 1;
			let Ok(desc) = (unsafe { adapter.GetDesc1() }) else {
				continue;
			};
			if (desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32) != 0 {
				continue;
			}
			let mut dev: Option<ID3D12Device> = None;
			if unsafe { D3D12CreateDevice(&adapter, D3D_FEATURE_LEVEL_12_0, &mut dev) }.is_ok()
				&& let Some(d) = dev
			{
				chosen_device = Some(d);
				break;
			}
		}

		let device = match chosen_device {
			Some(d) => d,
			None => {
				let mut dev: Option<ID3D12Device> = None;
				unsafe {
					D3D12CreateDevice(None, D3D_FEATURE_LEVEL_12_0, &mut dev)
						.map_err(|e| RhiError::InitializationFailed(format!("D3D12CreateDevice failed: {e}")))?;
				}
				dev.ok_or_else(|| RhiError::InitializationFailed("D3D12CreateDevice returned null".to_string()))?
			}
		};

		let queue_desc = D3D12_COMMAND_QUEUE_DESC {
			Type: D3D12_COMMAND_LIST_TYPE_DIRECT,
			Priority: 0,
			Flags: D3D12_COMMAND_QUEUE_FLAG_NONE,
			NodeMask: 0,
		};
		let direct_queue: ID3D12CommandQueue = unsafe {
			device
				.CreateCommandQueue(&queue_desc)
				.map_err(|e| RhiError::InitializationFailed(format!("D3D12 CreateCommandQueue failed: {e}")))?
		};

		let fence: ID3D12Fence = unsafe {
			device
				.CreateFence(0, D3D12_FENCE_FLAG_NONE)
				.map_err(|e| RhiError::InitializationFailed(format!("D3D12 CreateFence failed: {e}")))?
		};
		let fence_event = unsafe {
			CreateEventW(None, false, false, None)
				.map_err(|e| RhiError::InitializationFailed(format!("Win32 CreateEventW failed: {e}")))?
		};

		let rtv_pool = Arc::new(CpuDescriptorPool::new(&device, D3D12_DESCRIPTOR_HEAP_TYPE_RTV, 1024)?);
		let dsv_pool = Arc::new(CpuDescriptorPool::new(&device, D3D12_DESCRIPTOR_HEAP_TYPE_DSV, 256)?);
		let bindless = Arc::new(BindlessHeaps::new(&device)?);

		let q = Queue::new(0);
		let mut graphic_q = QueueGroup::new();
		graphic_q.add_primary(q.clone());
		let mut compute_q = QueueGroup::new();
		compute_q.add_primary(q.clone());
		let mut transfer_q = QueueGroup::new();
		transfer_q.add_primary(q.clone());

		Ok(Box::new(DxDevice {
			factory,
			device,
			direct_queue,
			fence,
			fence_value: AtomicU64::new(0),
			fence_event: Mutex::new(SendHandle(fence_event)),
			rtv_pool,
			dsv_pool,
			bindless,
			main_q: q,
			graphic_q,
			compute_q,
			transfer_q,
		}))
	}
}

pub(crate) struct SendHandle(pub HANDLE);
unsafe impl Send for SendHandle {}
unsafe impl Sync for SendHandle {}

impl Drop for SendHandle {
	fn drop(&mut self) {
		if !self.0.is_invalid() {
			unsafe {
				let _ = CloseHandle(self.0);
			}
		}
	}
}

pub(crate) struct DxDevice {
	pub factory: IDXGIFactory6,
	pub device: ID3D12Device,
	pub direct_queue: ID3D12CommandQueue,
	pub fence: ID3D12Fence,
	pub fence_value: AtomicU64,
	pub fence_event: Mutex<SendHandle>,
	pub rtv_pool: Arc<CpuDescriptorPool>,
	pub dsv_pool: Arc<CpuDescriptorPool>,
	pub bindless: Arc<BindlessHeaps>,
	pub main_q: Queue,
	pub graphic_q: QueueGroup,
	pub compute_q: QueueGroup,
	pub transfer_q: QueueGroup,
}

impl DxDevice {
	pub(crate) fn wait_gpu(&self) {
		let val = self.fence_value.fetch_add(1, Ordering::SeqCst) + 1;
		let event = self.fence_event.lock().unwrap();
		unsafe {
			if self.direct_queue.Signal(&self.fence, val).is_ok() && self.fence.GetCompletedValue() < val {
				let _ = self.fence.SetEventOnCompletion(val, event.0);
				WaitForSingleObject(event.0, INFINITE);
			}
		}
	}
}

impl Device for DxDevice {
	fn wait_idle(&self) {
		self.wait_gpu();
	}

	fn shader_format(&self) -> ShaderFormat {
		ShaderFormat::Dxil
	}

	fn main_q(&self) -> &Queue {
		&self.main_q
	}

	fn graphic_q(&self) -> &QueueGroup {
		&self.graphic_q
	}

	fn compute_q(&self) -> &QueueGroup {
		&self.compute_q
	}

	fn transfer_q(&self) -> &QueueGroup {
		&self.transfer_q
	}

	fn descriptor_heap(&self) -> Option<&dyn Buffer> {
		None
	}

	fn init_descriptor_heap(&self, _alloc: &dyn Allocator) {
		self.bindless.init_default_samplers(&self.device);
	}

	fn fini_descriptor_heap(&self) {}

	fn create_allocator(&self) -> RhiResult<Box<dyn Allocator>> {
		Ok(Box::new(DxAllocator::new(
			self.device.clone(),
			self.rtv_pool.clone(),
			self.dsv_pool.clone(),
			self.bindless.clone(),
		)))
	}

	fn create_pipeline_manager(&self) -> RhiResult<Box<dyn PipelineManager>> {
		Ok(Box::new(DxPipelineManager::new(self.device.clone())))
	}

	fn create_command_manager(&self) -> RhiResult<Box<dyn CommandManager>> {
		Ok(Box::new(DxCommandManager::new(
			self.device.clone(),
			self.direct_queue.clone(),
			self.bindless.clone(),
		)?))
	}

	fn create_uploader(&self, alloca: Arc<dyn Allocator>, cmd_mng: Arc<dyn CommandManager>) -> RhiResult<Box<dyn Uploader>> {
		Ok(Box::new(DxUploader::new(alloca, cmd_mng)))
	}

	fn create_render_target(&self, desc: RenderTargetBuilder) -> Box<dyn RenderTarget> {
		Box::new(DxRenderTarget::from_builder(desc))
	}

	fn create_timestamp_query_pool(&self, count: u32) -> RhiResult<Box<dyn QueryPool>> {
		Ok(Box::new(DxQueryPool::new(&self.device, &self.direct_queue, count)?))
	}

	fn create_surface(&self, window: WindowHandle<'_>, _display: DisplayHandle<'_>) -> RhiResult<Box<dyn Surface>> {
		Ok(Box::new(DxSurface::new(window)?))
	}

	fn create_swapchain(&self, surface: &dyn Surface, width: u32, height: u32, vsync: bool) -> RhiResult<Box<dyn Swapchain>> {
		let dx_surface = surface
			.as_any()
			.downcast_ref::<DxSurface>()
			.ok_or_else(|| RhiError::SurfaceCreation("Invalid surface type for DirectX 12".to_string()))?;
		Ok(Box::new(DxSwapchain::new(
			self.factory.clone(),
			self.device.clone(),
			self.direct_queue.clone(),
			self.rtv_pool.clone(),
			self.dsv_pool.clone(),
			dx_surface.hwnd,
			width,
			height,
			vsync,
		)?))
	}

	fn write_texture_descriptor(&self, view: &dyn View2) -> u32 {
		let slot = self.bindless.alloc_srv_slot();
		self.update_texture_descriptor(slot, view);
		slot
	}

	fn update_texture_descriptor(&self, id: u32, view: &dyn View2) {
		if let Some(v) = view.as_any().downcast_ref::<DxView2>() {
			self.bindless
				.write_texture_srv(&self.device, id, &v.resource, v.format, v.view_type, v.range);
		}
	}

	fn write_cubemap_descriptor(&self, view: &dyn View2) -> u32 {
		let slot = self.bindless.alloc_srv_slot();
		self.update_cubemap_descriptor(slot, view);
		slot
	}

	fn update_cubemap_descriptor(&self, id: u32, view: &dyn View2) {
		if let Some(v) = view.as_any().downcast_ref::<DxView2>() {
			self.bindless
				.write_texture_srv(&self.device, id, &v.resource, v.format, v.view_type, v.range);
		}
	}

	fn write_volume_descriptor(&self, view: &dyn View2) -> u32 {
		self.write_texture_descriptor(view)
	}

	fn update_volume_descriptor(&self, id: u32, view: &dyn View2) {
		self.update_texture_descriptor(id, view);
	}

	fn write_storage_volume_descriptor(&self, view: &dyn View2) -> u32 {
		let slot = self.bindless.alloc_srv_slot();
		self.update_storage_volume_descriptor(slot, view);
		slot
	}

	fn update_storage_volume_descriptor(&self, id: u32, view: &dyn View2) {
		if let Some(v) = view.as_any().downcast_ref::<DxView2>() {
			self.bindless.write_volume_uav(&self.device, id, &v.resource, v.format, v.range.base_mip_level);
		}
	}

	fn write_sampler_descriptor(&self, sampler: &dyn Sampler2) -> u32 {
		let slot = self.bindless.alloc_sampler_slot();
		self.update_sampler_descriptor(slot, sampler);
		slot
	}

	fn update_sampler_descriptor(&self, id: u32, sampler: &dyn Sampler2) {
		if let Some(s) = sampler.as_any().downcast_ref::<DxSampler2>() {
			self.bindless.write_sampler(&self.device, id, &s.desc);
		}
	}

	fn create_exportable_target(&self, width: u32, height: u32, format: Format) -> RhiResult<Box<dyn ExportableTarget>> {
		Ok(Box::new(DxExportableTarget::new(
			&self.device,
			self.rtv_pool.clone(),
			width,
			height,
			format,
		)?))
	}

	fn import_external_texture(
		&self,
		_handle: ExternalMemoryHandle,
		_allocation_size: u64,
		_width: u32,
		_height: u32,
		_format: Format,
		_existing_texture_id: Option<u32>,
	) -> RhiResult<Box<dyn ImportedTexture>> {
		Err(RhiError::Unsupported("import_external_texture is not implemented for DirectX 12".to_string()))
	}

	fn adapter_luid(&self) -> Option<[u8; 8]> {
		let luid = unsafe { self.device.GetAdapterLuid() };
		let mut bytes = [0u8; 8];
		bytes[..4].copy_from_slice(&luid.LowPart.to_le_bytes());
		bytes[4..].copy_from_slice(&luid.HighPart.to_le_bytes());
		Some(bytes)
	}
}
