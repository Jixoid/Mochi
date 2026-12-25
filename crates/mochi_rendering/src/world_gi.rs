// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use mochi_ecs::{InactiveInHierarchy, LocalTransform, Scene, WorldTransform};
use mochi_material::{BlendMode, MaterialStorage};
use mochi_math::{Mat4x4, Vec3};
use mochi_rhi::{
	self as rhi, AccessFlags, AllocationCreate, AllocationLocation, BlendState, BufferBuilder, BufferUsage, Format, ImageBarrier, ImageLayout,
	PipelineCompute, PipelineComputeBuilder, PipelineGraphics, PipelineGraphicsBuilder, PipelineLayout, PipelineLayoutBuilder, PipelineStage,
	PushConstantSlot, ShaderStage, TransferTime, UploadBufferBuilder, VT,
};
use crate::graph::{GraphTexture, TextureDesc, TexturePool};
use crate::shaders::{
	BuiltinShader, FULLSCREEN_VERT, WORLD_GI_DEBUG_FRAG, WORLD_GI_DOWNSAMPLE_COMP, WORLD_GI_LIGHT_COMP, WORLD_GI_PROBES_COMP, WORLD_GI_VOXELIZE_COMP,
};
use crate::{GiMode, GlobalIlluminationSettings, HDR_COLOR_FORMAT, MeshRenderer, VoxelGiVolume};


/// Grids around the camera in mode `Sdf`; each has cells twice as large as the last.
const CASCADES: usize = 4;
/// Cells along each side of a cascade.
const CASCADE_CELLS: u32 = 64;
/// Cells between two probes.
const PROBE_CELLS: u32 = 4;
const PROBES: u32 = CASCADE_CELLS / PROBE_CELLS;
/// Cascades move in steps of this many cells.
const MOVE_CELLS: u32 = 8;
/// Cells along each side of a block, which has a list of the meshes near it.
const BLOCK: u32 = 8;
/// Meshes further away than this many cells are not looked at.
const REACH: f32 = 6.0;
/// The copies of a voxel volume's light with larger cells.
const MIPS: usize = 3;
/// The light of a voxel volume is renewed in this many frames.
const VOXEL_PARTS: u32 = 4;
/// The cascade that each frame renews: near ones more often.
const SCHEDULE: [usize; 8] = [0, 1, 0, 2, 0, 1, 0, 3];


#[repr(C)]
#[derive(Copy, Clone, Debug, Default)]
struct GpuGrid {
	origin: [f32; 3],
	cell: f32,
	size: [f32; 3],
	field_id: u32,
	light_id: u32,
	probes_id: u32,
	_pad: [u32; 2],
}

#[repr(C)]
#[derive(Copy, Clone, Debug, Default)]
struct GpuWorldGi {
	grids: [GpuGrid; CASCADES],
	grid_count: u32,
	cones: u32,
	intensity: f32,
	reflections: u32,
	mip_ids: [u32; 4],
}

#[repr(C)]
#[derive(Copy, Clone, Debug)]
struct GpuInstance {
	world_to_local: [f32; 16],
	scale: [f32; 3],
	range: f32,
	origin: [f32; 3],
	material: u32,
	cell: [f32; 3],
	_pad: u32,
	dims: [u32; 3],
	_pad2: u32,
	data: u64,
	_pad3: u64,
}

const _: () = {
	assert!(std::mem::size_of::<GpuGrid>() == 48);
	assert!(std::mem::size_of::<GpuInstance>() == 144);
};

#[repr(C)]
#[derive(Copy, Clone, Debug)]
struct VoxelizePushConstants {
	instances: u64,
	blocks: u64,
	materials: u64,
	origin: [f32; 3],
	cell: f32,
	size: [u32; 3],
	reach: f32,
	field_id: u32,
	albedo_id: u32,
}

#[repr(C)]
#[derive(Copy, Clone, Debug)]
struct LightPushConstants {
	scene: u64,
	grid: u32,
	albedo_id: u32,
	out_id: u32,
	probes_id: u32,
	probes_origin: [f32; 3],
	first_slice: u32,
}

#[repr(C)]
#[derive(Copy, Clone, Debug)]
struct ProbesPushConstants {
	scene: u64,
	grid: u32,
	out_id: u32,
	before_id: u32,
	frame: u32,
	moved: [i32; 3],
	_pad: u32,
}

#[repr(C)]
#[derive(Copy, Clone, Debug)]
struct DownsamplePushConstants {
	in_id: u32,
	out_id: u32,
}

#[repr(C)]
#[derive(Copy, Clone, Debug)]
struct DebugPushConstants {
	scene: u64,
}

unsafe impl rhi::NoUninit for VoxelizePushConstants {}
unsafe impl rhi::NoUninit for LightPushConstants {}
unsafe impl rhi::NoUninit for ProbesPushConstants {}
unsafe impl rhi::NoUninit for DownsamplePushConstants {}
unsafe impl rhi::NoUninit for DebugPushConstants {}


struct Stage {
	_layout: Arc<dyn PipelineLayout>,
	pipeline: Arc<dyn PipelineCompute>,
}

impl Stage {
	fn new<P>(pipemng: &dyn rhi::PipelineManager, shader: BuiltinShader) -> Self {
		let shader = shader.build(pipemng).expect("world GI shader");
		let layout = layout::<P>(pipemng, ShaderStage::Compute);
		let pipeline = PipelineComputeBuilder::new(layout.as_ref(), shader.as_ref()).build(pipemng).expect("world GI pipeline");
		Self { _layout: layout, pipeline }
	}

	fn dispatch<P: rhi::NoUninit>(&self, cmd: &mut dyn rhi::Command, pc: &P, groups: [u32; 3]) {
		cmd.record_compute(|pass| {
			pass.bind_pipeline(self.pipeline.as_ref());
			pass.push_constant(ShaderStage::Compute, 0, pc);
			pass.dispatch(groups[0], groups[1], groups[2]);
		});
	}
}

fn layout<P>(pipemng: &dyn rhi::PipelineManager, stage: ShaderStage) -> Arc<dyn PipelineLayout> {
	PipelineLayoutBuilder::new(vec![PushConstantSlot {
		stage,
		types: vec![VT::new(std::mem::size_of::<P>() as u64, 4, Format::Undefined, 1)],
	}])
	.build(pipemng)
	.expect("world GI pipeline layout")
}

/// A 3D texture that stays from frame to frame.
struct Volume {
	texture: GraphTexture,
	written: bool,
}

impl Volume {
	fn new(gpu: &rhi::GpuContext, pool: &mut TexturePool, [w, h, d]: [u32; 3]) -> Self {
		Self {
			texture: pool.lasting_volume(gpu, TextureDesc::volume(w, h, d, Format::V4Float16)),
			written: false,
		}
	}

	fn id(&self) -> u32 {
		self.texture.descriptor_id()
	}
}

/// Records writes of `volumes` between the transitions they need. Without `keep` their old content is lost.
fn write_volumes(cmd: &mut dyn rhi::Command, volumes: &mut [&mut Volume], keep: bool, write: impl FnOnce(&mut dyn rhi::Command)) {
	let readers = PipelineStage::ComputeShader | PipelineStage::FragmentShader;
	let barriers = |writing: bool| -> Vec<ImageBarrier<'_>> {
		volumes
			.iter()
			.map(|v| {
				let before = if keep && v.written { ImageLayout::ShaderReadOnly } else { ImageLayout::Undefined };
				ImageBarrier {
					image: v.texture.image(),
					src_stage: if writing { readers } else { PipelineStage::ComputeShader },
					src_access: if writing { AccessFlags::empty() } else { AccessFlags::ShaderWrite },
					dst_stage: if writing { PipelineStage::ComputeShader } else { readers },
					dst_access: if writing { AccessFlags::ShaderWrite } else { AccessFlags::ShaderRead },
					old_layout: if writing { before } else { ImageLayout::General },
					new_layout: if writing { ImageLayout::General } else { ImageLayout::ShaderReadOnly },
					range: rhi::ImageSubresourceRange::default(),
					aspect: None,
				}
			})
			.collect()
	};
	cmd.pipeline_barrier(&[], &barriers(true));
	write(cmd);
	cmd.pipeline_barrier(&[], &barriers(false));
	for v in volumes {
		v.written = true;
	}
}

struct Probes {
	halves: [Volume; 2],
	current: usize,
	/// The corner of the grid when `current` was written.
	origin: Option<[i32; 3]>,
}

struct Grid {
	size: [u32; 3],
	cell: f32,
	/// The corner, in steps of `MOVE_CELLS` cells for a cascade.
	step: [i32; 3],
	origin: Vec3<f32>,
	/// What the field was made from.
	signature: Option<u64>,
	field: Volume,
	albedo: Volume,
	light: Volume,
	probes: Option<Probes>,
	mips: Vec<Volume>,
}

impl Grid {
	fn new(gpu: &rhi::GpuContext, pool: &mut TexturePool, size: [u32; 3], cell: f32, probes: bool) -> Self {
		let mut volume = |size| Volume::new(gpu, pool, size);
		let probe_size = [PROBES, PROBES, PROBES * 3];
		Self {
			size,
			cell,
			step: [i32::MAX; 3],
			origin: Vec3::ZERO,
			signature: None,
			field: volume(size),
			albedo: volume(size),
			light: volume(size),
			probes: probes.then(|| Probes { halves: [volume(probe_size), volume(probe_size)], current: 0, origin: None }),
			mips: if probes { Vec::new() } else { (1..=MIPS).map(|level| volume(size.map(|n| n >> level))).collect() },
		}
	}

	fn free(self, pool: &mut TexturePool) {
		let probes = self.probes.into_iter().flat_map(|p| p.halves);
		for volume in [self.field, self.albedo, self.light].into_iter().chain(probes).chain(self.mips) {
			pool.free(volume.texture);
		}
	}

	fn gpu(&self) -> GpuGrid {
		GpuGrid {
			origin: [self.origin.x, self.origin.y, self.origin.z],
			cell: self.cell,
			size: self.size.map(|n| n as f32),
			field_id: self.field.id(),
			light_id: self.light.id(),
			probes_id: self.probes.as_ref().map_or(0, |p| p.halves[p.current].id()),
			_pad: [0; 2],
		}
	}
}

/// A mesh that takes part, with its box in the world.
struct Body {
	min: Vec3<f32>,
	max: Vec3<f32>,
	signature: u64,
	gpu: GpuInstance,
}

fn box_around(matrix: &Mat4x4<f32>, center: [f32; 3], half: [f32; 3]) -> (Vec3<f32>, Vec3<f32>) {
	let axis = |row: usize| {
		let r = &matrix.rows[row];
		let middle = r.x * center[0] + r.y * center[1] + r.z * center[2] + r.w;
		(middle, r.x.abs() * half[0] + r.y.abs() * half[1] + r.z.abs() * half[2])
	};
	let [(x, hx), (y, hy), (z, hz)] = [axis(0), axis(1), axis(2)];
	(Vec3::new(x - hx, y - hy, z - hz), Vec3::new(x + hx, y + hy, z + hz))
}

fn collect_bodies(scene: &Scene, materials: &mut MaterialStorage) -> Vec<Body> {
	let mut bodies = Vec::new();
	let mut query = scene.world().query::<(&LocalTransform, Option<&WorldTransform>, &MeshRenderer)>().without::<&InactiveInHierarchy>();
	for (_, (local, world, renderer)) in query.iter() {
		let material = &renderer.material;
		let see_through = matches!(material.blend_mode(), BlendMode::Transparent | BlendMode::Additive);
		if !renderer.is_visible || !renderer.cast_shadows || see_through {
			continue;
		}
		let Some(sdf) = renderer.mesh.sdf() else { continue };
		let matrix = world.map_or_else(|| local.matrix(), WorldTransform::matrix);
		let r = &matrix.rows;
		let length = |x: f32, y: f32, z: f32| (x * x + y * y + z * z).sqrt();
		let scale = [length(r[0].x, r[1].x, r[2].x), length(r[0].y, r[1].y, r[2].y), length(r[0].z, r[1].z, r[2].z)];
		if scale.iter().any(|&s| s < 1e-6 || !s.is_finite()) {
			continue;
		}
		let grid = &sdf.grid;
		let half = [0, 1, 2].map(|i| grid.cell[i] * (grid.dims[i] as f32 - 1.0) * 0.5);
		let center = [0, 1, 2].map(|i| grid.origin[i] + half[i]);
		let (min, max) = box_around(&matrix, center, half);

		let look = material.to_gpu_data();
		let mut hasher = DefaultHasher::new();
		sdf.address().hash(&mut hasher);
		for value in matrix.to_array().iter().chain(&look.base_color).chain(&look.emissive) {
			value.to_bits().hash(&mut hasher);
		}
		(look.albedo_texture_id, look.emissive_texture_id).hash(&mut hasher);
		bodies.push(Body {
			min,
			max,
			signature: hasher.finish(),
			gpu: GpuInstance {
				world_to_local: matrix.inverse().to_array(),
				scale,
				range: grid.range,
				origin: grid.origin,
				material: materials.register(Arc::clone(material)),
				cell: grid.cell,
				_pad: 0,
				dims: grid.dims,
				_pad2: 0,
				data: sdf.address(),
				_pad3: 0,
			},
		});
	}
	bodies
}

/// The first and last block along each axis that something from `min` to `max` can be near.
fn blocks_of(min: Vec3<f32>, max: Vec3<f32>, origin: Vec3<f32>, cell: f32, size: [u32; 3]) -> Option<[(u32, u32); 3]> {
	let reach = REACH * cell;
	let block = cell * BLOCK as f32;
	let axis = |lo: f32, hi: f32, origin: f32, cells: u32| {
		let first = ((lo - reach - origin) / block).floor();
		let last = ((hi + reach - origin) / block).floor();
		let count = (cells / BLOCK) as f32;
		(last >= 0.0 && first < count).then(|| (first.max(0.0) as u32, last.min(count - 1.0) as u32))
	};
	Some([axis(min.x, max.x, origin.x, size[0])?, axis(min.y, max.y, origin.y, size[1])?, axis(min.z, max.z, origin.z, size[2])?])
}

/// The block lists of a grid as the shader reads them, and a hash of what is in them.
fn block_lists(bodies: &[Body], origin: Vec3<f32>, cell: f32, size: [u32; 3]) -> (Vec<u32>, u64) {
	let dims = size.map(|n| n / BLOCK);
	let count = (dims[0] * dims[1] * dims[2]) as usize;
	let near: Vec<(u32, [(u32, u32); 3])> =
		bodies.iter().enumerate().filter_map(|(i, b)| Some((i as u32, blocks_of(b.min, b.max, origin, cell, size)?))).collect();
	let mut signature = 0u64;
	for (i, _) in &near {
		signature = signature.wrapping_add(bodies[*i as usize].signature);
	}
	signature = signature.wrapping_mul(31).wrapping_add(near.len() as u64);

	let each = |visit: &mut dyn FnMut(usize, u32)| {
		for (body, [x, y, z]) in &near {
			for k in z.0..=z.1 {
				for j in y.0..=y.1 {
					for i in x.0..=x.1 {
						visit((i + dims[0] * (j + dims[1] * k)) as usize, *body);
					}
				}
			}
		}
	};
	let mut lists = vec![0u32; count + 1];
	each(&mut |block, _| lists[block + 1] += 1);
	lists[0] = count as u32 + 1;
	for i in 0..count {
		lists[i + 1] += lists[i];
	}
	let mut next = lists[..count].to_vec();
	lists.resize(lists[count] as usize, 0);
	each(&mut |block, body| {
		lists[next[block] as usize] = body;
		next[block] += 1;
	});
	(lists, signature)
}

/// Where a cascade around `camera` starts, in steps.
fn cascade_step(camera: Vec3<f32>, cell: f32) -> [i32; 3] {
	let step = cell * MOVE_CELLS as f32;
	let half = (CASCADE_CELLS / MOVE_CELLS / 2) as i32;
	[camera.x, camera.y, camera.z].map(|v| (v / step).round() as i32 - half)
}

fn step_origin(step: [i32; 3], cell: f32) -> Vec3<f32> {
	let size = cell * MOVE_CELLS as f32;
	Vec3::new(step[0] as f32 * size, step[1] as f32 * size, step[2] as f32 * size)
}

/// What a frame does with a grid.
struct Work {
	grid: usize,
	/// Where the block lists are in the frame's buffer, if the meshes are to be looked at again.
	voxelize: Option<u64>,
	/// The slices whose light is renewed.
	slices: (u32, u32),
	/// The probes before this update: their texture, the corner of the grid and how far it has moved.
	probes: Option<(u32, Vec3<f32>, [i32; 3])>,
}

/// Light from the world outside of the image, in grids of cells that all the shaders can trace rays through
/// (`lib::world_gi`). The meshes' distance fields are put into the grids on the GPU, so nothing is baked and everything
/// may move.
pub struct WorldGi {
	voxelize: Stage,
	light: Stage,
	probes: Stage,
	downsample: Stage,
	debug_layout: Arc<dyn PipelineLayout>,
	debug: Option<Arc<dyn PipelineGraphics>>,
	grids: Vec<Grid>,
	mode: GiMode,
	/// One per frame in flight.
	buffers: [Option<Box<dyn rhi::Buffer>>; 2],
	instances: u64,
	work: Vec<Work>,
	frame: u32,
}

impl WorldGi {
	pub fn new(pipemng: &dyn rhi::PipelineManager) -> Self {
		Self {
			voxelize: Stage::new::<VoxelizePushConstants>(pipemng, WORLD_GI_VOXELIZE_COMP),
			light: Stage::new::<LightPushConstants>(pipemng, WORLD_GI_LIGHT_COMP),
			probes: Stage::new::<ProbesPushConstants>(pipemng, WORLD_GI_PROBES_COMP),
			downsample: Stage::new::<DownsamplePushConstants>(pipemng, WORLD_GI_DOWNSAMPLE_COMP),
			debug_layout: layout::<DebugPushConstants>(pipemng, ShaderStage::Pixel),
			debug: None,
			grids: Vec::new(),
			mode: GiMode::Off,
			buffers: [None, None],
			instances: 0,
			work: Vec::new(),
			frame: 0,
		}
	}

	pub fn active(settings: &GlobalIlluminationSettings) -> bool {
		matches!(settings.mode, GiMode::Voxel | GiMode::Sdf) && settings.intensity > 0.0
	}

	/// Frees the grids; the next frame that needs them starts anew.
	pub(crate) fn clear(&mut self, pool: &mut TexturePool) {
		for grid in self.grids.drain(..) {
			grid.free(pool);
		}
		self.work.clear();
	}

	/// Places the grids for a frame and uploads what its passes read. Returns the address of the grids for the shaders, or
	/// 0 if there are none (`Voxel` without a volume).
	#[allow(clippy::too_many_arguments)]
	pub(crate) fn update(
		&mut self,
		gpu: &rhi::GpuContext,
		pool: &mut TexturePool,
		materials: &mut MaterialStorage,
		slot: usize,
		scene: &Scene,
		camera: Vec3<f32>,
		settings: &GlobalIlluminationSettings,
	) -> u64 {
		self.work.clear();
		self.frame = self.frame.wrapping_add(1);
		if !Self::active(settings) {
			self.clear(pool);
			return 0;
		}
		if self.mode != settings.mode {
			self.clear(pool);
			self.mode = settings.mode;
		}
		let due = match settings.mode {
			GiMode::Voxel => self.place_volume(gpu, pool, scene, camera),
			_ => self.place_cascades(gpu, pool, camera, settings.cell_size.clamp(0.02, 10.0)),
		};
		if self.grids.is_empty() {
			return 0;
		}

		let bodies = collect_bodies(scene, materials);
		let mut data = vec![0u8; std::mem::size_of::<GpuWorldGi>().next_multiple_of(16)];
		let instances_at = data.len() as u64;
		for body in &bodies {
			data.extend_from_slice(bytes_of(std::slice::from_ref(&body.gpu)));
		}
		for index in due {
			let grid = &mut self.grids[index];
			let (lists, signature) = block_lists(&bodies, grid.origin, grid.cell, grid.size);
			let first = grid.signature.is_none();
			let voxelize = (grid.signature != Some(signature)).then(|| {
				grid.signature = Some(signature);
				let at = data.len() as u64;
				data.extend_from_slice(bytes_of(&lists));
				data.resize(data.len().next_multiple_of(16), 0);
				at
			});
			let depth = grid.size[2];
			let part = depth.div_ceil(VOXEL_PARTS).next_multiple_of(4);
			let slices = if grid.probes.is_some() || first { (0, depth) } else { ((self.frame % VOXEL_PARTS) * part, part) };
			let step = grid.step;
			let probes = grid.probes.as_mut().map(|p| {
				let before = p.origin.replace(step);
				let id = if before.is_some() { p.halves[p.current].id() } else { 0 };
				p.current = 1 - p.current;
				let from = before.unwrap_or(step);
				let moved = [0, 1, 2].map(|i| (step[i].wrapping_sub(from[i])).wrapping_mul((MOVE_CELLS / PROBE_CELLS) as i32));
				(id, step_origin(from, grid.cell), moved)
			});
			self.work.push(Work { grid: index, voxelize, slices, probes });
		}

		let mut world = GpuWorldGi {
			grid_count: self.grids.len() as u32,
			cones: u32::from(settings.mode == GiMode::Voxel),
			intensity: settings.intensity,
			reflections: u32::from(settings.reflections),
			..Default::default()
		};
		for (gpu, grid) in world.grids.iter_mut().zip(&self.grids) {
			*gpu = grid.gpu();
		}
		for (id, mip) in world.mip_ids.iter_mut().zip(self.grids.iter().flat_map(|g| &g.mips)) {
			*id = mip.id();
		}
		let head = bytes_of(std::slice::from_ref(&world));
		data[..head.len()].copy_from_slice(head);

		if self.buffers[slot].as_ref().is_none_or(|b| b.size() < data.len() as u64) {
			self.buffers[slot] = Some(
				BufferBuilder::new((data.len() as u64).next_power_of_two().max(16384))
					.usage(BufferUsage::StorageBuffer | BufferUsage::DeviceAddress)
					.create(AllocationCreate::Mapped)
					.location(AllocationLocation::Auto)
					.build(gpu.allocator.as_ref()),
			);
		}
		let Some(buffer) = &mut self.buffers[slot] else { return 0 };
		UploadBufferBuilder::new(buffer.as_mut(), &data).time(TransferTime::Now).upload(gpu.uploader.as_ref());
		let address = buffer.address();
		self.instances = address + instances_at;
		for work in &mut self.work {
			work.voxelize = work.voxelize.map(|at| address + at);
		}
		address
	}

	/// Returns the grids to renew in this frame.
	fn place_volume(&mut self, gpu: &rhi::GpuContext, pool: &mut TexturePool, scene: &Scene, camera: Vec3<f32>) -> Vec<usize> {
		let mut nearest: Option<(f32, Vec3<f32>, Vec3<f32>, u32)> = None;
		for (_, (volume, transform)) in scene.world().query::<(&VoxelGiVolume, &WorldTransform)>().without::<&InactiveInHierarchy>().iter() {
			let r = transform.matrix().rows;
			let scale = |i: usize| Vec3::new([r[0].x, r[0].y, r[0].z][i], [r[1].x, r[1].y, r[1].z][i], [r[2].x, r[2].y, r[2].z][i]).length();
			let size = Vec3::new(volume.size.x.abs() * scale(0), volume.size.y.abs() * scale(1), volume.size.z.abs() * scale(2));
			let center = transform.translation();
			let away = camera - center;
			let outside = (Vec3::new(away.x.abs(), away.y.abs(), away.z.abs()) - size * 0.5).max(&Vec3::ZERO).length();
			if size.x.max(size.y).max(size.z) > 0.01 && nearest.is_none_or(|(d, ..)| outside < d) {
				nearest = Some((outside, center, size, volume.resolution));
			}
		}
		let Some((_, center, size, resolution)) = nearest else {
			self.clear(pool);
			return Vec::new();
		};
		let cell = size.x.max(size.y).max(size.z) / resolution.clamp(16, 160) as f32;
		let cells = [size.x, size.y, size.z].map(|s| ((s / cell).round().max(1.0) as u32).next_multiple_of(BLOCK));
		if self.grids.first().is_none_or(|g| g.size != cells) {
			self.clear(pool);
			self.grids.push(Grid::new(gpu, pool, cells, cell, false));
		}
		let grid = &mut self.grids[0];
		let origin = center - Vec3::new(cells[0] as f32, cells[1] as f32, cells[2] as f32) * (cell * 0.5);
		if grid.origin != origin || grid.cell != cell {
			(grid.origin, grid.cell, grid.signature) = (origin, cell, None);
		}
		vec![0]
	}

	fn place_cascades(&mut self, gpu: &rhi::GpuContext, pool: &mut TexturePool, camera: Vec3<f32>, cell: f32) -> Vec<usize> {
		if self.grids.first().is_none_or(|g| g.cell != cell) {
			self.clear(pool);
			for k in 0..CASCADES {
				self.grids.push(Grid::new(gpu, pool, [CASCADE_CELLS; 3], cell * (1 << k) as f32, true));
			}
		}
		let next = SCHEDULE[self.frame as usize % SCHEDULE.len()];
		let mut due = Vec::new();
		for (index, grid) in self.grids.iter_mut().enumerate() {
			let step = cascade_step(camera, grid.cell);
			let far = (0..3).any(|i| step[i].abs_diff(grid.step[i]) > 2);
			if index == next || grid.signature.is_none() || far {
				if grid.step != step {
					(grid.step, grid.origin) = (step, step_origin(step, grid.cell));
					// The lists alone do not tell that the grid has moved.
					grid.signature = grid.signature.map(|s| !s);
				}
				due.push(index);
			}
		}
		due
	}

	/// The passes that [`Self::update`] has planned.
	pub(crate) fn record(&mut self, cmd: &mut dyn rhi::Command, scene: u64, materials: u64) {
		for work in &self.work {
			let Some(blocks) = work.voxelize else { continue };
			let grid = &mut self.grids[work.grid];
			let pc = VoxelizePushConstants {
				instances: self.instances,
				blocks,
				materials,
				origin: [grid.origin.x, grid.origin.y, grid.origin.z],
				cell: grid.cell,
				size: grid.size,
				reach: REACH * grid.cell,
				field_id: grid.field.texture.storage_id(),
				albedo_id: grid.albedo.texture.storage_id(),
			};
			let groups = grid.size.map(|n| n.div_ceil(8));
			write_volumes(cmd, &mut [&mut grid.field, &mut grid.albedo], false, |cmd| self.voxelize.dispatch(cmd, &pc, groups));
		}

		for work in &self.work {
			let grid = &mut self.grids[work.grid];
			let (mut probes_id, from, _) = work.probes.unwrap_or((0, Vec3::ZERO, [0; 3]));
			if !grid.mips.is_empty() {
				probes_id = u32::from(grid.mips.iter().all(|m| m.written));
			}
			let (first_slice, count) = work.slices;
			let pc = LightPushConstants {
				scene,
				grid: work.grid as u32,
				albedo_id: grid.albedo.id(),
				out_id: grid.light.texture.storage_id(),
				probes_id,
				probes_origin: [from.x, from.y, from.z],
				first_slice,
			};
			let groups = [grid.size[0].div_ceil(4), grid.size[1].div_ceil(4), count.div_ceil(4)];
			let whole = count >= grid.size[2];
			write_volumes(cmd, &mut [&mut grid.light], !whole, |cmd| self.light.dispatch(cmd, &pc, groups));

			let mut from_id = grid.light.id();
			for mip in &mut grid.mips {
				let pc = DownsamplePushConstants { in_id: from_id, out_id: mip.texture.storage_id() };
				from_id = mip.id();
				let desc = mip.texture.desc;
				let groups = [desc.width.div_ceil(4), desc.height.div_ceil(4), desc.depth.div_ceil(4)];
				write_volumes(cmd, &mut [mip], false, |cmd| self.downsample.dispatch(cmd, &pc, groups));
			}
		}

		for work in &self.work {
			let Some((before_id, _, moved)) = work.probes else { continue };
			let Some(probes) = &mut self.grids[work.grid].probes else { continue };
			let out = &mut probes.halves[probes.current];
			let pc = ProbesPushConstants {
				scene,
				grid: work.grid as u32,
				out_id: out.texture.storage_id(),
				before_id,
				frame: self.frame % 4096,
				moved,
				_pad: 0,
			};
			write_volumes(cmd, &mut [out], false, |cmd| self.probes.dispatch(cmd, &pc, [PROBES.div_ceil(4); 3]));
		}
	}

	/// Draws the grids over the image, as rays see them.
	pub(crate) fn record_debug(&mut self, cmd: &mut dyn rhi::Command, gpu: &rhi::GpuContext, target: &GraphTexture, scene: u64) {
		let pipemng = gpu.pipeline_manager.as_ref();
		let layout = &self.debug_layout;
		let pipeline = self.debug.get_or_insert_with(|| {
			let vert = FULLSCREEN_VERT.build(pipemng).expect("fullscreen shader");
			let frag = WORLD_GI_DEBUG_FRAG.build(pipemng).expect("world GI shader");
			PipelineGraphicsBuilder::new(layout.as_ref(), vec![vert.as_ref(), frag.as_ref()])
				.color_targets(&[rhi::ColorTargetState::new(HDR_COLOR_FORMAT, BlendState::DISABLED)])
				.build(pipemng)
				.expect("world GI pipeline")
		});
		let rt = target.render_target(gpu.device.as_ref(), Some([0.0; 4]));
		cmd.record_graphics(rt.as_ref(), |pass| {
			pass.set_viewport_and_scissor(target.desc.width, target.desc.height);
			pass.bind_pipeline(pipeline.as_ref());
			pass.push_constant(ShaderStage::Pixel, 0, &DebugPushConstants { scene });
			pass.draw(3, 1, 0, 0);
		});
	}
}

fn bytes_of<T: Copy>(items: &[T]) -> &[u8] {
	unsafe { std::slice::from_raw_parts(items.as_ptr() as *const u8, std::mem::size_of_val(items)) }
}


#[cfg(test)]
mod tests {
	use super::*;

	fn body(min: [f32; 3], max: [f32; 3], signature: u64) -> Body {
		Body {
			min: Vec3::new(min[0], min[1], min[2]),
			max: Vec3::new(max[0], max[1], max[2]),
			signature,
			gpu: GpuInstance {
				world_to_local: [0.0; 16],
				scale: [1.0; 3],
				range: 1.0,
				origin: [0.0; 3],
				material: 0,
				cell: [1.0; 3],
				_pad: 0,
				dims: [2; 3],
				_pad2: 0,
				data: 0,
				_pad3: 0,
			},
		}
	}

	fn list(lists: &[u32], block: usize) -> &[u32] {
		&lists[lists[block] as usize..lists[block + 1] as usize]
	}

	#[test]
	fn blocks_list_the_meshes_near_them() {
		// 4 x 1 x 1 blocks of 8 m; a mesh reaches 6 m further than it is large.
		let bodies = [body([1.0, 1.0, 1.0], [1.5, 2.0, 2.0], 1), body([17.0, 0.0, 0.0], [40.0, 1.0, 1.0], 2), body([100.0; 3], [101.0; 3], 3)];
		let (lists, signature) = block_lists(&bodies, Vec3::ZERO, 1.0, [32, 8, 8]);
		assert_eq!([0, 1, 2, 3].map(|b| list(&lists, b).to_vec()), [vec![0], vec![1], vec![1], vec![1]]);
		let (_, moved) = block_lists(&bodies[..2], Vec3::ZERO, 1.0, [32, 8, 8]);
		assert_eq!(signature, moved, "a mesh that is too far away does not count");
		let (_, other) = block_lists(&bodies[..1], Vec3::ZERO, 1.0, [32, 8, 8]);
		assert_ne!(signature, other);
	}

	#[test]
	fn cascades_stay_around_the_camera() {
		for x in [-13.3f32, 0.0, 0.79, 0.81, 250.0] {
			let cell = 0.2;
			let origin = step_origin(cascade_step(Vec3::new(x, 0.0, 0.0), cell), cell);
			let middle = origin.x + cell * CASCADE_CELLS as f32 * 0.5;
			assert!((middle - x).abs() <= cell * MOVE_CELLS as f32 * 0.5 + 1e-3, "{x}: {middle}");
		}
	}
}
