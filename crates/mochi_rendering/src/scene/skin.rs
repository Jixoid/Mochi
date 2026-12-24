// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::collections::HashMap;

use mochi_animation::Skeleton;
use mochi_ecs::{Entity, World};
use mochi_math::Mat3x4;
use mochi_rhi as rhi;


const FRAMES: usize = 2;

struct SkinBuffers {
	buffers: [Option<Box<dyn rhi::Buffer>>; FRAMES],
	active: usize,
	/// Holds the pose of the last frame.
	previous: Option<usize>,
	seen: bool,
}

/// GPU joint-matrix buffers for every entity with a [`Skeleton`], double-buffered so the CPU can write next frame's
/// pose while the GPU reads the current one. Entries are dropped once their entity no longer has a skeleton.
#[derive(Default)]
pub(crate) struct SkinCache {
	entries: HashMap<Entity, SkinBuffers>,
}

impl SkinCache {
	pub(crate) fn update(&mut self, world: &World, alloc: &dyn rhi::Allocator, uploader: &dyn rhi::Uploader, frame_index: usize) {
		for skin in self.entries.values_mut() {
			skin.seen = false;
		}
		let slot = frame_index % FRAMES;
		for (entity, skeleton) in world.query::<&Skeleton>().iter() {
			if skeleton.joint_matrices.is_empty() {
				continue;
			}
			let skin = self.entries.entry(entity).or_insert_with(|| SkinBuffers {
				buffers: [None, None],
				active: slot,
				previous: None,
				seen: false,
			});
			skin.seen = true;
			skin.previous = (skin.active != slot).then_some(skin.active);
			skin.active = slot;

			let bytes = unsafe {
				std::slice::from_raw_parts(
					skeleton.joint_matrices.as_ptr() as *const u8,
					std::mem::size_of_val::<[Mat3x4<f32>]>(&skeleton.joint_matrices),
				)
			};
			let size = bytes.len() as u64;
			if skin.buffers[slot].as_ref().is_none_or(|b| b.size() < size) {
				skin.buffers[slot] = Some(
					rhi::BufferBuilder::new(size.max(256))
						.usage(rhi::BufferUsage::StorageBuffer | rhi::BufferUsage::DeviceAddress)
						.create(rhi::AllocationCreate::Mapped)
						.location(rhi::AllocationLocation::Auto)
						.build(alloc),
				);
			}
			if let Some(buf) = &mut skin.buffers[slot] {
				rhi::UploadBufferBuilder::new(buf.as_mut(), bytes)
					.time(rhi::TransferTime::Now)
					.upload(uploader);
			}
		}
		self.entries.retain(|_, skin| skin.seen);
	}

	/// Device address of the joints the entity had in the last frame, or 0 when they are gone.
	pub(crate) fn previous_address(&self, entity: Entity) -> u64 {
		self
			.entries
			.get(&entity)
			.and_then(|s| s.buffers[s.previous?].as_ref())
			.map_or(0, |b| b.address())
	}

	/// Device address of the entity's current joint buffer, or 0 when it has none.
	pub(crate) fn address(&self, entity: Entity) -> u64 {
		self
			.entries
			.get(&entity)
			.and_then(|s| s.buffers[s.active].as_ref())
			.map_or(0, |b| b.address())
	}
}
