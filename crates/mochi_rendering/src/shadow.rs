// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::sync::Arc;
use mochi_math::{Mat4x4, Vec3, Vec4};

use crate::frame::MAX_DIRECTIONAL_LIGHTS;
use crate::queue::{DrawBatch, RenderQueue};
use crate::FrameAddresses;
use mochi_material::{PassKind, SHADOW_BIAS};
use mochi_rhi::{
	self as rhi, DepthAttachmentBuilder, Format, Image2Builder, ImageUsage, LoadOp, PipelineGraphics, PipelineGraphicsBuilder,
	PipelineLayout, PipelineLayoutBuilder, PushConstantSlot, RenderTargetBuilder,
	ShaderStage, StoreOp, View2Builder, VT,
};
use crate::Camera;
use mochi_ecs::LocalTransform;


pub const SHADOW_MAP_SIZE: u32 = 2048;
pub const SPOT_SHADOW_MAP_SIZE: u32 = 1024;
pub const POINT_SHADOW_MAP_SIZE: u32 = 512;
pub const CASCADE_COUNT: usize = 4;
pub const CASCADE_SPLITS: [f32; CASCADE_COUNT] = [2.5, 8.0, 24.0, 80.0];
pub const MAX_SHADOW_CASTING_SPOT_LIGHTS: usize = 4;
pub const MAX_SHADOW_CASTING_POINT_LIGHTS: usize = 4;

const POINT_SHADOW_FACE_AXES: [([f32; 3], [f32; 3]); 6] = [
	([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),   // +X
	([-1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),  // -X
	([0.0, 1.0, 0.0], [0.0, 0.0, -1.0]),  // +Y
	([0.0, -1.0, 0.0], [0.0, 0.0, 1.0]),  // -Y
	([0.0, 0.0, 1.0], [0.0, 1.0, 0.0]),   // +Z
	([0.0, 0.0, -1.0], [0.0, 1.0, 0.0]),  // -Z
];

pub fn compute_point_shadow_face_vps(pos: Vec3<f32>, radius: f32) -> [[f32; 16]; 6] {
	let near_z = 0.05_f32;
	let far_z = radius.max(near_z + 0.1);
	let proj = Mat4x4::perspective(90.0, 1.0, near_z, far_z);
	let mut out = [Mat4x4::IDENTITY.to_array(); 6];
	for (i, (dir, up)) in POINT_SHADOW_FACE_AXES.iter().enumerate() {
		let dir_v = Vec3::new(dir[0], dir[1], dir[2]);
		let up_v = Vec3::new(up[0], up[1], up[2]);
		let view = Mat4x4::look_at(pos, pos + dir_v, up_v);
		out[i] = (proj * view).to_array();
	}
	out
}

use crate::shaders::SHADOW_VERT;

#[repr(C, align(16))]
#[derive(Copy, Clone, Debug)]
pub struct ShadowPushConstants {
	pub view_proj: [f32; 16],
	pub vertex_addr: u64,
	pub instance_addr: u64,
	pub position_addr: u64,
}

unsafe impl rhi::NoUninit for ShadowPushConstants {}

/// Draws `batches` depth-only with `pipeline`, and what a vertex shader moves with the pipeline of its material.
pub(crate) fn record_depth<'a>(
	pass: &mut dyn rhi::RecordGraphics,
	queue: &'a RenderQueue,
	batches: impl Iterator<Item = &'a DrawBatch>,
	kind: PassKind,
	pipeline: &dyn PipelineGraphics,
	frame: FrameAddresses,
	(view_proj, view_addr): ([f32; 16], u64),
) {
	let mut fast_bound = false;
	for batch in batches {
		let packet = queue.batch_packet(batch);
		if let Some(own) = packet.material.template().pipeline(kind) {
			pass.bind_pipeline(own.as_ref());
			fast_bound = false;
			let pc = queue.object_constants(batch, frame, view_addr);
			pass.push_constant(ShaderStage::Vertex | ShaderStage::Pixel, 0, &pc);
			packet.record_draw(pass, batch.count);
			continue;
		}
		if !fast_bound {
			pass.bind_pipeline(pipeline);
			fast_bound = true;
		}
		let pc = ShadowPushConstants {
			view_proj,
			vertex_addr: packet.vertex_buffer_addr,
			instance_addr: queue.batch_instance_address(batch),
			position_addr: packet.mesh.position_address(),
		};
		pass.push_constant(rhi::ShaderStage::Vertex, 0, &pc);
		packet.record_draw(pass, batch.count);
	}
}

pub struct CascadeData {
	pub image: Box<dyn rhi::Image2>,
	pub view: Box<dyn rhi::View2>,
	pub render_target: Box<dyn rhi::RenderTarget>,
	pub descriptor_id: u32,
	pub view_proj: [f32; 16],
}

pub struct CascadeSet {
	pub cascades: [CascadeData; CASCADE_COUNT],
}

pub struct SpotShadowData {
	pub image: Box<dyn rhi::Image2>,
	pub view: Box<dyn rhi::View2>,
	pub render_target: Box<dyn rhi::RenderTarget>,
	pub descriptor_id: u32,
	pub view_proj: [f32; 16],
	/// `RenderQueue::view_signature` of the casters last drawn into this map; equal means the map is still valid.
	pub drawn_signature: std::cell::Cell<Option<u64>>,
}

impl SpotShadowData {
	/// Returns false when the map already holds this view's casters (static lights and geometry).
	pub fn needs_redraw(&self, signature: Option<u64>) -> bool {
		let stale = signature.is_none() || self.drawn_signature.get() != signature;
		self.drawn_signature.set(signature);
		stale
	}
}

pub struct PointShadowSet {
	pub faces: [SpotShadowData; 6],
}

pub struct ShadowManager {
	/// Shared by all frames in flight: the depth attachment barrier waits for the previous frame's shadow reads.
	pub cascade_sets: [Option<CascadeSet>; MAX_DIRECTIONAL_LIGHTS],
	pub spot_shadow_sets: [Option<SpotShadowData>; MAX_SHADOW_CASTING_SPOT_LIGHTS],
	pub active_spot_count: usize,
	pub point_shadow_sets: [Option<PointShadowSet>; MAX_SHADOW_CASTING_POINT_LIGHTS],
	pub active_point_count: usize,
	pub pipeline: Arc<dyn PipelineGraphics>,
	pub layout: Arc<dyn PipelineLayout>,
	pub split_depths: [f32; CASCADE_COUNT],
}

impl ShadowManager {
	/// In draw order: cascades of each light, then spot lights.
	pub fn shadow_view_projs(&self) -> Vec<[f32; 16]> {
		let mut out = Vec::new();
		for set in self.cascade_sets.iter().flatten() {
			out.extend(set.cascades.iter().take(CASCADE_COUNT).map(|c| c.view_proj));
		}
		for spot in self.spot_shadow_sets.iter().take(self.active_spot_count).flatten() {
			out.push(spot.view_proj);
		}
		for pt in self.point_shadow_sets.iter().take(self.active_point_count).flatten() {
			out.extend(pt.faces.iter().map(|f| f.view_proj));
		}
		out
	}

	pub fn new(pipemng: &dyn rhi::PipelineManager, alloc: &dyn rhi::Allocator) -> Result<Self, String> {
		let _ = alloc;
		let shadow_vert = SHADOW_VERT.build(pipemng)
			.map_err(|e| format!("Failed to create shadow shader: {e}"))?;

		let layout = PipelineLayoutBuilder::new(vec![PushConstantSlot {
			stage: ShaderStage::Vertex,
			types: vec![VT::new(std::mem::size_of::<ShadowPushConstants>() as u64, 4, Format::Undefined, 1)],
		}])
		.build(pipemng)
		.map_err(|e| format!("Failed to create shadow pipeline layout: {e}"))?;

		let pipeline = PipelineGraphicsBuilder::new(layout.as_ref(), vec![shadow_vert.as_ref()])
			.cull_mode(rhi::CullMode::Back)
			.depth(
				rhi::DepthStateBuilder::new(Format::Depth32f, true)
					.depth_clamp(true)
					.bias(SHADOW_BIAS)
					.build(),
			)
			.build(pipemng)
			.map_err(|e| format!("Failed to create shadow pipeline: {e}"))?;

		Ok(Self {
			cascade_sets: [None, None, None, None],
			spot_shadow_sets: [None, None, None, None],
			active_spot_count: 0,
			point_shadow_sets: [None, None, None, None],
			active_point_count: 0,
			pipeline,
			layout,
			split_depths: CASCADE_SPLITS,
		})
	}

	pub fn ensure_cascade_set(
		&mut self,
		device: &dyn rhi::Device,
		alloc: &dyn rhi::Allocator,
		light_idx: usize,
	) -> Result<(), String> {
		if light_idx >= MAX_DIRECTIONAL_LIGHTS {
			return Err(format!("Light index {light_idx} exceeds MAX_DIRECTIONAL_LIGHTS"));
		}

		if self.cascade_sets[light_idx].is_some() {
			return Ok(());
		}

		let mut cascade_list = Vec::with_capacity(CASCADE_COUNT);

		for _i in 0..CASCADE_COUNT {
			let image = Image2Builder::new(SHADOW_MAP_SIZE, SHADOW_MAP_SIZE, Format::Depth32f)
				.usage(ImageUsage::DepthStencilAttachment | ImageUsage::Sampled)
				.build(alloc);

			let view = View2Builder::new(image.as_ref(), Format::Depth32f).build(alloc);

			let render_target = RenderTargetBuilder::new(SHADOW_MAP_SIZE, SHADOW_MAP_SIZE)
				.depth(
					DepthAttachmentBuilder::new(image.as_ref(), view.as_ref(), Format::Depth32f)
						.load_op(LoadOp::Clear)
						.store_op(StoreOp::Store)
						.build(),
				)
				.build(device);

			let descriptor_id = device.write_texture_descriptor(view.as_ref());

			cascade_list.push(CascadeData {
				image,
				view,
				render_target,
				descriptor_id,
				view_proj: Mat4x4::IDENTITY.to_array(),
			});
		}

		let cascades: [CascadeData; CASCADE_COUNT] = cascade_list.try_into().map_err(|_| "Failed to collect 4 cascades".to_string())?;

		self.cascade_sets[light_idx] = Some(CascadeSet { cascades });
		Ok(())
	}

	pub fn update_cascades(
		&mut self,
		light_idx: usize,
		camera: &Camera,
		camera_transform: &LocalTransform,
		aspect: f32,
		sun_dir: Vec3<f32>,
	) {
		if light_idx >= MAX_DIRECTIONAL_LIGHTS {
			return;
		}

		let set = match &mut self.cascade_sets[light_idx] {
			Some(s) => s,
			None => return,
		};

		let dir = if sun_dir.dot(&sun_dir) < 1e-4 {
			Vec3::new(0.5, -1.0, 0.3).normalize()
		} else {
			sun_dir.normalize()
		};

		let up = if dir.y.abs() > 0.99 {
			Vec3::new(0.0, 0.0, 1.0)
		} else {
			Vec3::new(0.0, 1.0, 0.0)
		};

		let fov_rad = camera.fov_deg.to_radians();
		let tan_half_fov = (fov_rad * 0.5).tan();

		let cam_pos = camera_transform.translation;
		let cam_rot = camera_transform.rotation;
		let cam_forward = cam_rot * Vec3::new(0.0, 0.0, -1.0);

		for c in 0..CASCADE_COUNT {
			let z_near = if c == 0 { camera.near } else { CASCADE_SPLITS[c - 1] };
			let z_far = CASCADE_SPLITS[c].min(camera.far);

			// Frustum slice dimensions at near and far split depths
			let near_h = z_near * tan_half_fov;
			let near_w = near_h * aspect;
			let r_near_sq = near_w * near_w + near_h * near_h;

			let far_h = z_far * tan_half_fov;
			let far_w = far_h * aspect;
			let r_far_sq = far_w * far_w + far_h * far_h;

			// Optimal circumscribed sphere center along view axis:
			// d = (z_far + z_near)/2 + (r_far^2 - r_near^2) / (2 * (z_far - z_near))
			let d = 0.5 * (z_far + z_near) + (r_far_sq - r_near_sq) / (2.0 * (z_far - z_near));
			let radius = (r_far_sq + (z_far - d) * (z_far - d)).sqrt() * 1.02;

			// Circumcenter in world space
			let center = cam_pos + cam_forward * d;

			const FAR_OFFSET: f32 = 100.0;
			let eye = center - dir * (radius + FAR_OFFSET);
			let light_view = Mat4x4::look_at(eye, center, up);

			let near_z = 0.0;
			let far_z = 2.0 * radius + FAR_OFFSET + 50.0;
			let mut light_proj = Mat4x4::orthographic(-radius, radius, -radius, radius, near_z, far_z);

			// Michal Valient / Stable CSM Stabilization:
			let shadow_matrix = light_proj * light_view;
			let shadow_origin = shadow_matrix * Vec4::new_with(0.0, 0.0, 0.0, 1.0);

			let half_size = SHADOW_MAP_SIZE as f32 * 0.5;
			let texel_origin_x = shadow_origin.x * half_size;
			let texel_origin_y = shadow_origin.y * half_size;

			let round_offset_x = (texel_origin_x.round() - texel_origin_x) * (2.0 / SHADOW_MAP_SIZE as f32);
			let round_offset_y = (texel_origin_y.round() - texel_origin_y) * (2.0 / SHADOW_MAP_SIZE as f32);

			light_proj.rows[0].w += round_offset_x;
			light_proj.rows[1].w += round_offset_y;

			let view_proj = light_proj * light_view;
			set.cascades[c].view_proj = view_proj.to_array();
		}
	}

	pub fn cascade_view_proj(&self, light_idx: usize) -> [[f32; 16]; CASCADE_COUNT] {
		if light_idx < MAX_DIRECTIONAL_LIGHTS
			&& let Some(set) = &self.cascade_sets[light_idx]
		{
			return [
				set.cascades[0].view_proj,
				set.cascades[1].view_proj,
				set.cascades[2].view_proj,
				set.cascades[3].view_proj,
			];
		}
		[Mat4x4::IDENTITY.to_array(); CASCADE_COUNT]
	}

	pub fn cascade_split_depths(&self) -> [f32; CASCADE_COUNT] {
		self.split_depths
	}

	pub fn cascade_shadow_ids(&self, light_idx: usize) -> [u32; CASCADE_COUNT] {
		if light_idx < MAX_DIRECTIONAL_LIGHTS
			&& let Some(set) = &self.cascade_sets[light_idx]
		{
			return [
				set.cascades[0].descriptor_id,
				set.cascades[1].descriptor_id,
				set.cascades[2].descriptor_id,
				set.cascades[3].descriptor_id,
			];
		}
		[0; CASCADE_COUNT]
	}

	pub fn ensure_spot_shadow_set(
		&mut self,
		device: &dyn rhi::Device,
		alloc: &dyn rhi::Allocator,
		slot: usize,
	) -> Result<(), String> {
		if slot >= MAX_SHADOW_CASTING_SPOT_LIGHTS {
			return Err(format!("Spot shadow slot {slot} exceeds MAX_SHADOW_CASTING_SPOT_LIGHTS"));
		}

		if self.spot_shadow_sets[slot].is_some() {
			return Ok(());
		}

		let image = Image2Builder::new(SPOT_SHADOW_MAP_SIZE, SPOT_SHADOW_MAP_SIZE, Format::Depth32f)
			.usage(ImageUsage::DepthStencilAttachment | ImageUsage::Sampled)
			.build(alloc);

		let view = View2Builder::new(image.as_ref(), Format::Depth32f).build(alloc);

		let render_target = RenderTargetBuilder::new(SPOT_SHADOW_MAP_SIZE, SPOT_SHADOW_MAP_SIZE)
			.depth(
				DepthAttachmentBuilder::new(image.as_ref(), view.as_ref(), Format::Depth32f)
					.load_op(LoadOp::Clear)
					.store_op(StoreOp::Store)
					.build(),
			)
			.build(device);

		let descriptor_id = device.write_texture_descriptor(view.as_ref());

		self.spot_shadow_sets[slot] = Some(SpotShadowData {
			image,
			view,
			render_target,
			descriptor_id,
			view_proj: Mat4x4::IDENTITY.to_array(),
			drawn_signature: std::cell::Cell::new(None),
		});

		Ok(())
	}

	pub fn update_spot_shadow(
		&mut self,
		slot: usize,
		pos: Vec3<f32>,
		dir: Vec3<f32>,
		outer_cone_angle_deg: f32,
		radius: f32,
	) {
		if slot >= MAX_SHADOW_CASTING_SPOT_LIGHTS {
			return;
		}

		let spot = match &mut self.spot_shadow_sets[slot] {
			Some(s) => s,
			None => return,
		};

		let dir_norm = if dir.dot(&dir) < 1e-4 {
			Vec3::new(0.0, 0.0, -1.0)
		} else {
			dir.normalize()
		};

		let up = if dir_norm.y.abs() > 0.99 {
			Vec3::new(0.0, 0.0, 1.0)
		} else {
			Vec3::new(0.0, 1.0, 0.0)
		};

		let light_view = Mat4x4::look_at(pos, pos + dir_norm, up);
		let near_z = 0.05_f32;
		let far_z = radius.max(near_z + 0.1);
		let fov = outer_cone_angle_deg.clamp(1.0, 170.0);
		let light_proj = Mat4x4::perspective(fov, 1.0, near_z, far_z);

		let view_proj = light_proj * light_view;
		spot.view_proj = view_proj.to_array();
	}

	pub fn spot_shadow_view_proj(&self, slot: usize) -> [f32; 16] {
		if slot < MAX_SHADOW_CASTING_SPOT_LIGHTS
			&& let Some(spot) = &self.spot_shadow_sets[slot]
		{
			return spot.view_proj;
		}
		Mat4x4::IDENTITY.to_array()
	}

	pub fn spot_shadow_id(&self, slot: usize) -> u32 {
		if slot < MAX_SHADOW_CASTING_SPOT_LIGHTS
			&& let Some(spot) = &self.spot_shadow_sets[slot]
		{
			return spot.descriptor_id;
		}
		0
	}

	pub fn ensure_point_shadow_set(
		&mut self,
		device: &dyn rhi::Device,
		alloc: &dyn rhi::Allocator,
		slot: usize,
	) -> Result<(), String> {
		if slot >= MAX_SHADOW_CASTING_POINT_LIGHTS {
			return Err(format!("Point shadow slot {slot} exceeds MAX_SHADOW_CASTING_POINT_LIGHTS"));
		}

		if self.point_shadow_sets[slot].is_some() {
			return Ok(());
		}

		let make_face = || {
			let image = Image2Builder::new(POINT_SHADOW_MAP_SIZE, POINT_SHADOW_MAP_SIZE, Format::Depth32f)
				.usage(ImageUsage::DepthStencilAttachment | ImageUsage::Sampled)
				.build(alloc);
			let view = View2Builder::new(image.as_ref(), Format::Depth32f).build(alloc);
			let render_target = RenderTargetBuilder::new(POINT_SHADOW_MAP_SIZE, POINT_SHADOW_MAP_SIZE)
				.depth(
					DepthAttachmentBuilder::new(image.as_ref(), view.as_ref(), Format::Depth32f)
						.load_op(LoadOp::Clear)
						.store_op(StoreOp::Store)
						.build(),
				)
				.build(device);
			let descriptor_id = device.write_texture_descriptor(view.as_ref());
			SpotShadowData {
				image,
				view,
				render_target,
				descriptor_id,
				view_proj: Mat4x4::IDENTITY.to_array(),
				drawn_signature: std::cell::Cell::new(None),
			}
		};

		self.point_shadow_sets[slot] = Some(PointShadowSet {
			faces: std::array::from_fn(|_| make_face()),
		});
		Ok(())
	}

	pub fn update_point_shadow(&mut self, slot: usize, pos: Vec3<f32>, radius: f32) {
		if slot >= MAX_SHADOW_CASTING_POINT_LIGHTS {
			return;
		}
		let Some(pt) = &mut self.point_shadow_sets[slot] else {
			return;
		};
		let vps = compute_point_shadow_face_vps(pos, radius);
		for (face, vp) in pt.faces.iter_mut().zip(vps) {
			face.view_proj = vp;
		}
	}

	pub fn point_shadow_view_projs(&self, slot: usize) -> [[f32; 16]; 6] {
		if slot < MAX_SHADOW_CASTING_POINT_LIGHTS
			&& let Some(pt) = &self.point_shadow_sets[slot]
		{
			return std::array::from_fn(|i| pt.faces[i].view_proj);
		}
		[Mat4x4::IDENTITY.to_array(); 6]
	}

	pub fn point_shadow_ids(&self, slot: usize) -> [u32; 6] {
		if slot < MAX_SHADOW_CASTING_POINT_LIGHTS
			&& let Some(pt) = &self.point_shadow_sets[slot]
		{
			return std::array::from_fn(|i| pt.faces[i].descriptor_id);
		}
		[0; 6]
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	use mochi_math::Vec4;

	#[test]
	fn test_shadow_projection_stability() {
		let dir = Vec3::new(0.5_f32, -1.0, 0.3).normalize();
		let up = Vec3::new(0.0, 1.0, 0.0);
		let radius = 6.0_f32;
		let shadow_map_size = 2048.0_f32;

		const FAR_OFFSET: f32 = 100.0;
		let near_z = 0.0;
		let far_z = 2.0 * radius + FAR_OFFSET + 50.0;

		let valient_vp = |center: Vec3<f32>| -> Mat4x4<f32> {
			let eye = center - dir * (radius + FAR_OFFSET);
			let light_view = Mat4x4::look_at(eye, center, up);
			let mut light_proj = Mat4x4::orthographic(-radius, radius, -radius, radius, near_z, far_z);

			let shadow_matrix = light_proj * light_view;
			let shadow_origin = shadow_matrix * Vec4::new_with(0.0, 0.0, 0.0, 1.0);

			let half_size = shadow_map_size * 0.5;
			let texel_origin_x = shadow_origin.x * half_size;
			let texel_origin_y = shadow_origin.y * half_size;

			let round_offset_x = (texel_origin_x.round() - texel_origin_x) * (2.0 / shadow_map_size);
			let round_offset_y = (texel_origin_y.round() - texel_origin_y) * (2.0 / shadow_map_size);

			light_proj.rows[0].w += round_offset_x;
			light_proj.rows[1].w += round_offset_y;

			light_proj * light_view
		};

		let p_world = Vec4::new_with(0.0, 0.0, 0.0, 1.0);
		let base_center = Vec3::new(0.0, 0.4, 1.0);

		// Verify that in all directions (+/- X, +/- Y, +/- Z), sub-texel phase error is strictly 0
		for step in -10..=10 {
			let center = base_center + Vec3::new(step as f32 * 0.03, step as f32 * -0.02, step as f32 * 0.05);
			let vp = valient_vp(center);
			let clip = vp * p_world;
			let uv = (clip.x * 0.5 + 0.5, 0.5 - clip.y * 0.5);
			let tex = (uv.0 * shadow_map_size, uv.1 * shadow_map_size);
			let frac_x = (tex.0 - tex.0.round()).abs();
			let frac_y = (tex.1 - tex.1.round()).abs();
			assert!(frac_x < 1e-4, "Subtexel phase error on X for step {}: {}", step, frac_x);
			assert!(frac_y < 1e-4, "Subtexel phase error on Y for step {}: {}", step, frac_y);
		}
	}

	#[test]
	fn test_spot_shadow_projection_bounds() {
		let pos = Vec3::new(0.0_f32, 5.0, 0.0);
		let dir = Vec3::new(0.0_f32, -1.0, 0.0); // shines straight down
		let up = Vec3::new(0.0_f32, 0.0, 1.0);
		let outer_cone_deg = 60.0_f32;
		let radius = 10.0_f32;
		let near_z = 0.05_f32;

		let view = Mat4x4::look_at(pos, pos + dir, up);
		let proj = Mat4x4::perspective(outer_cone_deg, 1.0, near_z, radius);
		let vp = proj * view;

		// Center point at near_z: (0, 5 - 0.05, 0) -> clip z/w should be near 0
		let p_near = Vec4::new_with(0.0, 5.0 - near_z, 0.0, 1.0);
		let clip_near = vp * p_near;
		let z_near_ndc = clip_near.z / clip_near.w;
		assert!((z_near_ndc - 0.0).abs() < 1e-3, "Near depth should be ~0.0, got {z_near_ndc}");

		// Center point at far_z (radius): (0, 5 - 10, 0) -> clip z/w should be near 1.0
		let p_far = Vec4::new_with(0.0, 5.0 - radius, 0.0, 1.0);
		let clip_far = vp * p_far;
		let z_far_ndc = clip_far.z / clip_far.w;
		assert!((z_far_ndc - 1.0).abs() < 1e-3, "Far depth should be ~1.0, got {z_far_ndc}");

		// Center point in middle: UV should be center (0.5, 0.5)
		let p_mid = Vec4::new_with(0.0, 2.0, 0.0, 1.0);
		let clip_mid = vp * p_mid;
		let uv_x = (clip_mid.x / clip_mid.w) * 0.5 + 0.5;
		let uv_y = 0.5 - (clip_mid.y / clip_mid.w) * 0.5;
		assert!((uv_x - 0.5).abs() < 1e-4, "Center point UV X should be 0.5, got {uv_x}");
		assert!((uv_y - 0.5).abs() < 1e-4, "Center point UV Y should be 0.5, got {uv_y}");

		// Point behind light: w should be negative or <= 0
		let p_behind = Vec4::new_with(0.0, 10.0, 0.0, 1.0);
		let clip_behind = vp * p_behind;
		assert!(clip_behind.w < 0.0, "Point behind light must have w < 0, got {}", clip_behind.w);
	}

	#[test]
	fn test_point_shadow_six_faces_projection() {
		let light_pos = Vec3::new(1.0_f32, 2.0, -3.0);
		let radius = 12.0_f32;
		let vps = compute_point_shadow_face_vps(light_pos, radius);

		let offsets = [
			Vec3::new(3.0, 0.0, 0.0),  // +X
			Vec3::new(-3.0, 0.0, 0.0), // -X
			Vec3::new(0.0, 3.0, 0.0),  // +Y
			Vec3::new(0.0, -3.0, 0.0), // -Y
			Vec3::new(0.0, 0.0, 3.0),  // +Z
			Vec3::new(0.0, 0.0, -3.0), // -Z
		];

		for (face_idx, offset) in offsets.iter().enumerate() {
			let p = light_pos + *offset;
			let vp = Mat4x4::from_array(vps[face_idx]);
			let clip = vp * Vec4::new_with(p.x, p.y, p.z, 1.0);
			assert!(clip.w > 0.0, "face {face_idx} w should be positive, got {}", clip.w);
			let ndc_x = clip.x / clip.w;
			let ndc_y = clip.y / clip.w;
			let ndc_z = clip.z / clip.w;
			assert!(ndc_x.abs() < 1e-4, "face {face_idx} ndc_x={ndc_x}");
			assert!(ndc_y.abs() < 1e-4, "face {face_idx} ndc_y={ndc_y}");
			assert!(ndc_z > 0.0 && ndc_z < 1.0, "face {face_idx} ndc_z={ndc_z}");
		}
	}
}
