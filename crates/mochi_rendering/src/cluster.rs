// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::sync::Arc;
use mochi_rhi::{
	self as rhi, AllocationCreate, AllocationLocation, BufferBuilder, BufferUsage, PipelineCompute, PipelineComputeBuilder, PipelineLayout,
	PipelineLayoutBuilder, PushConstantSlot, ShaderStage, VT,
};


use crate::shaders::{CLUSTER_BUILD_COMP, CLUSTER_CULL_COMP};

pub const CLUSTER_DIM_X: u32 = 16;
pub const CLUSTER_DIM_Y: u32 = 9;
pub const CLUSTER_DIM_Z: u32 = 24;
pub const TOTAL_CLUSTERS: u32 = CLUSTER_DIM_X * CLUSTER_DIM_Y * CLUSTER_DIM_Z;
pub const MAX_POINT_LIGHTS_PER_CLUSTER: u32 = 128;
pub const MAX_SPOT_LIGHTS_PER_CLUSTER: u32 = 64;


#[repr(C, align(16))]
#[derive(Copy, Clone, Debug, Default)]
pub struct GpuClusterAABB {
	pub min_point: [f32; 4],
	pub max_point: [f32; 4],
}

#[repr(C)]
#[derive(Copy, Clone, Debug, Default)]
pub struct GpuClusterRecord {
	pub point_offset: u32,
	pub point_count: u32,
	pub spot_offset: u32,
	pub spot_count: u32,
}

#[repr(C, align(16))]
#[derive(Copy, Clone, Debug)]
pub struct BuildPushConstants {
	pub inv_proj: [f32; 16],
	pub aabb_buffer_address: u64,
	pub z_near: f32,
	pub z_far: f32,
	pub dim_x: u32,
	pub dim_y: u32,
	pub dim_z: u32,
	pub orthographic: u32,
}

#[repr(C, align(16))]
#[derive(Copy, Clone, Debug)]
pub struct CullPushConstants {
	pub scene_address: u64,
	pub aabb_buffer_address: u64,
	pub grid_buffer_address: u64,
	pub point_index_list_address: u64,
	pub spot_index_list_address: u64,
	pub max_point_lights: u32,
	pub max_spot_lights: u32,
}

unsafe impl rhi::NoUninit for BuildPushConstants {}
unsafe impl rhi::NoUninit for CullPushConstants {}


/// The clusters of one view of a frame and their lights.
struct ClusterLists {
	bounds: Box<dyn rhi::Buffer>,
	/// The inverse projection that `bounds` were made for.
	built_for: Option<[f32; 16]>,
	grid: Box<dyn rhi::Buffer>,
	points: Box<dyn rhi::Buffer>,
	spots: Box<dyn rhi::Buffer>,
}

impl ClusterLists {
	fn new(alloc: &dyn rhi::Allocator) -> Self {
		let clusters = u64::from(TOTAL_CLUSTERS);
		let indices = |most: u32| gpu_buffer(alloc, clusters * u64::from(most) * std::mem::size_of::<u32>() as u64);
		Self {
			bounds: gpu_buffer(alloc, clusters * std::mem::size_of::<GpuClusterAABB>() as u64),
			built_for: None,
			grid: gpu_buffer(alloc, clusters * std::mem::size_of::<GpuClusterRecord>() as u64),
			points: indices(MAX_POINT_LIGHTS_PER_CLUSTER),
			spots: indices(MAX_SPOT_LIGHTS_PER_CLUSTER),
		}
	}
}

fn gpu_buffer(alloc: &dyn rhi::Allocator, size: u64) -> Box<dyn rhi::Buffer> {
	BufferBuilder::new(size)
		.usage(BufferUsage::StorageBuffer | BufferUsage::DeviceAddress)
		.create(AllocationCreate::Dedicated)
		.location(AllocationLocation::PreferDevice)
		.build(alloc)
}

pub struct ClusterManager {
	/// By slot.
	lists: Vec<ClusterLists>,
	build_pipeline: Arc<dyn PipelineCompute>,
	_build_layout: Arc<dyn PipelineLayout>,
	cull_pipeline: Arc<dyn PipelineCompute>,
	_cull_layout: Arc<dyn PipelineLayout>,
}

impl ClusterManager {
	pub fn new(pipemng: &dyn rhi::PipelineManager) -> Result<Self, String> {
		let build_shader = CLUSTER_BUILD_COMP.build(pipemng)
			.map_err(|e| format!("Failed to create cluster build shader: {e}"))?;

		let build_layout = PipelineLayoutBuilder::new(vec![PushConstantSlot {
			stage: ShaderStage::Compute,
			types: vec![VT::new(
				std::mem::size_of::<BuildPushConstants>() as u64,
				4,
				rhi::Format::Undefined,
				1,
			)],
		}])
		.build(pipemng)
		.map_err(|e| format!("Failed to create cluster build layout: {e}"))?;

		let build_pipeline = PipelineComputeBuilder::new(build_layout.as_ref(), build_shader.as_ref())
			.build(pipemng)
			.map_err(|e| format!("Failed to create cluster build pipeline: {e}"))?;

		let cull_shader = CLUSTER_CULL_COMP.build(pipemng)
			.map_err(|e| format!("Failed to create cluster cull shader: {e}"))?;

		let cull_layout = PipelineLayoutBuilder::new(vec![PushConstantSlot {
			stage: ShaderStage::Compute,
			types: vec![VT::new(
				std::mem::size_of::<CullPushConstants>() as u64,
				4,
				rhi::Format::Undefined,
				1,
			)],
		}])
		.build(pipemng)
		.map_err(|e| format!("Failed to create cluster cull layout: {e}"))?;

		let cull_pipeline = PipelineComputeBuilder::new(cull_layout.as_ref(), cull_shader.as_ref())
			.build(pipemng)
			.map_err(|e| format!("Failed to create cluster cull pipeline: {e}"))?;

		Ok(Self {
			lists: Vec::new(),
			build_pipeline,
			_build_layout: build_layout,
			cull_pipeline,
			_cull_layout: cull_layout,
		})
	}

	/// The addresses of the grid and of the lists of point and spot lights in `slot`.
	pub(crate) fn addresses(&mut self, alloc: &dyn rhi::Allocator, slot: usize) -> (u64, u64, u64) {
		while self.lists.len() <= slot {
			self.lists.push(ClusterLists::new(alloc));
		}
		let lists = &self.lists[slot];
		(lists.grid.address(), lists.points.address(), lists.spots.address())
	}

	pub fn update_camera(&mut self, cmd: &mut dyn rhi::Command, slot: usize, inv_proj: [f32; 16], z_near: f32, z_far: f32, orthographic: bool) {
		let lists = &mut self.lists[slot];
		if lists.built_for.replace(inv_proj) == Some(inv_proj) {
			return;
		}

		let pc = BuildPushConstants {
			inv_proj,
			aabb_buffer_address: lists.bounds.address(),
			z_near,
			z_far,
			dim_x: CLUSTER_DIM_X,
			dim_y: CLUSTER_DIM_Y,
			dim_z: CLUSTER_DIM_Z,
			orthographic: u32::from(orthographic),
		};

		cmd.record_compute(|pass| {
			pass.bind_pipeline(self.build_pipeline.as_ref());
			pass.push_constant(rhi::ShaderStage::Compute, 0, &pc);
			pass.dispatch(1, 1, CLUSTER_DIM_Z);
			pass.barrier();
		});
	}

	pub fn cull_lights(&mut self, cmd: &mut dyn rhi::Command, scene_address: u64, frame_idx: usize) {
		let pc = CullPushConstants {
			scene_address,
			aabb_buffer_address: self.lists[frame_idx].bounds.address(),
			grid_buffer_address: self.lists[frame_idx].grid.address(),
			point_index_list_address: self.lists[frame_idx].points.address(),
			spot_index_list_address: self.lists[frame_idx].spots.address(),
			max_point_lights: MAX_POINT_LIGHTS_PER_CLUSTER,
			max_spot_lights: MAX_SPOT_LIGHTS_PER_CLUSTER,
		};

		cmd.record_compute(|pass| {
			pass.bind_pipeline(self.cull_pipeline.as_ref());
			pass.push_constant(rhi::ShaderStage::Compute, 0, &pc);
			pass.dispatch(1, 1, CLUSTER_DIM_Z);
			pass.barrier();
		});
	}
}


#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn test_cluster_dimensions_and_sizes() {
		assert_eq!(TOTAL_CLUSTERS, 16 * 9 * 24);
		assert_eq!(TOTAL_CLUSTERS, 3456);
		assert_eq!(std::mem::size_of::<GpuClusterAABB>(), 32);
		assert_eq!(std::mem::size_of::<GpuClusterRecord>(), 16);
		assert!(std::mem::size_of::<BuildPushConstants>() <= 128);
		assert!(std::mem::size_of::<CullPushConstants>() <= 128);
	}

	#[test]
	fn test_depth_slicing_math() {
		let z_near = 0.1f32;
		let z_far = 1000.0f32;
		let dim_z = CLUSTER_DIM_Z as f32;

		// Verify depth slice boundaries are monotonic and cover [z_near, z_far]
		let mut prev_z = z_near;
		for slice in 1..=CLUSTER_DIM_Z {
			let slice_z = z_near * (z_far / z_near).powf(slice as f32 / dim_z);
			assert!(slice_z > prev_z, "Depth slicing must be strictly monotonic");
			prev_z = slice_z;
		}
		assert!((prev_z - z_far).abs() < 1e-2, "Last slice must reach z_far");
	}
}
