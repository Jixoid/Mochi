// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


//! A frame as a list of passes that declare the resources they read and write.
//!
//! The renderer adds its passes in execution order. [`RenderGraph::compile`] skips passes whose results nothing needs
//! and gives transient textures memory from a [`TexturePool`] (passes that never need a texture at the same time share
//! one); [`CompiledGraph::execute`] records the rest. Barriers are not the graph's job: the RHI transitions images
//! around each pass.

mod plan;
mod pool;

use mochi_rhi::{self as rhi, Command, Format, MsaaSamples, RenderTarget};

pub use plan::{Plan, PlanPass, PlanResource};
pub use pool::{GraphTexture, TexturePool};


/// A resource of one [`RenderGraph`].
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct Handle(u32);

/// A texture the graph creates.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct TextureDesc {
	pub width: u32,
	pub height: u32,
	/// Layers of a 3D texture, which compute shaders write; 0 for a 2D one.
	pub depth: u32,
	pub format: Format,
	pub samples: MsaaSamples,
	/// Also usable as a storage image (compute writes).
	pub storage: bool,
}

impl TextureDesc {
	pub fn new(width: u32, height: u32, format: Format) -> Self {
		Self { width, height, depth: 0, format, samples: MsaaSamples::Off, storage: false }
	}

	/// A 3D texture that compute shaders write.
	pub fn volume(width: u32, height: u32, depth: u32, format: Format) -> Self {
		Self { depth: depth.max(1), storage: true, ..Self::new(width, height, format) }
	}

	pub fn is_volume(&self) -> bool {
		self.depth != 0
	}

	pub fn samples(mut self, samples: MsaaSamples) -> Self {
		self.samples = samples;
		self
	}

	pub fn storage(mut self) -> Self {
		self.storage = true;
		self
	}

	pub fn is_depth(&self) -> bool {
		matches!(self.format, Format::Depth16 | Format::Depth32f | Format::Depth24Stencil8 | Format::Depth32fStencil8)
	}
}

pub(crate) enum ResourceKind<'g> {
	/// Lives only in this frame; memory comes from the pool.
	Transient(TextureDesc),
	/// Kept across frames under a name; `previous` is last frame's content, the other half is written this frame.
	History { key: String, desc: TextureDesc, previous: bool },
	/// A target owned outside the graph (the swapchain image, the Studio viewport).
	Target(&'g dyn RenderTarget),
	/// No memory: orders passes that share something the graph does not own (a buffer, shadow maps).
	Marker,
}

pub(crate) struct Resource<'g> {
	name: String,
	kind: ResourceKind<'g>,
}

type Exec<'g, C> = Box<dyn FnOnce(&mut PassContext<'_>, &mut C) + 'g>;

struct Pass<'g, C> {
	name: String,
	reads: Vec<Handle>,
	writes: Vec<Handle>,
	keep: bool,
	exec: Exec<'g, C>,
}

/// One frame's passes. `C` is the state every pass gets when it runs (the renderer's subsystems), so passes do not
/// have to borrow it while the graph is being built.
pub struct RenderGraph<'g, C> {
	resources: Vec<Resource<'g>>,
	passes: Vec<Pass<'g, C>>,
}

impl<'g, C> Default for RenderGraph<'g, C> {
	fn default() -> Self {
		Self { resources: Vec::new(), passes: Vec::new() }
	}
}

impl<'g, C> RenderGraph<'g, C> {
	pub fn new() -> Self {
		Self::default()
	}

	fn add_resource(&mut self, name: impl Into<String>, kind: ResourceKind<'g>) -> Handle {
		self.resources.push(Resource { name: name.into(), kind });
		Handle(self.resources.len() as u32 - 1)
	}

	/// A texture for this frame only.
	pub fn texture(&mut self, name: impl Into<String>, desc: TextureDesc) -> Handle {
		self.add_resource(name, ResourceKind::Transient(desc))
	}

	/// A texture kept across frames: returns (last frame's, this frame's). Both are recreated, and `has_history` is
	/// false, when `desc` changes or the history was not used last frame.
	pub fn history(&mut self, key: impl Into<String>, desc: TextureDesc) -> (Handle, Handle) {
		let key = key.into();
		let previous = self.add_resource(format!("{key} (previous)"), ResourceKind::History { key: key.clone(), desc, previous: true });
		let current = self.add_resource(key.clone(), ResourceKind::History { key, desc, previous: false });
		(previous, current)
	}

	/// A render target owned by the caller; a pass writing it is always kept.
	pub fn import_target(&mut self, name: impl Into<String>, target: &'g dyn RenderTarget) -> Handle {
		self.add_resource(name, ResourceKind::Target(target))
	}

	/// A dependency without memory.
	pub fn marker(&mut self, name: impl Into<String>) -> Handle {
		self.add_resource(name, ResourceKind::Marker)
	}

	/// Adds a pass, run after the ones added before it. `setup` declares its reads and writes.
	pub fn add_pass(
		&mut self,
		name: impl Into<String>,
		setup: impl FnOnce(&mut PassBuilder),
		exec: impl FnOnce(&mut PassContext<'_>, &mut C) + 'g,
	) {
		let mut builder = PassBuilder::default();
		setup(&mut builder);
		self.passes.push(Pass {
			name: name.into(),
			reads: builder.reads,
			writes: builder.writes,
			keep: builder.keep,
			exec: Box::new(exec),
		});
	}

	pub fn pass_names(&self) -> impl Iterator<Item = &str> {
		self.passes.iter().map(|p| p.name.as_str())
	}

	/// Which passes run and which pool entries the transient textures get, without touching the GPU.
	pub fn plan(&self, pool: &TexturePool, slot: usize) -> Plan {
		let passes: Vec<PlanPass> = self
			.passes
			.iter()
			.map(|p| PlanPass { reads: p.reads.iter().map(|h| h.0 as usize).collect(), writes: p.writes.iter().map(|h| h.0 as usize).collect(), keep: p.keep })
			.collect();
		let resources: Vec<PlanResource> = self
			.resources
			.iter()
			.map(|r| match &r.kind {
				ResourceKind::Transient(desc) => PlanResource::Transient(*desc),
				ResourceKind::History { .. } | ResourceKind::Target(_) => PlanResource::Root,
				ResourceKind::Marker => PlanResource::Marker,
			})
			.collect();
		Plan::new(&passes, &resources, &pool.slot_descs(slot))
	}

	/// Plans the frame and gives every texture its memory. `slot` is the frame-in-flight index: transient textures of
	/// different slots never share memory, since the GPU may still be reading the other slot's frame.
	pub fn compile(self, gpu: &rhi::GpuContext, pool: &mut TexturePool, slot: usize) -> CompiledGraph<'g, C> {
		let plan = self.plan(pool, slot);
		pool.begin_frame(gpu, slot, &plan.new_entries);
		let textures = pool.resolve(gpu, slot, &self.resources, &plan);
		CompiledGraph { graph: self, plan, textures, slot }
	}
}

/// A planned frame whose textures exist: their descriptor ids can be handed to shaders before it runs.
pub struct CompiledGraph<'g, C> {
	graph: RenderGraph<'g, C>,
	plan: Plan,
	textures: Vec<Option<GraphTexture>>,
	slot: usize,
}

impl<'g, C> CompiledGraph<'g, C> {
	/// The texture behind `handle`, or `None` when no running pass uses it.
	pub fn texture(&self, handle: Handle) -> Option<&GraphTexture> {
		self.textures[handle.0 as usize].as_ref()
	}

	/// Names of the passes that run, in order.
	pub fn running_passes(&self) -> impl Iterator<Item = &str> {
		self.plan.order.iter().map(|&i| self.graph.passes[i].name.as_str())
	}

	/// Records the passes into `cmd`; `after_pass` is called after each one (GPU timestamps).
	pub fn execute(
		self,
		cmd: &mut dyn Command,
		gpu: &rhi::GpuContext,
		pool: &mut TexturePool,
		state: &mut C,
		mut after_pass: impl FnMut(&mut dyn Command, &str),
	) {
		let Self { graph, plan, textures, slot } = self;
		let mut passes: Vec<Option<Pass<'g, C>>> = graph.passes.into_iter().map(Some).collect();
		for &index in &plan.order {
			let Some(pass) = passes[index].take() else { continue };
			cmd.begin_debug_label(&pass.name, [0.4, 0.7, 1.0, 1.0]);
			let mut ctx = PassContext { cmd: &mut *cmd, res: PassResources { gpu, textures: &textures, resources: &graph.resources } };
			(pass.exec)(&mut ctx, state);
			cmd.end_debug_label();
			after_pass(&mut *cmd, &pass.name);
		}
		pool.end_frame(slot, &graph.resources);
	}
}

/// Declares what a pass touches.
#[derive(Default)]
pub struct PassBuilder {
	reads: Vec<Handle>,
	writes: Vec<Handle>,
	keep: bool,
}

impl PassBuilder {
	pub fn read(&mut self, resource: Handle) -> &mut Self {
		self.reads.push(resource);
		self
	}

	pub fn write(&mut self, resource: Handle) -> &mut Self {
		self.writes.push(resource);
		self
	}

	/// Writes on top of the current content (a load, not a clear): also a read.
	pub fn modify(&mut self, resource: Handle) -> &mut Self {
		self.reads.push(resource);
		self.writes.push(resource);
		self
	}

	/// Never skipped, even when nothing reads what it writes (work with effects outside the graph).
	pub fn keep(&mut self) -> &mut Self {
		self.keep = true;
		self
	}
}

/// What a running pass sees: the command buffer, and the graph's resources apart from it so both can be used in one
/// call.
pub struct PassContext<'a> {
	pub cmd: &'a mut dyn Command,
	pub res: PassResources<'a>,
}

#[derive(Copy, Clone)]
pub struct PassResources<'a> {
	pub gpu: &'a rhi::GpuContext,
	textures: &'a [Option<GraphTexture>],
	resources: &'a [Resource<'a>],
}

impl<'a> PassResources<'a> {
	pub fn device(&self) -> &'a dyn rhi::Device {
		self.gpu.device.as_ref()
	}

	/// A texture the graph owns (transient or history).
	pub fn texture(&self, handle: Handle) -> &'a GraphTexture {
		self.textures[handle.0 as usize]
			.as_ref()
			.unwrap_or_else(|| panic!("render graph: '{}' is not a graph texture", self.resources[handle.0 as usize].name))
	}

	/// The bindless index of a graph texture, or 0 for `None`.
	pub fn descriptor_id(&self, handle: Option<Handle>) -> u32 {
		handle.map_or(0, |h| self.texture(h).descriptor_id())
	}

	/// An imported render target.
	pub fn target(&self, handle: Handle) -> &'a dyn RenderTarget {
		match &self.resources[handle.0 as usize].kind {
			ResourceKind::Target(target) => *target,
			_ => panic!("render graph: '{}' is not an imported target", self.resources[handle.0 as usize].name),
		}
	}

	/// Whether a history texture has last frame's content.
	pub fn has_history(&self, handle: Handle) -> bool {
		self.textures[handle.0 as usize].as_ref().is_some_and(|t| t.has_history)
	}
}
