// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use crate::cluster::{CLUSTER_DIM_X, CLUSTER_DIM_Y, CLUSTER_DIM_Z, MAX_POINT_LIGHTS_PER_CLUSTER};
use crate::shadow::MAX_SHADOW_CASTING_SPOT_LIGHTS;
use mochi_rhi::{self as rhi, AllocationCreate, AllocationLocation, BufferBuilder, BufferUsage, TransferTime, UploadBufferBuilder};
use crate::{Camera, DirectionalLight, FogSettings, PointLight, SpotLight};
use mochi_ecs::{InactiveInHierarchy, WorldTransform, Scene, LocalTransform};


pub const MAX_DIRECTIONAL_LIGHTS: usize = 4;

#[repr(C, align(16))]
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct DirectionalLightGpuData {
	pub direction: [f32; 4],
	pub color: [f32; 4],
}

#[repr(C, align(16))]
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct PointLightGpuData {
	pub position: [f32; 4],
	pub color: [f32; 4],
}

#[repr(C, align(16))]
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct SpotLightGpuData {
	pub position_radius: [f32; 4],
	pub color_intensity: [f32; 4],
	pub direction_cos_inner: [f32; 4],
	pub params: [f32; 4],
	pub shadow_view_proj: [f32; 16],
}

const _: () = {
	assert!(std::mem::size_of::<SpotLightGpuData>() == 128);
};

#[repr(C, align(16))]
#[derive(Copy, Clone, Debug)]
pub struct SceneFrameData {
	pub view: [f32; 16],
	pub proj: [f32; 16],
	pub view_proj: [f32; 16],
	pub inv_view_proj: [f32; 16],
	pub camera_position: [f32; 4],
	pub ambient_color: [f32; 4],
	pub cluster_grid_address: u64,
	pub point_light_index_list_address: u64,
	pub spot_light_index_list_address: u64,
	pub point_lights_address: u64,
	pub spot_lights_address: u64,
	pub cluster_screen_size: [f32; 2],
	pub z_near: f32,
	pub z_far: f32,
	pub cluster_dims: [u32; 4],
	pub dir_light_count: u32,
	pub point_light_count: u32,
	pub spot_light_count: u32,
	pub mip_bias: f32,
	/// The 3D texture of the volumetric fog, 0 without one.
	pub fog_volume_id: u32,
	pub _pad1: u32,
	pub dir_lights: [DirectionalLightGpuData; MAX_DIRECTIONAL_LIGHTS],
	pub cascade_view_proj: [[[f32; 16]; 4]; MAX_DIRECTIONAL_LIGHTS],
	pub cascade_split_depths: [f32; 4],
	pub cascade_shadow_ids: [[u32; 4]; MAX_DIRECTIONAL_LIGHTS],
	pub prev_view_proj: [f32; 16],
	pub jitter: [f32; 4],
	pub ibl_ids: [u32; 4],
	pub ibl_params: [f32; 4],
	/// SSAO texture id, whether SSAO is on, half-resolution depth id, id + 1 of the indirect light or 0.
	pub ssao_data: [u32; 4],
	/// Exponential height fog, see `res/shaders/fog.glsl`:
	/// `[0]` = (density, height_falloff, base_height, start_distance),
	/// `[1]` = (color.rgb, max_opacity),
	/// `[2]` = (enabled, use_sky_color, sun_scattering, unused)
	pub fog_params: [[f32; 4]; 4],
	pub point_shadow_view_proj: [[[f32; 16]; 6]; crate::shadow::MAX_SHADOW_CASTING_POINT_LIGHTS],
	pub point_shadow_ids: [[u32; 6]; crate::shadow::MAX_SHADOW_CASTING_POINT_LIGHTS],
	pub point_shadow_light_indices: [u32; crate::shadow::MAX_SHADOW_CASTING_POINT_LIGHTS],
	/// The grids of the world's global illumination, 0 without them.
	pub world_gi_address: u64,
}

const _: () = {
	assert!(std::mem::size_of::<SceneFrameData>() == 3472);
	assert!(std::mem::offset_of!(SceneFrameData, cluster_grid_address) == 288);
	assert!(std::mem::offset_of!(SceneFrameData, point_light_index_list_address) == 296);
	assert!(std::mem::offset_of!(SceneFrameData, spot_light_index_list_address) == 304);
	assert!(std::mem::offset_of!(SceneFrameData, point_lights_address) == 312);
	assert!(std::mem::offset_of!(SceneFrameData, spot_lights_address) == 320);
	assert!(std::mem::offset_of!(SceneFrameData, cluster_screen_size) == 328);
	assert!(std::mem::offset_of!(SceneFrameData, z_near) == 336);
	assert!(std::mem::offset_of!(SceneFrameData, z_far) == 340);
	assert!(std::mem::offset_of!(SceneFrameData, cluster_dims) == 344);
	assert!(std::mem::offset_of!(SceneFrameData, dir_light_count) == 360);
	assert!(std::mem::offset_of!(SceneFrameData, point_light_count) == 364);
	assert!(std::mem::offset_of!(SceneFrameData, spot_light_count) == 368);
	assert!(std::mem::offset_of!(SceneFrameData, dir_lights) == 384);
	assert!(std::mem::offset_of!(SceneFrameData, cascade_view_proj) == 512);
	assert!(std::mem::offset_of!(SceneFrameData, cascade_split_depths) == 1536);
	assert!(std::mem::offset_of!(SceneFrameData, cascade_shadow_ids) == 1552);
	assert!(std::mem::offset_of!(SceneFrameData, prev_view_proj) == 1616);
	assert!(std::mem::offset_of!(SceneFrameData, jitter) == 1680);
	assert!(std::mem::offset_of!(SceneFrameData, ibl_ids) == 1696);
	assert!(std::mem::offset_of!(SceneFrameData, ibl_params) == 1712);
	assert!(std::mem::offset_of!(SceneFrameData, ssao_data) == 1728);
	assert!(std::mem::offset_of!(SceneFrameData, fog_params) == 1744);
	assert!(std::mem::offset_of!(SceneFrameData, point_shadow_view_proj) == 1808);
	assert!(std::mem::offset_of!(SceneFrameData, point_shadow_ids) == 3344);
	assert!(std::mem::offset_of!(SceneFrameData, point_shadow_light_indices) == 3440);
	assert!(std::mem::offset_of!(SceneFrameData, world_gi_address) == 3456);
};

impl Default for SceneFrameData {
	fn default() -> Self {
		let identity_mat = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0];
		Self {
			view: identity_mat,
			proj: identity_mat,
			view_proj: identity_mat,
			inv_view_proj: identity_mat,
			camera_position: [0.0, 0.0, 0.0, 0.0],
			ambient_color: [0.03, 0.03, 0.03, 0.016],
			cluster_grid_address: 0,
			point_light_index_list_address: 0,
			spot_light_index_list_address: 0,
			point_lights_address: 0,
			spot_lights_address: 0,
			world_gi_address: 0,
			cluster_screen_size: [1.0, 1.0],
			z_near: 0.1,
			z_far: 1000.0,
			cluster_dims: [CLUSTER_DIM_X, CLUSTER_DIM_Y, CLUSTER_DIM_Z, MAX_POINT_LIGHTS_PER_CLUSTER],
			dir_light_count: 0,
			point_light_count: 0,
			spot_light_count: 0,
			mip_bias: 0.0,
			fog_volume_id: 0,
			_pad1: 0,
			dir_lights: [DirectionalLightGpuData::default(); MAX_DIRECTIONAL_LIGHTS],
			cascade_view_proj: [[identity_mat; 4]; MAX_DIRECTIONAL_LIGHTS],
			cascade_split_depths: [2.5, 8.0, 24.0, 80.0],
			cascade_shadow_ids: [[0; 4]; MAX_DIRECTIONAL_LIGHTS],
			prev_view_proj: identity_mat,
			jitter: [0.0; 4],
			ibl_ids: [0; 4],
			ibl_params: [1.0, 4.0, 0.0, 0.0],
			ssao_data: [0; 4],
			fog_params: [[0.0; 4]; 4],
			point_shadow_view_proj: [[identity_mat; 6]; crate::shadow::MAX_SHADOW_CASTING_POINT_LIGHTS],
			point_shadow_ids: [[0; 6]; crate::shadow::MAX_SHADOW_CASTING_POINT_LIGHTS],
			point_shadow_light_indices: [u32::MAX; crate::shadow::MAX_SHADOW_CASTING_POINT_LIGHTS],
		}
	}
}

/// Packs fog settings into the four `SceneFrameData::fog_params` vectors (all zero when disabled).
pub fn fog_gpu_params(fog: &FogSettings, camera: &Camera) -> [[f32; 4]; 4] {
	if !fog.enabled || (fog.density <= 0.0 && !fog.volumetric) {
		return [[0.0; 4]; 4];
	}
	[
		[
			fog.density.max(0.0),
			fog.height_falloff.max(0.0),
			fog.base_height,
			fog.start_distance.max(0.0),
		],
		[
			fog.color[0].max(0.0),
			fog.color[1].max(0.0),
			fog.color[2].max(0.0),
			fog.max_opacity.clamp(0.0, 1.0),
		],
		[1.0, if fog.use_sky_color { 1.0 } else { 0.0 }, fog.sun_scattering.max(0.0), 0.0],
		[
			fog.volume_distance.min(camera.far).max(camera.near + 0.1),
			fog.anisotropy.clamp(-0.9, 0.9),
			fog.light_scattering.max(0.0),
			0.0,
		],
	]
}


pub struct SceneFrameBuffer {
	gpu_buffer: Option<Box<dyn rhi::Buffer>>,
	point_light_buffer: Option<Box<dyn rhi::Buffer>>,
	point_light_capacity: usize,
	spot_light_buffer: Option<Box<dyn rhi::Buffer>>,
	spot_light_capacity: usize,
	point_light_count: u32,
	spot_light_count: u32,
	point_lights_scratch: Vec<PointLightGpuData>,
	spot_lights_scratch: Vec<SpotLightGpuData>,
	primary_sun_dir: mochi_math::Vec3<f32>,
}

impl SceneFrameBuffer {
	pub fn new() -> Self {
		Self {
			gpu_buffer: None,
			point_light_buffer: None,
			point_light_capacity: 0,
			spot_light_buffer: None,
			spot_light_capacity: 0,
			point_light_count: 0,
			spot_light_count: 0,
			point_lights_scratch: Vec::with_capacity(64),
			spot_lights_scratch: Vec::with_capacity(32),
			primary_sun_dir: mochi_math::Vec3::new(0.5, -1.0, 0.3).normalize(),
		}
	}

	#[allow(clippy::too_many_arguments)]
	pub fn update(
		&mut self,
		alloc: &dyn rhi::Allocator,
		uploader: &dyn rhi::Uploader,
		scene: &Scene,
		camera_transform: &LocalTransform,
		camera: &Camera,
		aspect: f32,
		time: f32,
		delta_time: f32,
		cluster_grid_address: u64,
		point_light_index_list_address: u64,
		spot_light_index_list_address: u64,
		screen_width: u32,
		screen_height: u32,
		cascade_view_proj: [[[f32; 16]; 4]; MAX_DIRECTIONAL_LIGHTS],
		cascade_split_depths: [f32; 4],
		cascade_shadow_ids: [[u32; 4]; MAX_DIRECTIONAL_LIGHTS],
		spot_shadow_view_proj: [[f32; 16]; MAX_SHADOW_CASTING_SPOT_LIGHTS],
		spot_shadow_ids: [u32; MAX_SHADOW_CASTING_SPOT_LIGHTS],
		point_shadow_view_proj: [[[f32; 16]; 6]; crate::shadow::MAX_SHADOW_CASTING_POINT_LIGHTS],
		point_shadow_ids: [[u32; 6]; crate::shadow::MAX_SHADOW_CASTING_POINT_LIGHTS],
		jitter: (f32, f32),
		mip_bias: f32,
		prev_view_proj: Option<[f32; 16]>,
		prev_jitter: [f32; 2],
		ibl_ids: [u32; 4],
		ibl_params: [f32; 4],
		ssao_data: [u32; 4],
		fog_volume_id: u32,
		world_gi_address: u64,
	) -> ([f32; 16], [f32; 2]) {
		let view = camera.view_matrix(camera_transform);
		let mut proj = camera.projection_matrix(aspect);

		let jitter_ndc_x = if jitter.0 != 0.0 {
			2.0 * jitter.0 / screen_width as f32
		} else {
			0.0
		};
		let jitter_ndc_y = if jitter.1 != 0.0 {
			-2.0 * jitter.1 / screen_height as f32
		} else {
			0.0
		};

		if jitter_ndc_x != 0.0 || jitter_ndc_y != 0.0 {
			// Clip w is -z with a perspective camera and 1 with an orthographic one.
			if camera.is_orthographic() {
				proj.rows[0].w += jitter_ndc_x;
				proj.rows[1].w += jitter_ndc_y;
			} else {
				proj.rows[0].z -= jitter_ndc_x;
				proj.rows[1].z -= jitter_ndc_y;
			}
		}

		let view_proj = proj * view;
		let inv_view_proj = view_proj.inverse();

		let prev_vp = prev_view_proj.unwrap_or_else(|| view_proj.to_array());

		let jitter_data = [jitter_ndc_x, jitter_ndc_y, prev_jitter[0], prev_jitter[1]];

		let cam_pos = camera_transform.translation;

		// Query Directional Lights
		let mut dir_lights = [DirectionalLightGpuData::default(); MAX_DIRECTIONAL_LIGHTS];
		let mut dir_idx = 0;
		for (_e, (t, light)) in scene.world().query::<(&LocalTransform, &DirectionalLight)>().without::<&InactiveInHierarchy>().iter() {
			if dir_idx >= MAX_DIRECTIONAL_LIGHTS {
				break;
			}
			let dir = t.rotation * light.direction;
			if dir_idx == 0 {
				self.primary_sun_dir = dir;
			}
			dir_lights[dir_idx] = DirectionalLightGpuData {
				direction: [dir.x, dir.y, dir.z, if light.cast_shadows { 1.0 } else { 0.0 }],
				color: [light.color.x, light.color.y, light.color.z, light.intensity],
			};
			dir_idx += 1;
		}

		// Query Dynamic Point Lights (reusing scratch buffer to avoid per-frame allocations)
		self.point_lights_scratch.clear();
		let mut point_shadow_light_indices = [u32::MAX; crate::shadow::MAX_SHADOW_CASTING_POINT_LIGHTS];
		let mut pt_shadow_slot = 0usize;
		for (_e, (t, g, light)) in scene
			.world()
			.query::<(&LocalTransform, Option<&WorldTransform>, &PointLight)>().without::<&InactiveInHierarchy>()
			.iter()
		{
			let light_idx = self.point_lights_scratch.len() as u32;
			if light.cast_shadows
				&& pt_shadow_slot < crate::shadow::MAX_SHADOW_CASTING_POINT_LIGHTS
				&& point_shadow_ids[pt_shadow_slot][0] != 0
			{
				point_shadow_light_indices[pt_shadow_slot] = light_idx;
				pt_shadow_slot += 1;
			}
			let (pos, _) = light_pose(t, g);
			self.point_lights_scratch.push(PointLightGpuData {
				position: [pos.x, pos.y, pos.z, light.radius],
				color: [light.color.x, light.color.y, light.color.z, light.intensity],
			});
		}
		self.point_light_count = self.point_lights_scratch.len() as u32;

		if !self.point_lights_scratch.is_empty() {
			let required_cap = self.point_lights_scratch.len().max(64).next_power_of_two();
			if self.point_light_buffer.is_none() || self.point_light_capacity < self.point_lights_scratch.len() {
				let buf_size = (required_cap * std::mem::size_of::<PointLightGpuData>()) as u64;
				self.point_light_buffer = Some(
					BufferBuilder::new(buf_size)
						.usage(BufferUsage::StorageBuffer | BufferUsage::DeviceAddress)
						.create(AllocationCreate::Mapped)
						.location(AllocationLocation::Auto)
						.build(alloc),
				);
				self.point_light_capacity = required_cap;
			}

			if let Some(buf) = &mut self.point_light_buffer {
				let bytes = unsafe {
					std::slice::from_raw_parts(
						self.point_lights_scratch.as_ptr() as *const u8,
						self.point_lights_scratch.len() * std::mem::size_of::<PointLightGpuData>(),
					)
				};
				UploadBufferBuilder::new(buf.as_mut(), bytes)
					.time(TransferTime::Now)
					.upload(uploader);
			}
		}

		// Query Dynamic Spot Lights (reusing scratch buffer)
		self.spot_lights_scratch.clear();
		let mut shadow_slot = 0;
		for (_e, (t, g, light)) in scene
			.world()
			.query::<(&LocalTransform, Option<&WorldTransform>, &SpotLight)>().without::<&InactiveInHierarchy>()
			.iter()
		{
			let (pos, dir) = light_pose(t, g);
			let inner_cos = (light.inner_cone_angle_deg.to_radians() * 0.5).cos();
			let outer_cos = (light.outer_cone_angle_deg.to_radians() * 0.5).cos();

			let (cast_flag, shadow_desc_bits, shadow_vp) =
				if light.cast_shadows && shadow_slot < MAX_SHADOW_CASTING_SPOT_LIGHTS && spot_shadow_ids[shadow_slot] != 0 {
					let id = spot_shadow_ids[shadow_slot];
					let vp = spot_shadow_view_proj[shadow_slot];
					shadow_slot += 1;
					(1.0, f32::from_bits(id), vp)
				} else {
					(0.0, 0.0, mochi_math::Mat4x4::IDENTITY.to_array())
				};

			self.spot_lights_scratch.push(SpotLightGpuData {
				position_radius: [pos.x, pos.y, pos.z, light.radius],
				color_intensity: [light.color.x, light.color.y, light.color.z, light.intensity],
				direction_cos_inner: [dir.x, dir.y, dir.z, inner_cos],
				params: [outer_cos, cast_flag, shadow_desc_bits, 0.0],
				shadow_view_proj: shadow_vp,
			});
		}
		self.spot_light_count = self.spot_lights_scratch.len() as u32;

		if !self.spot_lights_scratch.is_empty() {
			let required_cap = self.spot_lights_scratch.len().max(32).next_power_of_two();
			if self.spot_light_buffer.is_none() || self.spot_light_capacity < self.spot_lights_scratch.len() {
				let buf_size = (required_cap * std::mem::size_of::<SpotLightGpuData>()) as u64;
				self.spot_light_buffer = Some(
					BufferBuilder::new(buf_size)
						.usage(BufferUsage::StorageBuffer | BufferUsage::DeviceAddress)
						.create(AllocationCreate::Mapped)
						.location(AllocationLocation::Auto)
						.build(alloc),
				);
				self.spot_light_capacity = required_cap;
			}

			if let Some(buf) = &mut self.spot_light_buffer {
				let bytes = unsafe {
					std::slice::from_raw_parts(
						self.spot_lights_scratch.as_ptr() as *const u8,
						self.spot_lights_scratch.len() * std::mem::size_of::<SpotLightGpuData>(),
					)
				};
				UploadBufferBuilder::new(buf.as_mut(), bytes)
					.time(TransferTime::Now)
					.upload(uploader);
			}
		}

		let point_lights_address = self.point_light_buffer.as_ref().map_or(0, |b| b.address());
		let spot_lights_address = self.spot_light_buffer.as_ref().map_or(0, |b| b.address());

		let amb = mochi_ecs::environment::<crate::AmbientLight>(scene.world()).0;
		let frame_data = SceneFrameData {
			view: view.to_array(),
			proj: proj.to_array(),
			view_proj: view_proj.to_array(),
			inv_view_proj: inv_view_proj.to_array(),
			camera_position: [cam_pos.x, cam_pos.y, cam_pos.z, time],
			ambient_color: [amb[0] * amb[3], amb[1] * amb[3], amb[2] * amb[3], delta_time],
			cluster_grid_address,
			point_light_index_list_address,
			spot_light_index_list_address,
			point_lights_address,
			spot_lights_address,
			cluster_screen_size: [screen_width as f32, screen_height as f32],
			z_near: camera.near,
			z_far: camera.far,
			cluster_dims: [CLUSTER_DIM_X, CLUSTER_DIM_Y, CLUSTER_DIM_Z, MAX_POINT_LIGHTS_PER_CLUSTER],
			dir_light_count: dir_idx as u32,
			point_light_count: self.point_light_count,
			spot_light_count: self.spot_light_count,
			mip_bias,
			fog_volume_id,
			world_gi_address,
			_pad1: 0,
			dir_lights,
			cascade_view_proj,
			cascade_split_depths,
			cascade_shadow_ids,
			prev_view_proj: prev_vp,
			jitter: jitter_data,
			ibl_ids,
			ibl_params,
			ssao_data,
			fog_params: fog_gpu_params(&mochi_ecs::environment::<crate::FogSettings>(scene.world()), camera),
			point_shadow_view_proj,
			point_shadow_ids,
			point_shadow_light_indices,
		};

		let buffer_size = std::mem::size_of::<SceneFrameData>() as u64;

		if self.gpu_buffer.is_none() {
			let buffer = BufferBuilder::new(buffer_size)
				.usage(BufferUsage::StorageBuffer | BufferUsage::UniformBuffer | BufferUsage::DeviceAddress)
				.create(AllocationCreate::Mapped)
				.location(AllocationLocation::Auto)
				.build(alloc);
			self.gpu_buffer = Some(buffer);
		}

		if let Some(buffer) = &mut self.gpu_buffer {
			let bytes = unsafe { std::slice::from_raw_parts(&frame_data as *const SceneFrameData as *const u8, buffer_size as usize) };
			UploadBufferBuilder::new(buffer.as_mut(), bytes)
				.time(TransferTime::Now)
				.upload(uploader);
		}

		(view_proj.to_array(), [jitter_ndc_x, jitter_ndc_y])
	}

	pub fn address(&self) -> u64 {
		self.gpu_buffer.as_ref().map_or(0, |b| b.address())
	}

	pub fn point_light_count(&self) -> u32 {
		self.point_light_count
	}

	pub fn spot_light_count(&self) -> u32 {
		self.spot_light_count
	}

	pub fn primary_sun_direction(&self) -> mochi_math::Vec3<f32> {
		self.primary_sun_dir
	}
}

impl Default for SceneFrameBuffer {
	fn default() -> Self {
		Self::new()
	}
}


/// World-space position and forward (-Z) of a light, following its parent hierarchy.
pub(crate) fn light_pose(
	local: &LocalTransform,
	global: Option<&WorldTransform>,
) -> (mochi_math::Vec3<f32>, mochi_math::Vec3<f32>) {
	match global {
		Some(g) => {
			let r = &g.0.rows;
			(g.translation(), mochi_math::Vec3::new(-r[0].z, -r[1].z, -r[2].z).normalize())
		}
		None => (local.translation, local.rotation * mochi_math::Vec3::new(0.0, 0.0, -1.0)),
	}
}
