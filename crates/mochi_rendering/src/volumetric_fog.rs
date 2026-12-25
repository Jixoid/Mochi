// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::sync::Arc;
use mochi_ecs::{InactiveInHierarchy, Scene, WorldTransform};
use mochi_math::{AABB, Mat4x4, Vec3};
use mochi_rhi::{
	self as rhi, AllocationCreate, AllocationLocation, BufferBuilder, BufferUsage, Format, PipelineCompute, PipelineComputeBuilder,
	PipelineLayout, PipelineLayoutBuilder, PushConstantSlot, ShaderStage, TransferTime, UploadBufferBuilder, VT,
};
use crate::system::FRAME_SLOTS;
use crate::{FogSettings, FogVolume, FogVolumeShape, Frustum};
use crate::graph::{GraphTexture, TextureDesc};
use crate::shaders::{BuiltinShader, FOG_INTEGRATE_COMP, FOG_SCATTER_COMP};


/// The fog volumes closest to the camera are the ones that show.
pub const MAX_FOG_VOLUMES: usize = 64;

/// Cells over the screen and into the distance.
const GRID: [u32; 3] = [160, 90, 64];


#[repr(C)]
#[derive(Copy, Clone, Debug)]
struct GpuFogVolume {
	world_to_local: [f32; 16],
	color: [f32; 4],
	emission: [f32; 4],
	params: [f32; 4],
	noise_offset: [f32; 4],
}

impl GpuFogVolume {
	fn new(volume: &FogVolume, world: &Mat4x4<f32>, time: f32) -> Self {
		let half = half_size(volume);
		let mut world_to_local = world.inverse();
		for (row, half) in world_to_local.rows.iter_mut().zip([half.x, half.y, half.z]) {
			*row /= half;
		}
		let noise_scale = 1.0 / volume.noise_size.max(0.01);
		let height = 2.0 * half.y * Vec3::new(world.rows[0].y, world.rows[1].y, world.rows[2].y).length();
		let glow = volume.emission_intensity.max(0.0);
		let wind = volume.wind * (time * noise_scale);
		Self {
			world_to_local: world_to_local.to_array(),
			color: [volume.color[0], volume.color[1], volume.color[2], volume.density],
			emission: [
				volume.emission[0] * glow,
				volume.emission[1] * glow,
				volume.emission[2] * glow,
				if volume.shape == FogVolumeShape::Ellipsoid { 1.0 } else { 0.0 },
			],
			params: [volume.edge_fade.clamp(0.0, 1.0), volume.height_falloff.max(0.0) * height, volume.noise_strength.clamp(0.0, 1.0), noise_scale],
			noise_offset: [wind.x, wind.y, wind.z, 0.0],
		}
	}
}

fn half_size(volume: &FogVolume) -> Vec3<f32> {
	let half = |size: f32| (size * 0.5).max(0.001);
	Vec3::new(half(volume.size.x), half(volume.size.y), half(volume.size.z))
}

#[repr(C)]
#[derive(Copy, Clone, Debug)]
struct ScatterPushConstants {
	scene_address: u64,
	volumes_address: u64,
	volume_count: u32,
	out_id: u32,
	history_id: u32,
	has_history: u32,
	frame: u32,
	depth_tex_id: u32,
}

#[repr(C)]
#[derive(Copy, Clone, Debug)]
struct IntegratePushConstants {
	scene_address: u64,
	in_id: u32,
	out_id: u32,
}

unsafe impl rhi::NoUninit for ScatterPushConstants {}
unsafe impl rhi::NoUninit for IntegratePushConstants {}


struct Stage {
	_layout: Arc<dyn PipelineLayout>,
	pipeline: Arc<dyn PipelineCompute>,
}

impl Stage {
	fn new<P>(pipemng: &dyn rhi::PipelineManager, shader: BuiltinShader) -> Self {
		let shader = shader.build(pipemng).expect("fog shader");
		let layout = PipelineLayoutBuilder::new(vec![PushConstantSlot {
			stage: ShaderStage::Compute,
			types: vec![VT::new(std::mem::size_of::<P>() as u64, 4, Format::Undefined, 1)],
		}])
		.build(pipemng)
		.expect("fog pipeline layout");
		let pipeline = PipelineComputeBuilder::new(layout.as_ref(), shader.as_ref()).build(pipemng).expect("fog pipeline");
		Self { _layout: layout, pipeline }
	}

	fn write<P: rhi::NoUninit>(&self, cmd: &mut dyn rhi::Command, out: &GraphTexture, pc: &P, groups: [u32; 3]) {
		out.record_storage(cmd, |cmd| {
			cmd.record_compute(|pass| {
				pass.bind_pipeline(self.pipeline.as_ref());
				pass.push_constant(ShaderStage::Compute, 0, pc);
				pass.dispatch(groups[0], groups[1], groups[2]);
			});
		});
	}
}

/// Volumetric fog: a grid of cells in front of the camera gets the fog and the light in each cell, over several frames,
/// and is then summed up along the view for the shaders to read (`lib::fog`).
pub struct VolumetricFog {
	scatter: Stage,
	integrate: Stage,
	/// One per frame in flight.
	buffers: [Option<Box<dyn rhi::Buffer>>; FRAME_SLOTS],
	count: u32,
}

impl VolumetricFog {
	pub fn new(pipemng: &dyn rhi::PipelineManager) -> Self {
		Self {
			scatter: Stage::new::<ScatterPushConstants>(pipemng, FOG_SCATTER_COMP),
			integrate: Stage::new::<IntegratePushConstants>(pipemng, FOG_INTEGRATE_COMP),
			buffers: Default::default(),
			count: 0,
		}
	}

	pub fn active(settings: &FogSettings) -> bool {
		settings.enabled && settings.volumetric
	}

	pub(crate) fn texture_desc() -> TextureDesc {
		TextureDesc::volume(GRID[0], GRID[1], GRID[2], Format::V4Float16)
	}

	/// Collects the scene's fog volumes for a frame.
	#[allow(clippy::too_many_arguments)]
	pub(crate) fn upload(
		&mut self,
		alloc: &dyn rhi::Allocator,
		uploader: &dyn rhi::Uploader,
		slot: usize,
		scene: &Scene,
		camera: Vec3<f32>,
		frustum: &Frustum,
		time: f32,
	) {
		let mut seen: Vec<(f32, GpuFogVolume)> = Vec::new();
		for (_, (volume, transform)) in scene.world().query::<(&FogVolume, &WorldTransform)>().without::<&InactiveInHierarchy>().iter() {
			let half = half_size(volume);
			if volume.density != 0.0 && frustum.intersects_transformed_aabb(&AABB::new(-half, half), &transform.to_array()) {
				let distance = (transform.translation() - camera).length();
				seen.push((distance, GpuFogVolume::new(volume, &transform.matrix(), time)));
			}
		}
		seen.sort_by(|a, b| a.0.total_cmp(&b.0));
		seen.truncate(MAX_FOG_VOLUMES);
		self.count = seen.len() as u32;
		if seen.is_empty() {
			return;
		}
		let volumes: Vec<GpuFogVolume> = seen.into_iter().map(|(_, v)| v).collect();
		let buffer = self.buffers[slot].get_or_insert_with(|| {
			BufferBuilder::new((MAX_FOG_VOLUMES * std::mem::size_of::<GpuFogVolume>()) as u64)
				.usage(BufferUsage::StorageBuffer | BufferUsage::DeviceAddress)
				.create(AllocationCreate::Mapped)
				.location(AllocationLocation::Auto)
				.build(alloc)
		});
		let bytes = unsafe { std::slice::from_raw_parts(volumes.as_ptr() as *const u8, std::mem::size_of_val(volumes.as_slice())) };
		UploadBufferBuilder::new(buffer.as_mut(), bytes).time(TransferTime::Now).upload(uploader);
	}

	/// Finds the fog and light of each cell into `cells`, mixed with those of the last frame, and sums them up in `out`.
	#[allow(clippy::too_many_arguments)]
	pub(crate) fn record(
		&self,
		cmd: &mut dyn rhi::Command,
		slot: usize,
		scene_address: u64,
		frame: u32,
		depth: &GraphTexture,
		history: &GraphTexture,
		cells: &GraphTexture,
		out: &GraphTexture,
	) {
		let volumes_address = self.buffers[slot].as_ref().map_or(0, |b| b.address());
		let pc = ScatterPushConstants {
			scene_address,
			volumes_address,
			volume_count: if volumes_address == 0 { 0 } else { self.count },
			out_id: cells.storage_id(),
			history_id: history.descriptor_id(),
			has_history: u32::from(history.has_history),
			frame,
			depth_tex_id: depth.descriptor_id(),
		};
		self.scatter.write(cmd, cells, &pc, GRID.map(|n| n.div_ceil(4)));
		let pc = IntegratePushConstants { scene_address, in_id: cells.descriptor_id(), out_id: out.storage_id() };
		self.integrate.write(cmd, out, &pc, [GRID[0].div_ceil(8), GRID[1].div_ceil(8), 1]);
	}
}


#[cfg(test)]
mod tests {
	use super::*;
	use mochi_math::{Transform, Vec4};

	#[test]
	fn a_volume_goes_from_minus_one_to_one_in_its_own_space() {
		let volume = FogVolume { size: Vec3::new(2.0, 4.0, 8.0), height_falloff: 0.5, ..Default::default() };
		let world = Transform { translation: Vec3::new(10.0, 0.0, 0.0), scale: Vec3::new(3.0, 1.0, 1.0), ..Default::default() }.to_mat4();
		let gpu = GpuFogVolume::new(&volume, &world, 0.0);
		let local = |p: Vec3<f32>| {
			let row = |i: usize| Vec4::new(gpu.world_to_local[i * 4], gpu.world_to_local[i * 4 + 1], gpu.world_to_local[i * 4 + 2], gpu.world_to_local[i * 4 + 3]);
			let p = Vec4::new(p.x, p.y, p.z, 1.0);
			[0, 1, 2].map(|i| row(i).dot(&p))
		};
		let corner = local(Vec3::new(13.0, -2.0, 4.0));
		for (got, want) in corner.into_iter().zip([1.0, -1.0, 1.0]) {
			assert!((got - want).abs() < 1e-4, "{corner:?}");
		}
		assert!((gpu.params[1] - 2.0).abs() < 1e-4, "the falloff counts over the whole height");
	}
}
