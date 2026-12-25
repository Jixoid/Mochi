// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::collections::HashMap;
use std::sync::Arc;

use mochi_rhi::{
	self as rhi, AccessFlags, ColorAttachmentBuilder, DepthAttachmentBuilder, Image2, Image2Builder, ImageBarrier, ImageLayout, ImageUsage,
	LoadOp, MsaaSamples, PipelineStage, RenderTarget, RenderTargetBuilder, StoreOp, View2, View2Builder, View2Type,
};

use super::{Plan, Resource, ResourceKind, TextureDesc};


/// Entries unused for this many frames are freed (an effect was turned off, the window was resized).
const EVICT_AFTER_FRAMES: u64 = 120;
/// A released texture may still be read by frames in flight: it is destroyed (and its descriptor reused) this many
/// frames later.
const RELEASE_DELAY_FRAMES: u64 = 3;

struct TextureObjects {
	image: Box<dyn Image2>,
	view: Box<dyn View2>,
	descriptor_id: u32,
	storage_id: u32,
}

/// A texture as a pass sees it.
#[derive(Clone)]
pub struct GraphTexture {
	objects: Arc<TextureObjects>,
	pub desc: TextureDesc,
	/// For history textures: whether the last frame of this view wrote it.
	pub has_history: bool,
}

impl GraphTexture {
	pub fn image(&self) -> &dyn Image2 {
		self.objects.image.as_ref()
	}

	pub fn view(&self) -> &dyn View2 {
		self.objects.view.as_ref()
	}

	/// The bindless index shaders sample it with, among the 3D textures for a volume (0 for multisampled textures, which
	/// are not sampled).
	pub fn descriptor_id(&self) -> u32 {
		self.objects.descriptor_id
	}

	/// The bindless index compute shaders write a volume with.
	pub fn storage_id(&self) -> u32 {
		self.objects.storage_id
	}

	/// Records writes of all of a volume between the transitions they need; its old content is lost.
	pub fn record_storage(&self, cmd: &mut dyn rhi::Command, write: impl FnOnce(&mut dyn rhi::Command)) {
		let readers = PipelineStage::ComputeShader | PipelineStage::FragmentShader;
		let barrier = |old_layout, new_layout| {
			let writing = new_layout == ImageLayout::General;
			ImageBarrier {
				image: self.image(),
				src_stage: if writing { readers } else { PipelineStage::ComputeShader },
				src_access: if writing { AccessFlags::empty() } else { AccessFlags::ShaderWrite },
				dst_stage: if writing { PipelineStage::ComputeShader } else { readers },
				dst_access: if writing { AccessFlags::ShaderWrite } else { AccessFlags::ShaderRead },
				old_layout,
				new_layout,
				range: rhi::ImageSubresourceRange::default(),
				aspect: None,
			}
		};
		cmd.pipeline_barrier(&[], &[barrier(ImageLayout::Undefined, ImageLayout::General)]);
		write(cmd);
		cmd.pipeline_barrier(&[], &[barrier(ImageLayout::General, ImageLayout::ShaderReadOnly)]);
	}

	pub fn color_attachment(&self) -> ColorAttachmentBuilder<'_> {
		ColorAttachmentBuilder::new(self.image(), self.view(), self.desc.format)
	}

	pub fn depth_attachment(&self) -> DepthAttachmentBuilder<'_> {
		DepthAttachmentBuilder::new(self.image(), self.view(), self.desc.format)
	}

	/// A render target drawing into just this texture: cleared to `clear` (depth: its first value), or keeping its
	/// content when `None`.
	pub fn render_target(&self, device: &dyn rhi::Device, clear: Option<[f32; 4]>) -> Box<dyn RenderTarget> {
		let load = if clear.is_some() { LoadOp::Clear } else { LoadOp::Load };
		let builder = RenderTargetBuilder::new(self.desc.width, self.desc.height).samples(self.desc.samples);
		if self.desc.is_depth() {
			let mut depth = self.depth_attachment().load_op(load).store_op(StoreOp::Store);
			if let Some(clear) = clear {
				depth = depth.clear_depth(clear[0]);
			}
			builder.depth(depth.build()).build(device)
		} else {
			let mut color = self.color_attachment().load_op(load).store_op(StoreOp::Store);
			if let Some(clear) = clear {
				color = color.clear_color(clear);
			}
			builder.colors(&[color.build()]).build(device)
		}
	}
}

struct PoolEntry {
	desc: TextureDesc,
	objects: Arc<TextureObjects>,
	last_used: u64,
}

struct HistoryEntry {
	desc: TextureDesc,
	halves: [Arc<TextureObjects>; 2],
	current: usize,
	/// The last frame that used it, and the last run of its view that wrote it.
	last_frame: u64,
	last_run: Option<u64>,
	swapped_in: Option<u64>,
}

/// GPU memory behind graph textures, kept across frames: one list of entries per frame-in-flight slot, plus the
/// history textures. Owned by the renderer.
#[derive(Default)]
pub struct TexturePool {
	slots: Vec<Vec<PoolEntry>>,
	histories: HashMap<String, HistoryEntry>,
	free_descriptors: Vec<u32>,
	free_volumes: Vec<u32>,
	free_storage: Vec<u32>,
	released: Vec<(u64, Arc<TextureObjects>)>,
	frame: u64,
	/// The view that histories belong to, and how often each view was drawn.
	view: String,
	runs: HashMap<String, u64>,
}

impl TexturePool {
	pub fn new() -> Self {
		Self::default()
	}

	/// Goes on with the histories of `view`: "" for the frame's own image, which has to be the last one of a frame.
	pub(crate) fn set_view(&mut self, view: &str) {
		self.view.clear();
		self.view.push_str(view);
	}

	fn history_key(&self, key: &str) -> String {
		format!("{}/{key}", self.view)
	}

	fn run(&self) -> u64 {
		self.runs.get(&self.view).copied().unwrap_or(0)
	}

	pub(crate) fn slot_descs(&self, slot: usize) -> Vec<TextureDesc> {
		self.slots.get(slot).map(|entries| entries.iter().map(|e| e.desc).collect()).unwrap_or_default()
	}

	/// Number of textures the pool holds (both slots and histories), for statistics.
	pub fn texture_count(&self) -> usize {
		self.slots.iter().map(Vec::len).sum::<usize>() + self.histories.len() * 2
	}

	fn create(&mut self, gpu: &rhi::GpuContext, desc: TextureDesc) -> Arc<TextureObjects> {
		if desc.is_volume() {
			return self.create_volume(gpu, desc);
		}
		let alloc = gpu.allocator.as_ref();
		let mut usage = if desc.is_depth() { ImageUsage::DepthStencilAttachment } else { ImageUsage::ColorAttachment | ImageUsage::TransferSrc };
		let sampled = desc.samples == MsaaSamples::Off;
		if sampled {
			usage |= ImageUsage::Sampled;
		}
		if desc.storage {
			usage |= ImageUsage::Storage;
		}
		let image = Image2Builder::new(desc.width.max(1), desc.height.max(1), desc.format).usage(usage).samples(desc.samples).build(alloc);
		let view = View2Builder::new(image.as_ref(), desc.format).build(alloc);
		let descriptor_id = if !sampled {
			0
		} else if let Some(id) = self.free_descriptors.pop() {
			gpu.device.update_texture_descriptor(id, view.as_ref());
			id
		} else {
			gpu.device.write_texture_descriptor(view.as_ref())
		};
		Arc::new(TextureObjects { image, view, descriptor_id, storage_id: 0 })
	}

	/// A volume that lives until [`Self::free`] and is not part of a graph.
	pub(crate) fn lasting_volume(&mut self, gpu: &rhi::GpuContext, desc: TextureDesc) -> GraphTexture {
		GraphTexture { objects: self.create_volume(gpu, desc), desc, has_history: false }
	}

	/// Frees a lasting volume once no frame in flight reads it.
	pub(crate) fn free(&mut self, texture: GraphTexture) {
		self.release(texture.objects);
	}

	fn create_volume(&mut self, gpu: &rhi::GpuContext, desc: TextureDesc) -> Arc<TextureObjects> {
		let (alloc, device) = (gpu.allocator.as_ref(), gpu.device.as_ref());
		let image = Image2Builder::new(desc.width.max(1), desc.height.max(1), desc.format)
			.volume(desc.depth)
			.usage(ImageUsage::Sampled | ImageUsage::Storage)
			.build(alloc);
		let view = View2Builder::new(image.as_ref(), desc.format).view_type(View2Type::D3).build(alloc);
		let descriptor_id = match self.free_volumes.pop() {
			Some(id) => {
				device.update_volume_descriptor(id, view.as_ref());
				id
			}
			None => device.write_volume_descriptor(view.as_ref()),
		};
		let storage_id = match self.free_storage.pop() {
			Some(id) => {
				device.update_storage_volume_descriptor(id, view.as_ref());
				id
			}
			None => device.write_storage_volume_descriptor(view.as_ref()),
		};
		Arc::new(TextureObjects { image, view, descriptor_id, storage_id })
	}

	fn release(&mut self, objects: Arc<TextureObjects>) {
		self.released.push((self.frame, objects));
	}

	fn destroy_released(&mut self) {
		let frame = self.frame;
		let (due, waiting): (Vec<_>, Vec<_>) = std::mem::take(&mut self.released).into_iter().partition(|(at, _)| frame >= at + RELEASE_DELAY_FRAMES);
		self.released = waiting;
		for (_, objects) in due {
			if objects.storage_id != 0 {
				self.free_volumes.push(objects.descriptor_id);
				self.free_storage.push(objects.storage_id);
			} else if objects.descriptor_id != 0 {
				self.free_descriptors.push(objects.descriptor_id);
			}
		}
	}

	pub(crate) fn begin_frame(&mut self, gpu: &rhi::GpuContext, slot: usize, new_entries: &[TextureDesc]) {
		if self.slots.len() <= slot {
			self.slots.resize_with(slot + 1, Vec::new);
		}
		for &desc in new_entries {
			let objects = self.create(gpu, desc);
			self.slots[slot].push(PoolEntry { desc, objects, last_used: self.frame });
		}
	}

	/// The texture behind every graph resource this frame (`None` for targets and markers).
	pub(crate) fn resolve(&mut self, gpu: &rhi::GpuContext, slot: usize, resources: &[Resource<'_>], plan: &Plan) -> Vec<Option<GraphTexture>> {
		let mut textures = Vec::with_capacity(resources.len());
		for (index, resource) in resources.iter().enumerate() {
			let texture = match &resource.kind {
				ResourceKind::Transient(desc) => plan.assignment[index].map(|entry| {
					let entry = &mut self.slots[slot][entry];
					entry.last_used = self.frame;
					GraphTexture { objects: Arc::clone(&entry.objects), desc: *desc, has_history: false }
				}),
				ResourceKind::History { key, desc, previous } => Some(self.history(gpu, key, *desc, *previous)),
				ResourceKind::Target(_) | ResourceKind::Marker => None,
			};
			textures.push(texture);
		}
		textures
	}

	fn history(&mut self, gpu: &rhi::GpuContext, key: &str, desc: TextureDesc, previous: bool) -> GraphTexture {
		let (key, run, frame) = (self.history_key(key), self.run(), self.frame);
		if self.histories.get(&key).is_none_or(|h| h.desc != desc) {
			let halves = [self.create(gpu, desc), self.create(gpu, desc)];
			if let Some(old) = self.histories.insert(key.clone(), HistoryEntry { desc, halves, current: 0, last_frame: frame, last_run: None, swapped_in: None }) {
				let [a, b] = old.halves;
				self.release(a);
				self.release(b);
			}
		}
		let entry = self.histories.get_mut(&key).expect("inserted above");
		if entry.swapped_in != Some(run) {
			entry.current = 1 - entry.current;
			entry.swapped_in = Some(run);
		}
		let has_history = entry.last_run.is_some_and(|last| last + 1 == run);
		let half = if previous { 1 - entry.current } else { entry.current };
		GraphTexture { objects: Arc::clone(&entry.halves[half]), desc, has_history }
	}

	pub(crate) fn end_frame(&mut self, slot: usize, resources: &[Resource<'_>]) {
		let (frame, run) = (self.frame, self.run());
		for resource in resources {
			if let ResourceKind::History { key, .. } = &resource.kind
				&& let Some(entry) = self.histories.get_mut(&format!("{}/{key}", self.view))
			{
				(entry.last_frame, entry.last_run) = (frame, Some(run));
			}
		}

		let stale = |last: u64| frame.saturating_sub(last) > EVICT_AFTER_FRAMES;
		let entries = std::mem::take(&mut self.slots[slot]);
		let (kept, evicted): (Vec<_>, Vec<_>) = entries.into_iter().partition(|e| !stale(e.last_used));
		self.slots[slot] = kept;
		for entry in evicted {
			self.release(entry.objects);
		}
		let old_keys: Vec<String> = self.histories.iter().filter(|(_, h)| stale(h.last_frame)).map(|(k, _)| k.clone()).collect();
		for key in old_keys {
			if let Some(entry) = self.histories.remove(&key) {
				let [a, b] = entry.halves;
				self.release(a);
				self.release(b);
			}
		}
		*self.runs.entry(self.view.clone()).or_default() += 1;
		if self.view.is_empty() {
			self.destroy_released();
			self.frame += 1;
		}
	}
}
