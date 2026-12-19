// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use mochi_ecs::Scene;
use mochi_rhi::Format;

use super::frame_graph::{FrameGraph, PassState};
use crate::graph::{Handle, PassBuilder, PassContext, TextureDesc};


/// Where a [`RenderNode`] goes in the frame.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum NodeStage {
	/// HDR scene color at render resolution, after the forward pass and particles, before temporal AA and upscaling.
	Scene,
	/// HDR color at display resolution, after temporal AA/upscaling, motion blur, depth of field and the custom HDR
	/// stages, before auto exposure and bloom.
	Hdr,
	/// The tonemapped image, after the custom LDR stages, before the debug overlay and anti-aliasing.
	Ldr,
	/// The final image (an imported target, not a graph texture), after anti-aliasing, before frame generation and
	/// the HUD. Nodes draw into it in place.
	Output,
}

/// What a node's passes get when they run.
#[derive(Copy, Clone, Debug)]
pub struct FrameInfo {
	/// GPU address of the frame's scene buffer (camera, lights).
	pub scene_addr: u64,
	/// Frame-in-flight index, for per-frame buffers the node owns.
	pub slot: usize,
	/// GPU address of the auto exposure state (`res/shaders/lib/auto_exposure.qw`) once it ran this frame; 0 without
	/// auto exposure.
	pub exposure_addr: u64,
}

/// What a node sees while the frame is built.
pub struct NodeFrame<'g> {
	pub scene: &'g Scene,
	/// The image at this stage; return it from [`RenderNode::add_passes`] to leave it unchanged.
	pub color: Handle,
	pub width: u32,
	pub height: u32,
	pub format: Format,
	/// Scene depth at render resolution.
	pub depth: Handle,
	/// Screen-space motion, when this frame renders it.
	pub velocity: Option<Handle>,
	pub time: f32,
	pub delta_time: f32,
}

/// Passes added to the frame by engine code or plugins ([`crate::RenderingSystem::add_node`]).
pub trait RenderNode: Send {
	/// Unique among the nodes; used to remove the node.
	fn name(&self) -> &str;

	/// Adds this frame's passes and returns the image later passes use: `frame.color`, or a texture the node wrote.
	/// Called every frame; at [`NodeStage::Output`] the returned handle is ignored.
	fn add_passes<'g>(&'g self, graph: &mut NodeGraph<'_, 'g, '_>, frame: &NodeFrame<'g>) -> Handle;
}

/// The frame graph as a node sees it.
pub struct NodeGraph<'a, 'g, 's> {
	graph: &'a mut FrameGraph<'g, 's>,
}

impl<'a, 'g, 's> NodeGraph<'a, 'g, 's> {
	pub(super) fn new(graph: &'a mut FrameGraph<'g, 's>) -> Self {
		Self { graph }
	}

	/// A texture for this frame only.
	pub fn texture(&mut self, name: impl Into<String>, desc: TextureDesc) -> Handle {
		self.graph.texture(name, desc)
	}

	/// A texture kept across frames: (last frame's, this frame's). See [`crate::graph::RenderGraph::history`].
	pub fn history(&mut self, key: impl Into<String>, desc: TextureDesc) -> (Handle, Handle) {
		self.graph.history(key, desc)
	}

	/// Adds a pass after the ones added so far; `setup` declares what it reads and writes.
	pub fn add_pass(
		&mut self,
		name: impl Into<String>,
		setup: impl FnOnce(&mut PassBuilder),
		exec: impl FnOnce(&mut PassContext<'_>, &FrameInfo) + 'g,
	) {
		self.graph.add_pass(name, setup, move |ctx, s: &mut PassState<'s>| exec(ctx, &s.info()));
	}
}
