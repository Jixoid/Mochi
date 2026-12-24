// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;
use crate::instance::MaterialInstance;
use crate::types::PbrMaterialGpuData;
use mochi_files::mmaterial::MAX_PARAM_BYTES;
use mochi_rhi::{self as rhi, AllocationCreate, AllocationLocation, BufferBuilder, BufferUsage, TransferTime, UploadBufferBuilder};


pub struct MaterialStorage {
	materials: HashMap<u32, (Arc<MaterialInstance>, usize)>,
	gpu_data: Vec<PbrMaterialGpuData>,
	gpu_buffer: Option<Box<dyn rhi::Buffer>>,
	/// The parameters of each slot, `MAX_PARAM_BYTES` for every one; what a material does not set is zero.
	params: Vec<u8>,
	params_buffer: Option<Box<dyn rhi::Buffer>>,
	dirty_slots: Vec<usize>,
	full_upload_needed: bool,
}

impl MaterialStorage {
	pub fn new() -> Self {
		Self {
			materials: HashMap::new(),
			gpu_data: Vec::new(),
			gpu_buffer: None,
			params: Vec::new(),
			params_buffer: None,
			dirty_slots: Vec::new(),
			full_upload_needed: false,
		}
	}

	pub fn register(&mut self, material: Arc<MaterialInstance>) -> u32 {
		let id = material.id();
		if let Some((_, slot)) = self.materials.get(&id) {
			return *slot as u32;
		}

		let slot = self.gpu_data.len();
		let _ = material.take_dirty();
		self.gpu_data.push(material.to_gpu_data());
		self.params.resize((slot + 1) * MAX_PARAM_BYTES, 0);
		self.write_params(slot, &material.param_bytes());
		self.materials.insert(id, (material, slot));
		self.dirty_slots.push(slot);
		slot as u32
	}

	pub fn get_slot(&self, id: u32) -> Option<u32> {
		self.materials.get(&id).map(|(_, slot)| *slot as u32)
	}

	fn write_params(&mut self, slot: usize, bytes: &[u8]) {
		let start = slot * MAX_PARAM_BYTES;
		let len = bytes.len().min(MAX_PARAM_BYTES);
		self.params[start..start + len].copy_from_slice(&bytes[..len]);
	}

	/// Address of the parameters of `slot`.
	fn params_address(&self, slot: usize) -> u64 {
		self.params_buffer.as_ref().map_or(0, |b| b.address() + (slot * MAX_PARAM_BYTES) as u64)
	}

	pub fn update_gpu(&mut self, alloc: &dyn rhi::Allocator, uploader: &dyn rhi::Uploader) {
		if self.gpu_data.is_empty() {
			return;
		}

		let slots = self.gpu_data.len().max(16);
		if self.params_buffer.as_ref().is_none_or(|b| b.size() < self.params.len() as u64) {
			let buffer = BufferBuilder::new((slots.next_power_of_two() * MAX_PARAM_BYTES) as u64)
				.usage(BufferUsage::StorageBuffer | BufferUsage::DeviceAddress)
				.create(AllocationCreate::Mapped)
				.location(AllocationLocation::Auto)
				.build(alloc);
			self.params_buffer = Some(buffer);
			self.full_upload_needed = true;
		}

		// Only lock & inspect materials whose atomic dirty flag was set
		let changed: Vec<_> = self.materials.values().filter(|(mat, _)| mat.take_dirty()).cloned().collect();
		for (mat, slot) in changed {
			self.write_params(slot, &mat.param_bytes());
			self.gpu_data[slot] = mat.to_gpu_data();
			self.dirty_slots.push(slot);
		}
		if self.full_upload_needed {
			self.dirty_slots = (0..self.gpu_data.len()).collect();
		}
		for i in 0..self.dirty_slots.len() {
			let slot = self.dirty_slots[i];
			self.gpu_data[slot].params_address = self.params_address(slot);
		}
		if let Some(buffer) = &mut self.params_buffer {
			let blocks = self.dirty_slots.iter().map(|&slot| slot * MAX_PARAM_BYTES..(slot + 1) * MAX_PARAM_BYTES);
			copy_ranges(buffer.as_mut(), &self.params, blocks);
		}

		let stride = std::mem::size_of::<PbrMaterialGpuData>();
		let required_size = (stride * self.gpu_data.len().max(16)) as u64;
		let needs_realloc = self.gpu_buffer.as_ref().is_none_or(|b| b.size() < required_size);

		if needs_realloc {
			let new_buffer = BufferBuilder::new(required_size)
				.usage(BufferUsage::StorageBuffer | BufferUsage::DeviceAddress)
				.create(AllocationCreate::Mapped)
				.location(AllocationLocation::Auto)
				.build(alloc);
			self.gpu_buffer = Some(new_buffer);
			self.full_upload_needed = true;
		}

		if self.full_upload_needed {
			if let Some(buffer) = &mut self.gpu_buffer {
				let bytes = unsafe { std::slice::from_raw_parts(self.gpu_data.as_ptr() as *const u8, std::mem::size_of_val(&self.gpu_data[..])) };
				UploadBufferBuilder::new(buffer.as_mut(), bytes)
					.time(TransferTime::Now)
					.upload(uploader);
			}
			self.full_upload_needed = false;
			self.dirty_slots.clear();
		} else if let Some(buffer) = &mut self.gpu_buffer {
			let bytes = unsafe { std::slice::from_raw_parts(self.gpu_data.as_ptr() as *const u8, std::mem::size_of_val(&self.gpu_data[..])) };
			copy_ranges(buffer.as_mut(), bytes, self.dirty_slots.iter().map(|&slot| slot * stride..(slot + 1) * stride));
			self.dirty_slots.clear();
		}
	}

	pub fn buffer_address(&self) -> u64 {
		self.gpu_buffer.as_ref().map_or(0, |b| b.address())
	}
}

impl Default for MaterialStorage {
	fn default() -> Self {
		Self::new()
	}
}


/// Copies each of `ranges` of `src` to the same place in a mapped `buffer`.
fn copy_ranges(buffer: &mut dyn rhi::Buffer, src: &[u8], ranges: impl Iterator<Item = Range<usize>>) {
	let mut written: Option<Range<usize>> = None;
	if let Ok(mut guard) = buffer.mapped() {
		let dst = &mut *guard;
		let len = dst.len();
		for range in ranges.filter(|r| r.end <= len) {
			dst[range.clone()].copy_from_slice(&src[range.clone()]);
			written = Some(written.map_or(range.clone(), |w| w.start.min(range.start)..w.end.max(range.end)));
		}
	}
	if let Some(written) = written {
		buffer.flush(written.start as u64..written.end as u64);
	}
}
