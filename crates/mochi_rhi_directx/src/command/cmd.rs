// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::sync::Arc;

use mochi_rhi::{
	Buffer, Command, CommandState, Image2, ImageBarrier, ImageBlitRegion, ImageCopyRegion, ImageLayout, IndexType, LoadOp, MemoryBarrier,
	PipelineCompute, PipelineGraphics, PipelineStage, QueryPool, RecordCompute, RecordGraphics, RenderTarget, SamplerFilter, ShaderStage,
};
use windows::Win32::{
	Foundation::RECT,
	Graphics::Direct3D12::{
		D3D12_BOX, D3D12_CLEAR_FLAG_DEPTH, D3D12_CLEAR_FLAG_STENCIL, D3D12_INDEX_BUFFER_VIEW, D3D12_RESOURCE_BARRIER, D3D12_RESOURCE_BARRIER_0,
		D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES, D3D12_RESOURCE_BARRIER_FLAG_NONE, D3D12_RESOURCE_BARRIER_TYPE_TRANSITION,
		D3D12_RESOURCE_BARRIER_TYPE_UAV, D3D12_RESOURCE_STATES, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_COPY_SOURCE,
		D3D12_RESOURCE_STATE_DEPTH_WRITE, D3D12_RESOURCE_STATE_RENDER_TARGET, D3D12_RESOURCE_STATE_RESOLVE_DEST,
		D3D12_RESOURCE_STATE_RESOLVE_SOURCE, D3D12_RESOURCE_TRANSITION_BARRIER, D3D12_RESOURCE_UAV_BARRIER, D3D12_TEXTURE_COPY_LOCATION,
		D3D12_TEXTURE_COPY_LOCATION_0, D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX, D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
		D3D12_PLACED_SUBRESOURCE_FOOTPRINT, D3D12_SUBRESOURCE_FOOTPRINT, D3D12_VIEWPORT, D3D12_QUERY_TYPE_TIMESTAMP,
		ID3D12CommandAllocator, ID3D12CommandSignature, ID3D12GraphicsCommandList, ID3D12Resource,
	},
};

use crate::{
	BindlessHeaps, DxBuffer, DxImage2, DxPipelineCompute, DxPipelineGraphics, DxQueryPool, DxRenderTarget, SubRange, to_d3d12_state,
	to_dxgi_format, to_dxgi_index_format,
};


pub(crate) struct DxCommand {
	pub allocator: ID3D12CommandAllocator,
	pub list: ID3D12GraphicsCommandList,
	pub(crate) bindless: Arc<BindlessHeaps>,
	pub(crate) draw_sig: ID3D12CommandSignature,
	pub(crate) draw_indexed_sig: ID3D12CommandSignature,
	pub(crate) dispatch_sig: ID3D12CommandSignature,
	pub(crate) state: CommandState,
}

unsafe impl Send for DxCommand {}

impl DxCommand {
	fn flush_barriers(&self, barriers: &[D3D12_RESOURCE_BARRIER]) {
		if !barriers.is_empty() {
			unsafe {
				self.list.ResourceBarrier(barriers);
			}
		}
	}

	fn bind_global_heaps(&self) {
		let heaps = [Some(self.bindless.resource_heap.clone()), Some(self.bindless.sampler_heap.clone())];
		unsafe {
			self.list.SetDescriptorHeaps(&heaps);
		}
	}
}

impl Command for DxCommand {
	fn state(&self) -> CommandState {
		self.state
	}

	fn begin(&mut self) {
		unsafe {
			let _ = self.allocator.Reset();
			let _ = self.list.Reset(&self.allocator, None);
		}
		self.bind_global_heaps();
		self.state = CommandState::Recording;
	}

	fn end(&mut self) {
		unsafe {
			let _ = self.list.Close();
		}
		self.state = CommandState::Executable;
	}

	fn begin_graphics(&mut self, target: &dyn RenderTarget) -> &mut dyn RecordGraphics {
		let rt = target
			.as_any()
			.downcast_ref::<DxRenderTarget>()
			.expect("DxCommand: invalid RenderTarget");

		let mut barriers = Vec::new();
		for c in &rt.colors {
			if let Some(t) = &c.tracked {
				t.states
					.transition(&c.image, t.sub, D3D12_RESOURCE_STATE_RENDER_TARGET, &mut barriers);
			}
		}
		if let Some(d) = &rt.depth
			&& let Some(t) = &d.tracked
		{
			t.states
				.transition(&d.image, t.sub, D3D12_RESOURCE_STATE_DEPTH_WRITE, &mut barriers);
		}
		self.flush_barriers(&barriers);

		let rtvs: Vec<_> = rt.colors.iter().map(|c| c.rtv_handle).collect();
		let dsv = rt.depth.as_ref().map(|d| d.dsv_handle);

		unsafe {
			self.list.OMSetRenderTargets(
				rtvs.len() as u32,
				if rtvs.is_empty() { None } else { Some(rtvs.as_ptr()) },
				false,
				dsv.as_ref().map(|h| h as *const _),
			);
			for c in &rt.colors {
				if c.load_op == LoadOp::Clear {
					self.list.ClearRenderTargetView(c.rtv_handle, &c.clear_color, None);
				}
			}
			if let Some(d) = &rt.depth
				&& d.load_op == LoadOp::Clear
			{
				self.list.ClearDepthStencilView(
					d.dsv_handle,
					D3D12_CLEAR_FLAG_DEPTH | D3D12_CLEAR_FLAG_STENCIL,
					d.clear_depth,
					d.clear_stencil as u8,
					None,
				);
			}
		}

		self.state = CommandState::RecordingGraphics;
		self
	}

	fn end_graphics(&mut self, target: &dyn RenderTarget) {
		let rt = target
			.as_any()
			.downcast_ref::<DxRenderTarget>()
			.expect("DxCommand: invalid RenderTarget");

		let mut barriers = Vec::new();
		for c in &rt.colors {
			if let Some(resolve_dst) = &c.resolve_image
				&& let (Some(src_t), Some(dst_t)) = (&c.tracked, &c.resolve_tracked)
			{
				src_t
					.states
					.transition(&c.image, src_t.sub, D3D12_RESOURCE_STATE_RESOLVE_SOURCE, &mut barriers);
				dst_t
					.states
					.transition(resolve_dst, dst_t.sub, D3D12_RESOURCE_STATE_RESOLVE_DEST, &mut barriers);
				self.flush_barriers(&barriers);
				barriers.clear();
				let src_sub = src_t.sub.base_layer * src_t.states.mip_levels() + src_t.sub.base_mip;
				let dst_sub = dst_t.sub.base_layer * dst_t.states.mip_levels() + dst_t.sub.base_mip;
				unsafe {
					self
						.list
						.ResolveSubresource(resolve_dst, dst_sub, &c.image, src_sub, to_dxgi_format(c.format));
				}
				dst_t.states.transition(resolve_dst, dst_t.sub, dst_t.states.rest(), &mut barriers);
			} else if let Some(resolve_dst) = &c.resolve_image {
				let barriers = [
					transition_barrier(&c.image, D3D12_RESOURCE_STATE_RENDER_TARGET, D3D12_RESOURCE_STATE_RESOLVE_SOURCE),
					transition_barrier(resolve_dst, D3D12_RESOURCE_STATE_RENDER_TARGET, D3D12_RESOURCE_STATE_RESOLVE_DEST),
				];
				unsafe {
					self.list.ResourceBarrier(&barriers);
					self.list.ResolveSubresource(resolve_dst, 0, &c.image, 0, to_dxgi_format(c.format));
					let restore = [
						transition_barrier(&c.image, D3D12_RESOURCE_STATE_RESOLVE_SOURCE, D3D12_RESOURCE_STATE_RENDER_TARGET),
						transition_barrier(resolve_dst, D3D12_RESOURCE_STATE_RESOLVE_DEST, D3D12_RESOURCE_STATE_RENDER_TARGET),
					];
					self.list.ResourceBarrier(&restore);
				}
			}
			if let Some(t) = &c.tracked {
				t.states.transition(&c.image, t.sub, t.states.rest(), &mut barriers);
			}
		}
		if let Some(d) = &rt.depth
			&& let Some(t) = &d.tracked
		{
			t.states.transition(&d.image, t.sub, t.states.rest(), &mut barriers);
		}
		self.flush_barriers(&barriers);
		self.state = CommandState::Recording;
	}

	fn begin_compute(&mut self) -> &mut dyn RecordCompute {
		self.state = CommandState::RecordingCompute;
		self
	}

	fn end_compute(&mut self) {
		self.state = CommandState::Recording;
	}

	fn pipeline_barrier(&mut self, memory_barriers: &[MemoryBarrier], image_barriers: &[ImageBarrier<'_>]) {
		let mut barriers = Vec::with_capacity(memory_barriers.len() + image_barriers.len());
		for _ in memory_barriers {
			barriers.push(D3D12_RESOURCE_BARRIER {
				Type: D3D12_RESOURCE_BARRIER_TYPE_UAV,
				Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
				Anonymous: D3D12_RESOURCE_BARRIER_0 {
					UAV: std::mem::ManuallyDrop::new(D3D12_RESOURCE_UAV_BARRIER {
						pResource: std::mem::ManuallyDrop::new(None),
					}),
				},
			});
		}
		// `old_layout` is ignored: the tracked state is authoritative.
		for ib in image_barriers {
			if let Some(img) = ib.image.as_any().downcast_ref::<DxImage2>() {
				let after = match ib.new_layout {
					ImageLayout::ShaderReadOnly | ImageLayout::Undefined => img.states.rest(),
					layout => to_d3d12_state(layout),
				};
				let sub = img.states.range(&ib.range);
				img.states.transition(&img.resource, sub, after, &mut barriers);
			}
		}
		self.flush_barriers(&barriers);
	}

	fn copy_buffer(&mut self, src: &dyn Buffer, dst: &dyn Buffer, src_offset: u64, dst_offset: u64, size: u64) {
		if let (Some(s), Some(d)) = (src.as_any().downcast_ref::<DxBuffer>(), dst.as_any().downcast_ref::<DxBuffer>()) {
			unsafe {
				self.list.CopyBufferRegion(&d.resource, dst_offset, &s.resource, src_offset, size);
			}
		}
	}

	fn copy_image_to_buffer(&mut self, src: &dyn Image2, dst: &dyn Buffer, row_pitch: u32) {
		if let (Some(s), Some(d)) = (src.as_any().downcast_ref::<DxImage2>(), dst.as_any().downcast_ref::<DxBuffer>()) {
			let (width, height) = src.extent();
			let src_loc = D3D12_TEXTURE_COPY_LOCATION {
				pResource: std::mem::ManuallyDrop::new(Some(s.resource.clone())),
				Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
				Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
			};
			let dst_loc = D3D12_TEXTURE_COPY_LOCATION {
				pResource: std::mem::ManuallyDrop::new(Some(d.resource.clone())),
				Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
				Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
					PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
						Offset: 0,
						Footprint: D3D12_SUBRESOURCE_FOOTPRINT {
							Format: to_dxgi_format(src.format()),
							Width: width,
							Height: height,
							Depth: 1,
							RowPitch: row_pitch,
						},
					},
				},
			};
			let range = SubRange::single(0, 0);
			let mut barriers = Vec::new();
			s.states.transition(&s.resource, range, D3D12_RESOURCE_STATE_COPY_SOURCE, &mut barriers);
			self.flush_barriers(&barriers);
			unsafe {
				self.list.CopyTextureRegion(&dst_loc, 0, 0, 0, &src_loc, None);
			}
			barriers.clear();
			s.states.transition(&s.resource, range, s.states.rest(), &mut barriers);
			self.flush_barriers(&barriers);
		}
	}

	fn copy_image(&mut self, src: &dyn Image2, dst: &dyn Image2, region: ImageCopyRegion) {
		if let (Some(s), Some(d)) = (src.as_any().downcast_ref::<DxImage2>(), dst.as_any().downcast_ref::<DxImage2>()) {
			let src_sub = region.src_mip_level + region.src_array_layer * s.mip_levels;
			let dst_sub = region.dst_mip_level + region.dst_array_layer * d.mip_levels;
			let src_loc = D3D12_TEXTURE_COPY_LOCATION {
				pResource: std::mem::ManuallyDrop::new(Some(s.resource.clone())),
				Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
				Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: src_sub },
			};
			let dst_loc = D3D12_TEXTURE_COPY_LOCATION {
				pResource: std::mem::ManuallyDrop::new(Some(d.resource.clone())),
				Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
				Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: dst_sub },
			};
			let src_box = D3D12_BOX {
				left: region.src_offset.0.max(0) as u32,
				top: region.src_offset.1.max(0) as u32,
				front: 0,
				right: (region.src_offset.0.max(0) as u32) + region.width,
				bottom: (region.src_offset.1.max(0) as u32) + region.height,
				back: 1,
			};
			let src_range = SubRange::single(region.src_mip_level, region.src_array_layer);
			let dst_range = SubRange::single(region.dst_mip_level, region.dst_array_layer);
			let mut barriers = Vec::new();
			s.states
				.transition(&s.resource, src_range, D3D12_RESOURCE_STATE_COPY_SOURCE, &mut barriers);
			d.states
				.transition(&d.resource, dst_range, D3D12_RESOURCE_STATE_COPY_DEST, &mut barriers);
			self.flush_barriers(&barriers);
			unsafe {
				self.list.CopyTextureRegion(
					&dst_loc,
					region.dst_offset.0.max(0) as u32,
					region.dst_offset.1.max(0) as u32,
					0,
					&src_loc,
					Some(&src_box),
				);
			}
			barriers.clear();
			s.states.transition(&s.resource, src_range, s.states.rest(), &mut barriers);
			d.states.transition(&d.resource, dst_range, d.states.rest(), &mut barriers);
			self.flush_barriers(&barriers);
		}
	}

	fn blit_image(&mut self, src: &dyn Image2, dst: &dyn Image2, region: ImageBlitRegion, _filter: SamplerFilter) {
		let copy_region = ImageCopyRegion {
			src_mip_level: region.src_mip_level,
			src_array_layer: region.src_array_layer,
			src_offset: region.src_bounds[0],
			dst_mip_level: region.dst_mip_level,
			dst_array_layer: region.dst_array_layer,
			dst_offset: region.dst_bounds[0],
			width: (region.src_bounds[1].0 - region.src_bounds[0].0).unsigned_abs().max(1),
			height: (region.src_bounds[1].1 - region.src_bounds[0].1).unsigned_abs().max(1),
			layer_count: region.layer_count,
		};
		self.copy_image(src, dst, copy_region);
	}

	fn reset_query_pool(&mut self, _pool: &dyn QueryPool, _first: u32, _count: u32) {}

	fn write_timestamp(&mut self, pool: &dyn QueryPool, _stage: PipelineStage, query_index: u32) {
		if let Some(qp) = pool.as_any().downcast_ref::<DxQueryPool>() {
			unsafe {
				self.list.EndQuery(&qp.heap, D3D12_QUERY_TYPE_TIMESTAMP, query_index);
				self.list.ResolveQueryData(
					&qp.heap,
					D3D12_QUERY_TYPE_TIMESTAMP,
					query_index,
					1,
					&qp.readback,
					(query_index as u64) * 8,
				);
			}
		}
	}

	fn begin_debug_label(&mut self, _name: &str, _color: [f32; 4]) {}
	fn end_debug_label(&mut self) {}
	fn insert_debug_label(&mut self, _name: &str, _color: [f32; 4]) {}
}

impl RecordGraphics for DxCommand {
	fn set_viewport(&mut self, x: f32, y: f32, width: f32, height: f32, min_depth: f32, max_depth: f32) {
		let vp = [D3D12_VIEWPORT {
			TopLeftX: x,
			TopLeftY: y,
			Width: width,
			Height: height,
			MinDepth: min_depth,
			MaxDepth: max_depth,
		}];
		unsafe {
			self.list.RSSetViewports(&vp);
		}
	}

	fn set_scissor(&mut self, x: i32, y: i32, width: u32, height: u32) {
		let sc = [RECT {
			left: x,
			top: y,
			right: x + (width as i32),
			bottom: y + (height as i32),
		}];
		unsafe {
			self.list.RSSetScissorRects(&sc);
		}
	}

	fn bind_pipeline(&mut self, pipeline: &dyn PipelineGraphics) {
		if let Some(p) = pipeline.as_any().downcast_ref::<DxPipelineGraphics>() {
			unsafe {
				self.list.SetGraphicsRootSignature(&p.root_signature);
				self.list.SetPipelineState(&p.pso);
				self.list.IASetPrimitiveTopology(p.topology);
			}
		}
	}

	fn bind_descriptor_heap(
		&mut self,
		_resource_heap: Option<&dyn Buffer>,
		_sampler_heap: Option<&dyn Buffer>,
		_resource_size: u64,
		_sampler_size: u64,
	) {
		self.bind_global_heaps();
	}

	fn push_constant_bytes(&mut self, _stage: ShaderStage, offset: u32, bytes: &[u8]) {
		let count = (bytes.len() / 4) as u32;
		if count > 0 {
			unsafe {
				self
					.list
					.SetGraphicsRoot32BitConstants(0, count, bytes.as_ptr() as *const _, offset / 4);
			}
		}
	}

	fn bind_index_buffer(&mut self, buffer: &dyn Buffer, offset: u64, index_type: IndexType) {
		if let Some(b) = buffer.as_any().downcast_ref::<DxBuffer>() {
			let view = D3D12_INDEX_BUFFER_VIEW {
				BufferLocation: unsafe { b.resource.GetGPUVirtualAddress() } + offset,
				SizeInBytes: (b.size.saturating_sub(offset)) as u32,
				Format: to_dxgi_index_format(index_type),
			};
			unsafe {
				self.list.IASetIndexBuffer(Some(&view));
			}
		}
	}

	fn draw(&mut self, vertex_count: u32, instance_count: u32, first_vertex: u32, first_instance: u32) {
		unsafe {
			self.list.DrawInstanced(vertex_count, instance_count, first_vertex, first_instance);
		}
	}

	fn draw_indexed(&mut self, index_count: u32, instance_count: u32, first_index: u32, vertex_offset: i32, first_instance: u32) {
		unsafe {
			self
				.list
				.DrawIndexedInstanced(index_count, instance_count, first_index, vertex_offset, first_instance);
		}
	}

	fn draw_indirect(&mut self, buffer: &dyn Buffer, offset: u64, draw_count: u32, _stride: u32) {
		if let Some(b) = buffer.as_any().downcast_ref::<DxBuffer>() {
			unsafe {
				self.list.ExecuteIndirect(&self.draw_sig, draw_count, &b.resource, offset, None, 0);
			}
		}
	}

	fn draw_indexed_indirect(&mut self, buffer: &dyn Buffer, offset: u64, draw_count: u32, _stride: u32) {
		if let Some(b) = buffer.as_any().downcast_ref::<DxBuffer>() {
			unsafe {
				self
					.list
					.ExecuteIndirect(&self.draw_indexed_sig, draw_count, &b.resource, offset, None, 0);
			}
		}
	}

	fn draw_indexed_indirect_count(
		&mut self,
		buffer: &dyn Buffer,
		offset: u64,
		count_buffer: &dyn Buffer,
		count_offset: u64,
		max_draw_count: u32,
		_stride: u32,
	) {
		if let (Some(b), Some(cb)) = (
			buffer.as_any().downcast_ref::<DxBuffer>(),
			count_buffer.as_any().downcast_ref::<DxBuffer>(),
		) {
			unsafe {
				self.list.ExecuteIndirect(
					&self.draw_indexed_sig,
					max_draw_count,
					&b.resource,
					offset,
					&cb.resource,
					count_offset,
				);
			}
		}
	}
}

impl RecordCompute for DxCommand {
	fn bind_pipeline(&mut self, pipeline: &dyn PipelineCompute) {
		if let Some(p) = pipeline.as_any().downcast_ref::<DxPipelineCompute>() {
			unsafe {
				self.list.SetComputeRootSignature(&p.root_signature);
				self.list.SetPipelineState(&p.pso);
			}
		}
	}

	fn bind_descriptor_heap(
		&mut self,
		_resource_heap: Option<&dyn Buffer>,
		_sampler_heap: Option<&dyn Buffer>,
		_resource_size: u64,
		_sampler_size: u64,
	) {
		self.bind_global_heaps();
	}

	fn push_constant_bytes(&mut self, _stage: ShaderStage, offset: u32, bytes: &[u8]) {
		let count = (bytes.len() / 4) as u32;
		if count > 0 {
			unsafe {
				self
					.list
					.SetComputeRoot32BitConstants(0, count, bytes.as_ptr() as *const _, offset / 4);
			}
		}
	}

	fn dispatch(&mut self, group_count_x: u32, group_count_y: u32, group_count_z: u32) {
		unsafe {
			self.list.Dispatch(group_count_x, group_count_y, group_count_z);
		}
	}

	fn dispatch_indirect(&mut self, buffer: &dyn Buffer, offset: u64) {
		if let Some(b) = buffer.as_any().downcast_ref::<DxBuffer>() {
			unsafe {
				self.list.ExecuteIndirect(&self.dispatch_sig, 1, &b.resource, offset, None, 0);
			}
		}
	}

	fn barrier(&mut self) {
		let b = [D3D12_RESOURCE_BARRIER {
			Type: D3D12_RESOURCE_BARRIER_TYPE_UAV,
			Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
			Anonymous: D3D12_RESOURCE_BARRIER_0 {
				UAV: std::mem::ManuallyDrop::new(D3D12_RESOURCE_UAV_BARRIER {
					pResource: std::mem::ManuallyDrop::new(None),
				}),
			},
		}];
		unsafe {
			self.list.ResourceBarrier(&b);
		}
	}
}

pub(crate) fn transition_barrier(
	resource: &ID3D12Resource,
	before: D3D12_RESOURCE_STATES,
	after: D3D12_RESOURCE_STATES,
) -> D3D12_RESOURCE_BARRIER {
	transition_barrier_sub(resource, D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES, before, after)
}

pub(crate) fn transition_barrier_sub(
	resource: &ID3D12Resource,
	subresource: u32,
	before: D3D12_RESOURCE_STATES,
	after: D3D12_RESOURCE_STATES,
) -> D3D12_RESOURCE_BARRIER {
	D3D12_RESOURCE_BARRIER {
		Type: D3D12_RESOURCE_BARRIER_TYPE_TRANSITION,
		Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
		Anonymous: D3D12_RESOURCE_BARRIER_0 {
			Transition: std::mem::ManuallyDrop::new(D3D12_RESOURCE_TRANSITION_BARRIER {
				pResource: std::mem::ManuallyDrop::new(Some(resource.clone())),
				Subresource: subresource,
				StateBefore: before,
				StateAfter: after,
			}),
		},
	}
}
