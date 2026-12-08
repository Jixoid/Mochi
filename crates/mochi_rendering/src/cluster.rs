// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use std::sync::Arc;
use mochi_rhi::{
	self as rhi, AllocationCreate, AllocationLocation, BufferBuilder, BufferUsage, PipelineCompute, PipelineComputeBuilder, PipelineLayout,
	PipelineLayoutBuilder, PushConstantSlot, ShaderBuilder, ShaderStage, VT,
};


static CLUSTER_BUILD_COMP_SPV: &[u8] = include_bytes!("../../../res/shaders/cluster_build.comp.spv");
static CLUSTER_CULL_COMP_SPV: &[u8] = include_bytes!("../../../res/shaders/cluster_cull.comp.spv");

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
	pub _pad: u32,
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


pub struct ClusterManager {
	aabb_buffer: Box<dyn rhi::Buffer>,
	grid_buffers: [Box<dyn rhi::Buffer>; 2],
	point_index_list_buffers: [Box<dyn rhi::Buffer>; 2],
	spot_index_list_buffers: [Box<dyn rhi::Buffer>; 2],
	build_pipeline: Arc<dyn PipelineCompute>,
	_build_layout: Arc<dyn PipelineLayout>,
	cull_pipeline: Arc<dyn PipelineCompute>,
	_cull_layout: Arc<dyn PipelineLayout>,
	last_proj: [f32; 16],
	needs_rebuild: bool,
}

impl ClusterManager {
	pub fn new(pipemng: &dyn rhi::PipelineManager, alloc: &dyn rhi::Allocator) -> Result<Self, String> {
		let aabb_size = (TOTAL_CLUSTERS as usize * std::mem::size_of::<GpuClusterAABB>()) as u64;
		let grid_size = (TOTAL_CLUSTERS as usize * std::mem::size_of::<GpuClusterRecord>()) as u64;
		let pt_index_size = (TOTAL_CLUSTERS as usize * MAX_POINT_LIGHTS_PER_CLUSTER as usize * std::mem::size_of::<u32>()) as u64;
		let spot_index_size = (TOTAL_CLUSTERS as usize * MAX_SPOT_LIGHTS_PER_CLUSTER as usize * std::mem::size_of::<u32>()) as u64;

		let buffer_usage = BufferUsage::StorageBuffer | BufferUsage::DeviceAddress;
		let alloc_buf = |size: u64| {
			BufferBuilder::new(size)
				.usage(buffer_usage)
				.create(AllocationCreate::Dedicated)
				.location(AllocationLocation::PreferDevice)
				.build(alloc)
		};

		let aabb_buffer = alloc_buf(aabb_size);
		let grid_buffer_0 = alloc_buf(grid_size);
		let grid_buffer_1 = alloc_buf(grid_size);
		let point_index_list_buffer_0 = alloc_buf(pt_index_size);
		let point_index_list_buffer_1 = alloc_buf(pt_index_size);
		let spot_index_list_buffer_0 = alloc_buf(spot_index_size);
		let spot_index_list_buffer_1 = alloc_buf(spot_index_size);

		let build_shader = ShaderBuilder::new(ShaderStage::Compute, CLUSTER_BUILD_COMP_SPV, "main")
			.build(pipemng)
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

		let cull_shader = ShaderBuilder::new(ShaderStage::Compute, CLUSTER_CULL_COMP_SPV, "main")
			.build(pipemng)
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
			aabb_buffer,
			grid_buffers: [grid_buffer_0, grid_buffer_1],
			point_index_list_buffers: [point_index_list_buffer_0, point_index_list_buffer_1],
			spot_index_list_buffers: [spot_index_list_buffer_0, spot_index_list_buffer_1],
			build_pipeline,
			_build_layout: build_layout,
			cull_pipeline,
			_cull_layout: cull_layout,
			last_proj: [0.0; 16],
			needs_rebuild: true,
		})
	}

	pub fn grid_address(&self, frame_idx: usize) -> u64 {
		self.grid_buffers[frame_idx].address()
	}

	pub fn point_index_list_address(&self, frame_idx: usize) -> u64 {
		self.point_index_list_buffers[frame_idx].address()
	}

	pub fn spot_index_list_address(&self, frame_idx: usize) -> u64 {
		self.spot_index_list_buffers[frame_idx].address()
	}

	pub fn update_camera(&mut self, cmd: &mut dyn rhi::Command, inv_proj: [f32; 16], z_near: f32, z_far: f32) {
		if !self.needs_rebuild && self.last_proj == inv_proj {
			return;
		}

		self.last_proj = inv_proj;
		self.needs_rebuild = false;

		let pc = BuildPushConstants {
			inv_proj,
			aabb_buffer_address: self.aabb_buffer.address(),
			z_near,
			z_far,
			dim_x: CLUSTER_DIM_X,
			dim_y: CLUSTER_DIM_Y,
			dim_z: CLUSTER_DIM_Z,
			_pad: 0,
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
			aabb_buffer_address: self.aabb_buffer.address(),
			grid_buffer_address: self.grid_buffers[frame_idx].address(),
			point_index_list_address: self.point_index_list_buffers[frame_idx].address(),
			spot_index_list_address: self.spot_index_list_buffers[frame_idx].address(),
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
