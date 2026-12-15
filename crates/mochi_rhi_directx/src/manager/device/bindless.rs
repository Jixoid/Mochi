// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use std::sync::Mutex;

use mochi_rhi::{RhiError, RhiResult};
use windows::Win32::Graphics::{
	Direct3D12::{
		D3D12_BUFFER_SRV, D3D12_BUFFER_SRV_FLAG_RAW, D3D12_BUFFER_UAV, D3D12_BUFFER_UAV_FLAG_RAW,
		D3D12_COMPARISON_FUNC_LESS_EQUAL, D3D12_CPU_DESCRIPTOR_HANDLE, D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
		D3D12_DESCRIPTOR_HEAP_DESC, D3D12_DESCRIPTOR_HEAP_FLAG_NONE, D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
		D3D12_DESCRIPTOR_HEAP_TYPE, D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV, D3D12_DESCRIPTOR_HEAP_TYPE_SAMPLER,
		D3D12_FILTER_COMPARISON_MIN_MAG_LINEAR_MIP_POINT, D3D12_FILTER_MIN_MAG_MIP_LINEAR,
		D3D12_FILTER_MIN_MAG_MIP_POINT, D3D12_RESOURCE_DIMENSION_TEXTURE2D,
		D3D12_SAMPLER_DESC, D3D12_SHADER_RESOURCE_VIEW_DESC, D3D12_SHADER_RESOURCE_VIEW_DESC_0, D3D12_SRV_DIMENSION_BUFFER,
		D3D12_SRV_DIMENSION_TEXTURE2D, D3D12_SRV_DIMENSION_TEXTURE2DARRAY, D3D12_SRV_DIMENSION_TEXTURECUBE,
		D3D12_TEX2D_ARRAY_SRV, D3D12_TEX2D_SRV, D3D12_TEXCUBE_SRV, D3D12_TEXTURE_ADDRESS_MODE_BORDER,
		D3D12_TEXTURE_ADDRESS_MODE_CLAMP, D3D12_TEXTURE_ADDRESS_MODE_WRAP, D3D12_UAV_DIMENSION_BUFFER,
		D3D12_UNORDERED_ACCESS_VIEW_DESC, D3D12_UNORDERED_ACCESS_VIEW_DESC_0, ID3D12DescriptorHeap, ID3D12Device,
		ID3D12Resource,
	},
	Dxgi::Common::DXGI_FORMAT_R32_TYPELESS,
};

use crate::{is_depth_format, to_dxgi_format, to_dxgi_srv_format};
use mochi_rhi::{Format, ImageSubresourceRange, View2Type};


pub struct CpuDescriptorPool {
	_heap: ID3D12DescriptorHeap,
	cpu_start: usize,
	stride: u32,
	capacity: u32,
	state: Mutex<PoolState>,
}

struct PoolState {
	next: u32,
	free: Vec<u32>,
}

impl CpuDescriptorPool {
	pub fn new(device: &ID3D12Device, ty: D3D12_DESCRIPTOR_HEAP_TYPE, capacity: u32) -> RhiResult<Self> {
		let desc = D3D12_DESCRIPTOR_HEAP_DESC {
			Type: ty,
			NumDescriptors: capacity,
			Flags: D3D12_DESCRIPTOR_HEAP_FLAG_NONE,
			NodeMask: 0,
		};
		let heap: ID3D12DescriptorHeap = unsafe {
			device
				.CreateDescriptorHeap(&desc)
				.map_err(|e| RhiError::ResourceCreation(format!("D3D12 CreateDescriptorHeap failed: {e}")))?
		};
		let cpu_start = unsafe { heap.GetCPUDescriptorHandleForHeapStart() }.ptr;
		let stride = unsafe { device.GetDescriptorHandleIncrementSize(ty) };
		Ok(Self {
			_heap: heap,
			cpu_start,
			stride,
			capacity,
			state: Mutex::new(PoolState { next: 0, free: Vec::new() }),
		})
	}

	pub fn alloc(&self) -> RhiResult<u32> {
		let mut s = self.state.lock().unwrap();
		if let Some(id) = s.free.pop() {
			return Ok(id);
		}
		if s.next >= self.capacity {
			return Err(RhiError::ResourceCreation("D3D12 CPU descriptor pool exhausted".to_string()));
		}
		let id = s.next;
		s.next += 1;
		Ok(id)
	}

	pub fn free(&self, slot: u32) {
		self.state.lock().unwrap().free.push(slot);
	}

	pub fn cpu_handle(&self, slot: u32) -> D3D12_CPU_DESCRIPTOR_HANDLE {
		D3D12_CPU_DESCRIPTOR_HANDLE {
			ptr: self.cpu_start + (slot as usize) * (self.stride as usize),
		}
	}
}

pub const BINDLESS_RESOURCE_CAPACITY: u32 = 65536;
pub const BINDLESS_SAMPLER_CAPACITY: u32 = 2048;

pub struct BindlessHeaps {
	pub resource_heap: ID3D12DescriptorHeap,
	pub sampler_heap: ID3D12DescriptorHeap,
	res_cpu_start: usize,
	res_stride: u32,
	smp_cpu_start: usize,
	smp_stride: u32,
	res_next: Mutex<u32>,
	smp_next: Mutex<u32>,
}

impl BindlessHeaps {
	pub fn new(device: &ID3D12Device) -> RhiResult<Self> {
		let res_desc = D3D12_DESCRIPTOR_HEAP_DESC {
			Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
			NumDescriptors: BINDLESS_RESOURCE_CAPACITY,
			Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
			NodeMask: 0,
		};
		let resource_heap: ID3D12DescriptorHeap = unsafe {
			device
				.CreateDescriptorHeap(&res_desc)
				.map_err(|e| RhiError::ResourceCreation(format!("D3D12 bindless resource heap failed: {e}")))?
		};

		let smp_desc = D3D12_DESCRIPTOR_HEAP_DESC {
			Type: D3D12_DESCRIPTOR_HEAP_TYPE_SAMPLER,
			NumDescriptors: BINDLESS_SAMPLER_CAPACITY,
			Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
			NodeMask: 0,
		};
		let sampler_heap: ID3D12DescriptorHeap = unsafe {
			device
				.CreateDescriptorHeap(&smp_desc)
				.map_err(|e| RhiError::ResourceCreation(format!("D3D12 bindless sampler heap failed: {e}")))?
		};

		let res_cpu_start = unsafe { resource_heap.GetCPUDescriptorHandleForHeapStart() }.ptr;
		let res_stride = unsafe { device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV) };

		let smp_cpu_start = unsafe { sampler_heap.GetCPUDescriptorHandleForHeapStart() }.ptr;
		let smp_stride = unsafe { device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_SAMPLER) };

		Ok(Self {
			resource_heap,
			sampler_heap,
			res_cpu_start,
			res_stride,
			smp_cpu_start,
			smp_stride,
			// Reserve slot 0 as null sentinel (matches Vulkan's 0 = no shadow texture convention)
			res_next: Mutex::new(1),
			// Reserve slots 0..4 for SAMPLER_LINEAR_CLAMP / NEAREST_CLAMP / LINEAR_REPEAT / SHADOW_BORDER
			smp_next: Mutex::new(4),
		})
	}

	pub fn res_cpu(&self, slot: u32) -> D3D12_CPU_DESCRIPTOR_HANDLE {
		D3D12_CPU_DESCRIPTOR_HANDLE {
			ptr: self.res_cpu_start + (slot as usize) * (self.res_stride as usize),
		}
	}

	pub fn smp_cpu(&self, slot: u32) -> D3D12_CPU_DESCRIPTOR_HANDLE {
		D3D12_CPU_DESCRIPTOR_HANDLE {
			ptr: self.smp_cpu_start + (slot as usize) * (self.smp_stride as usize),
		}
	}

	pub fn alloc_srv_slot(&self) -> u32 {
		let mut next = self.res_next.lock().unwrap();
		assert!(*next < BINDLESS_RESOURCE_CAPACITY, "D3D12 bindless resource heap full");
		let slot = *next;
		*next += 1;
		slot
	}

	/// Allocates a contiguous pair `(idx, idx + 1)` for `ByteAddressBuffer` (SRV) and `RWByteAddressBuffer` (UAV).
	pub fn alloc_bda_pair(&self) -> u32 {
		let mut next = self.res_next.lock().unwrap();
		assert!(*next + 1 < BINDLESS_RESOURCE_CAPACITY, "D3D12 bindless resource heap full");
		let idx = *next;
		*next += 2;
		idx
	}

	pub fn alloc_sampler_slot(&self) -> u32 {
		let mut next = self.smp_next.lock().unwrap();
		assert!(*next < BINDLESS_SAMPLER_CAPACITY, "D3D12 bindless sampler heap full");
		let slot = *next;
		*next += 1;
		slot
	}

	pub fn write_bda_descriptors(&self, device: &ID3D12Device, idx: u32, resource: &ID3D12Resource, size_bytes: u64, writable: bool) {
		let num_u32 = size_bytes.div_ceil(4).max(1) as u32;
		let srv_desc = D3D12_SHADER_RESOURCE_VIEW_DESC {
			Format: DXGI_FORMAT_R32_TYPELESS,
			ViewDimension: D3D12_SRV_DIMENSION_BUFFER,
			Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
			Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
				Buffer: D3D12_BUFFER_SRV {
					FirstElement: 0,
					NumElements: num_u32,
					StructureByteStride: 0,
					Flags: D3D12_BUFFER_SRV_FLAG_RAW,
				},
			},
		};
		unsafe {
			device.CreateShaderResourceView(resource, Some(&srv_desc), self.res_cpu(idx));
		}

		if writable {
			let uav_desc = D3D12_UNORDERED_ACCESS_VIEW_DESC {
				Format: DXGI_FORMAT_R32_TYPELESS,
				ViewDimension: D3D12_UAV_DIMENSION_BUFFER,
				Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 {
					Buffer: D3D12_BUFFER_UAV {
						FirstElement: 0,
						NumElements: num_u32,
						StructureByteStride: 0,
						CounterOffsetInBytes: 0,
						Flags: D3D12_BUFFER_UAV_FLAG_RAW,
					},
				},
			};
			unsafe {
				device.CreateUnorderedAccessView(resource, None, Some(&uav_desc), self.res_cpu(idx + 1));
			}
		}
	}

	pub fn write_texture_srv(
		&self,
		device: &ID3D12Device,
		slot: u32,
		resource: &ID3D12Resource,
		format: Format,
		view_type: View2Type,
		range: ImageSubresourceRange,
	) {
		let dxgi_fmt = if is_depth_format(format) {
			to_dxgi_srv_format(format)
		} else {
			to_dxgi_format(format)
		};
		let res_desc = unsafe { resource.GetDesc() };
		let mip_levels = range.level_count.unwrap_or_else(|| (res_desc.MipLevels as u32).saturating_sub(range.base_mip_level));
		let array_layers = range
			.layer_count
			.unwrap_or_else(|| (res_desc.DepthOrArraySize as u32).saturating_sub(range.base_array_layer));

		let mut srv_desc = D3D12_SHADER_RESOURCE_VIEW_DESC {
			Format: dxgi_fmt,
			ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
			Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
			Anonymous: Default::default(),
		};

		if res_desc.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE2D {
			match view_type {
				View2Type::Cube | View2Type::CubeArray => {
					srv_desc.ViewDimension = D3D12_SRV_DIMENSION_TEXTURECUBE;
					srv_desc.Anonymous.TextureCube = D3D12_TEXCUBE_SRV {
						MostDetailedMip: range.base_mip_level,
						MipLevels: mip_levels.max(1),
						ResourceMinLODClamp: 0.0,
					};
				}
				View2Type::D2Array => {
					srv_desc.ViewDimension = D3D12_SRV_DIMENSION_TEXTURE2DARRAY;
					srv_desc.Anonymous.Texture2DArray = D3D12_TEX2D_ARRAY_SRV {
						MostDetailedMip: range.base_mip_level,
						MipLevels: mip_levels.max(1),
						FirstArraySlice: range.base_array_layer,
						ArraySize: array_layers.max(1),
						PlaneSlice: 0,
						ResourceMinLODClamp: 0.0,
					};
				}
				View2Type::D2 => {
					srv_desc.ViewDimension = D3D12_SRV_DIMENSION_TEXTURE2D;
					srv_desc.Anonymous.Texture2D = D3D12_TEX2D_SRV {
						MostDetailedMip: range.base_mip_level,
						MipLevels: mip_levels.max(1),
						PlaneSlice: 0,
						ResourceMinLODClamp: 0.0,
					};
				}
			}
		}

		unsafe {
			device.CreateShaderResourceView(resource, Some(&srv_desc), self.res_cpu(slot));
		}
	}

	pub fn write_sampler(&self, device: &ID3D12Device, slot: u32, desc: &D3D12_SAMPLER_DESC) {
		unsafe {
			device.CreateSampler(desc, self.smp_cpu(slot));
		}
	}

	pub fn init_default_samplers(&self, device: &ID3D12Device) {
		let linear_clamp = D3D12_SAMPLER_DESC {
			Filter: D3D12_FILTER_MIN_MAG_MIP_LINEAR,
			AddressU: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
			AddressV: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
			AddressW: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
			MipLODBias: 0.0,
			MaxAnisotropy: 1,
			ComparisonFunc: windows::Win32::Graphics::Direct3D12::D3D12_COMPARISON_FUNC_NEVER,
			BorderColor: [0.0, 0.0, 0.0, 1.0],
			MinLOD: 0.0,
			MaxLOD: f32::MAX,
		};
		let nearest_clamp = D3D12_SAMPLER_DESC {
			Filter: D3D12_FILTER_MIN_MAG_MIP_POINT,
			..linear_clamp
		};
		let linear_repeat = D3D12_SAMPLER_DESC {
			Filter: D3D12_FILTER_MIN_MAG_MIP_LINEAR,
			AddressU: D3D12_TEXTURE_ADDRESS_MODE_WRAP,
			AddressV: D3D12_TEXTURE_ADDRESS_MODE_WRAP,
			AddressW: D3D12_TEXTURE_ADDRESS_MODE_WRAP,
			MaxAnisotropy: 8,
			..linear_clamp
		};
		let shadow_border = D3D12_SAMPLER_DESC {
			Filter: D3D12_FILTER_COMPARISON_MIN_MAG_LINEAR_MIP_POINT,
			AddressU: D3D12_TEXTURE_ADDRESS_MODE_BORDER,
			AddressV: D3D12_TEXTURE_ADDRESS_MODE_BORDER,
			AddressW: D3D12_TEXTURE_ADDRESS_MODE_BORDER,
			ComparisonFunc: D3D12_COMPARISON_FUNC_LESS_EQUAL,
			BorderColor: [1.0, 1.0, 1.0, 1.0],
			..linear_clamp
		};

		self.write_sampler(device, mochi_rhi::SAMPLER_LINEAR_CLAMP, &linear_clamp);
		self.write_sampler(device, mochi_rhi::SAMPLER_NEAREST_CLAMP, &nearest_clamp);
		self.write_sampler(device, mochi_rhi::SAMPLER_LINEAR_REPEAT, &linear_repeat);
		self.write_sampler(device, mochi_rhi::SAMPLER_SHADOW_BORDER, &shadow_border);
	}
}
