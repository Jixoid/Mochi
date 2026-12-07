// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with QW. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use std::collections::HashMap;
use std::sync::Arc;
use crate::instance::MaterialInstance;
use crate::types::PbrMaterialGpuData;
use mochi_rhi::{self as rhi, AllocationCreate, AllocationLocation, BufferBuilder, BufferUsage, TransferTime, UploadBufferBuilder};


pub struct MaterialStorage {
	materials: HashMap<u32, (Arc<MaterialInstance>, usize)>,
	gpu_data: Vec<PbrMaterialGpuData>,
	gpu_buffer: Option<Box<dyn rhi::Buffer>>,
	dirty_slots: Vec<usize>,
	full_upload_needed: bool,
}

impl MaterialStorage {
	pub fn new() -> Self {
		Self {
			materials: HashMap::new(),
			gpu_data: Vec::new(),
			gpu_buffer: None,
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
		self.materials.insert(id, (material, slot));
		self.dirty_slots.push(slot);
		slot as u32
	}

	pub fn get_slot(&self, id: u32) -> Option<u32> {
		self.materials.get(&id).map(|(_, slot)| *slot as u32)
	}

	pub fn update_gpu(&mut self, alloc: &dyn rhi::Allocator, uploader: &dyn rhi::Uploader) {
		if self.gpu_data.is_empty() {
			return;
		}

		// Only lock & inspect materials whose atomic dirty flag was set
		for (mat, slot) in self.materials.values() {
			if mat.take_dirty() {
				let current = mat.to_gpu_data();
				if self.gpu_data[*slot] != current {
					self.gpu_data[*slot] = current;
					self.dirty_slots.push(*slot);
				}
			}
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
		} else if !self.dirty_slots.is_empty() {
			if let Some(buffer) = &mut self.gpu_buffer {
				let mut min_offset = usize::MAX;
				let mut max_end = 0usize;
				if let Ok(mut guard) = buffer.as_mut().mapped() {
					let dst = &mut *guard;
					for &slot in &self.dirty_slots {
						let start = slot * stride;
						let end = start + stride;
						if end <= dst.len() {
							let slot_bytes = unsafe {
								std::slice::from_raw_parts(&self.gpu_data[slot] as *const PbrMaterialGpuData as *const u8, stride)
							};
							dst[start..end].copy_from_slice(slot_bytes);
							min_offset = min_offset.min(start);
							max_end = max_end.max(end);
						}
					}
				}
				if min_offset < max_end {
					buffer.flush(min_offset as u64..max_end as u64);
				}
			}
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
