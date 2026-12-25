// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::collections::HashMap;
use std::sync::Arc;
use mochi_material::{BlendMode, MaterialInstance, MaterialStorage, PassKind};
use mochi_rhi::{self as rhi, AllocationCreate, AllocationLocation, BufferBuilder, BufferUsage, TransferTime, UploadBufferBuilder};
use crate::system::FRAME_SLOTS;
use crate::{FrameAddresses, Mesh, MeshRenderer, ObjectPushConstants};
use mochi_ecs::{Entity, InactiveInHierarchy, WorldTransform, Scene, LocalTransform};
use mochi_animation::Skeleton;
pub use mochi_math::Frustum;
use mochi_math::Vec3;


pub struct RenderPacket {
	pub entity: Entity,
	pub sort_key: u64,
	pub model_matrix: [f32; 16],
	pub vertex_buffer_addr: u64,
	pub index_buffer_addr: u64,
	pub joint_buffer_addr: u64,
	pub index_count: u32,
	pub vertex_count: u32,
	pub material_id: u32,
	pub material: Arc<MaterialInstance>,
	pub mesh: Arc<Mesh>,
	pub is_indexed: bool,
	pub alpha_masked: bool,
}

/// Forward draw order: prepassed opaque first, then alpha-masked (depth-writing), then blended back-to-front.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum DrawClass {
	Opaque,
	Masked,
	Transparent,
}

impl RenderPacket {
	pub fn is_transparent(&self) -> bool {
		matches!(self.material.blend_mode(), BlendMode::Transparent | BlendMode::Additive)
	}

	/// Whether the depth and shadow passes have to draw it with the vertex shader of its material.
	pub fn draws_own_depth(&self) -> bool {
		self.material.template().draws_own_depth()
	}

	/// Whether one draw can hold both packets, in a pass that uses materials only for the vertex shader or always.
	fn batches_with(&self, other: &Self, material_sensitive: bool) -> bool {
		let by_material = material_sensitive || self.draws_own_depth() || other.draws_own_depth();
		Arc::ptr_eq(&self.mesh, &other.mesh) && (!by_material || self.material_id == other.material_id)
	}

	/// Draws with `first_instance = 0`: D3D12's `SV_InstanceID` ignores the base instance, so the batch offset
	/// is baked into the instance address instead (see [`RenderQueue::batch_instance_address`]).
	pub fn record_draw(&self, pass: &mut dyn rhi::RecordGraphics, instance_count: u32) {
		if self.is_indexed
			&& self.index_count > 0
			&& let Some(index_buf) = self.mesh.index_buffer()
		{
			pass.bind_index_buffer(index_buf, 0, rhi::IndexType::Uint32);
			pass.draw_indexed(self.index_count, instance_count, 0, 0, 0);
		} else {
			pass.draw(self.vertex_count, instance_count, 0, 0);
		}
	}
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct DrawBatch {
	pub packet: u32,
	pub first_instance: u32,
	pub count: u32,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct DrawStats {
	pub draw_calls: u32,
	pub instances: u32,
}

#[repr(C)]
#[derive(Copy, Clone, Debug)]
pub struct GpuInstance {
	pub model: [f32; 16],
	pub joint_addr: u64,
	pub _pad: u64,
}

#[derive(Default)]
struct InstanceBuffer {
	buffer: Option<Box<dyn rhi::Buffer>>,
	capacity: usize,
}

pub struct RenderQueue {
	pub packets: Vec<RenderPacket>,
	pub batches: Vec<DrawBatch>,
	instance_buffers: [InstanceBuffer; FRAME_SLOTS],
	instance_scratch: Vec<GpuInstance>,
	instance_address: u64,
	views: Vec<Vec<DrawBatch>>,
	view_count: usize,
	view_instances: Vec<GpuInstance>,
	view_matrices: Vec<[f32; 16]>,
	moved: Vec<DrawBatch>,
	/// Two for each moved packet: as it is, and as it was in the last frame.
	moved_instances: Vec<GpuInstance>,
	last_matrices: HashMap<Entity, [f32; 16]>,
}

impl RenderQueue {
	pub fn new() -> Self {
		Self {
			packets: Vec::with_capacity(128),
			batches: Vec::with_capacity(128),
			instance_buffers: Default::default(),
			instance_scratch: Vec::with_capacity(128),
			instance_address: 0,
			views: Vec::new(),
			view_count: 0,
			view_instances: Vec::new(),
			view_matrices: Vec::new(),
			moved: Vec::new(),
			moved_instances: Vec::new(),
			last_matrices: HashMap::new(),
		}
	}

	pub fn clear(&mut self) {
		self.packets.clear();
		self.batches.clear();
		self.view_count = 0;
		self.view_instances.clear();
		self.view_matrices.clear();
		self.moved.clear();
		self.moved_instances.clear();
	}

	pub fn instance_address(&self) -> u64 {
		self.instance_address
	}

	pub fn batch_instance_address(&self, batch: &DrawBatch) -> u64 {
		self.instance_address + batch.first_instance as u64 * std::mem::size_of::<GpuInstance>() as u64
	}

	/// Where the matrix of `view` is, for the vertex shaders of materials. Valid after `upload_instances`.
	pub fn view_address(&self, view: usize) -> u64 {
		self.instance_address + ((self.packets.len() + self.view_instances.len() + view) * std::mem::size_of::<GpuInstance>()) as u64
	}

	/// The push constants of `batch` for the shaders of its material, drawing into the view at `view_addr`.
	pub fn object_constants(&self, batch: &DrawBatch, frame: FrameAddresses, view_addr: u64) -> ObjectPushConstants {
		let packet = self.batch_packet(batch);
		ObjectPushConstants {
			scene_addr: frame.scene,
			vertex_addr: packet.vertex_buffer_addr,
			material_addr: frame.materials,
			instance_addr: self.batch_instance_address(batch),
			material_id: packet.material_id,
			flags: 0,
			view_addr,
		}
	}

	pub fn stats(&self) -> DrawStats {
		DrawStats {
			draw_calls: self.batches.len() as u32,
			instances: self.packets.len() as u32,
		}
	}

	pub fn batch_packet(&self, batch: &DrawBatch) -> &RenderPacket {
		&self.packets[batch.packet as usize]
	}

	pub fn view_stats(&self) -> DrawStats {
		let views = &self.views[..self.view_count];
		DrawStats {
			draw_calls: views.iter().map(|v| v.len() as u32).sum(),
			instances: views.iter().flatten().map(|b| b.count).sum(),
		}
	}

	pub fn view_batches(&self, view: usize) -> &[DrawBatch] {
		if view < self.view_count { &self.views[view] } else { &[] }
	}

	/// Must run before `upload_instances`. The near plane is ignored because shadow pipelines clamp depth:
	/// casters between the light and the frustum still land in the map.
	pub fn add_culled_view(&mut self, view_proj: &[f32; 16]) -> usize {
		let mut frustum = Frustum::from_view_proj(view_proj);
		frustum.planes[4] = frustum.planes[5];

		if self.views.len() <= self.view_count {
			self.views.push(Vec::new());
		}
		let mut batches = std::mem::take(&mut self.views[self.view_count]);
		batches.clear();

		let base = self.packets.len() as u32;
		let mut prev: Option<usize> = None;
		for (i, p) in self.packets.iter().enumerate() {
			// Skinned poses can leave the bind-pose AABB.
			if p.joint_buffer_addr == 0 && !frustum.intersects_padded_aabb(p.mesh.aabb(), &p.model_matrix, p.material.bounds_padding()) {
				continue;
			}
			let instance = base + self.view_instances.len() as u32;
			self.view_instances.push(GpuInstance {
				model: p.model_matrix,
				joint_addr: p.joint_buffer_addr,
				_pad: 0,
			});
			match (prev, batches.last_mut()) {
				(Some(pi), Some(last)) if self.packets[pi].batches_with(p, false) => last.count += 1,
				_ => batches.push(DrawBatch {
					packet: i as u32,
					first_instance: instance,
					count: 1,
				}),
			}
			prev = Some(i);
		}

		self.views[self.view_count] = batches;
		self.view_matrices.push(*view_proj);
		self.view_count += 1;
		self.view_count - 1
	}

	/// The packets that moved since the last frame, each instance being two [`GpuInstance`]s.
	pub fn moved_batches(&self) -> &[DrawBatch] {
		&self.moved
	}

	/// Swaps the matrices of the last frame with those of another view, for [`Self::find_moved`].
	pub(crate) fn swap_last_matrices(&mut self, other: &mut HashMap<Entity, [f32; 16]>) {
		std::mem::swap(&mut self.last_matrices, other);
	}

	/// Must run after the last culled view and before `upload_instances`. What a vertex shader moves counts as standing
	/// still, since only the shader knows its motion. Not `wanted`, the matrices are not kept.
	pub(crate) fn find_moved(&mut self, wanted: bool, skins: &crate::scene::SkinCache) {
		let last = std::mem::take(&mut self.last_matrices);
		if !wanted {
			return;
		}
		self.last_matrices.reserve(self.packets.len());
		let base = (self.packets.len() + self.view_instances.len() + self.view_matrices.len()) as u32;
		let mut prev: Option<usize> = None;
		for (i, p) in self.packets.iter().enumerate() {
			self.last_matrices.insert(p.entity, p.model_matrix);
			let last_joints = skins.previous_address(p.entity);
			let model = last.get(&p.entity).copied().unwrap_or(p.model_matrix);
			if p.is_transparent() || p.draws_own_depth() || (model == p.model_matrix && last_joints == 0) {
				continue;
			}
			let instance = base + self.moved_instances.len() as u32;
			let joint_addr = if p.joint_buffer_addr != 0 && last_joints != 0 { last_joints } else { p.joint_buffer_addr };
			self.moved_instances.push(GpuInstance { model: p.model_matrix, joint_addr: p.joint_buffer_addr, _pad: 0 });
			self.moved_instances.push(GpuInstance { model, joint_addr, _pad: 0 });
			match (prev, self.moved.last_mut()) {
				(Some(pi), Some(last)) if self.packets[pi].batches_with(p, false) => last.count += 1,
				_ => self.moved.push(DrawBatch {
					packet: i as u32,
					first_instance: instance,
					count: 1,
				}),
			}
			prev = Some(i);
		}
	}

	/// Hash of everything a depth-only view draws, or `None` when it contains casters whose shape can change
	/// without their transform: skinned ones, and those that a vertex shader moves.
	pub fn view_signature(&self, view: usize, view_proj: &[f32; 16]) -> Option<u64> {
		use std::hash::{Hash, Hasher};
		let mut h = std::hash::DefaultHasher::new();
		view_proj.map(f32::to_bits).hash(&mut h);
		let base = self.packets.len();
		for batch in self.view_batches(view) {
			let packet = self.batch_packet(batch);
			let template = packet.material.template();
			if packet.joint_buffer_addr != 0 || template.moves_vertices() {
				return None;
			}
			(Arc::as_ptr(&packet.mesh) as usize, batch.count, template.draws_own_depth()).hash(&mut h);
			let first = batch.first_instance as usize - base;
			for inst in &self.view_instances[first..first + batch.count as usize] {
				inst.model.map(f32::to_bits).hash(&mut h);
			}
		}
		Some(h.finish())
	}

	pub fn upload_instances(&mut self, alloc: &dyn rhi::Allocator, uploader: &dyn rhi::Uploader, frame: usize) {
		self.instance_scratch.clear();
		self.instance_scratch.extend(self.packets.iter().map(|p| GpuInstance {
			model: p.model_matrix,
			joint_addr: p.joint_buffer_addr,
			_pad: 0,
		}));
		self.instance_scratch.extend_from_slice(&self.view_instances);
		self.instance_scratch.extend(self.view_matrices.iter().map(|m| GpuInstance { model: *m, joint_addr: 0, _pad: 0 }));
		self.instance_scratch.extend_from_slice(&self.moved_instances);
		let slot = &mut self.instance_buffers[frame];
		if self.instance_scratch.is_empty() {
			self.instance_address = slot.buffer.as_ref().map_or(0, |b| b.address());
			return;
		}

		if slot.buffer.is_none() || slot.capacity < self.instance_scratch.len() {
			let capacity = self.instance_scratch.len().max(256).next_power_of_two();
			slot.buffer = Some(
				BufferBuilder::new((capacity * std::mem::size_of::<GpuInstance>()) as u64)
					.usage(BufferUsage::StorageBuffer | BufferUsage::DeviceAddress)
					.create(AllocationCreate::Mapped)
					.location(AllocationLocation::Auto)
					.build(alloc),
			);
			slot.capacity = capacity;
		}

		if let Some(buf) = &mut slot.buffer {
			let bytes = unsafe {
				std::slice::from_raw_parts(
					self.instance_scratch.as_ptr() as *const u8,
					std::mem::size_of_val(self.instance_scratch.as_slice()),
				)
			};
			UploadBufferBuilder::new(buf.as_mut(), bytes)
				.time(TransferTime::Now)
				.upload(uploader);
			self.instance_address = buf.address();
		}
	}

	pub(crate) fn extract_from_scene(
		&mut self,
		scene: &Scene,
		pass: PassKind,
		camera_pos: Vec3<f32>,
		frustum: Option<&Frustum>,
		material_storage: &mut MaterialStorage,
		skins: &crate::scene::SkinCache,
	) {
		self.clear();

		for (entity, (transform, global_tf, renderer, skeleton)) in scene
			.world()
			.query::<(
				&LocalTransform,
				Option<&WorldTransform>,
				&MeshRenderer,
				Option<&Skeleton>,
			)>().without::<&InactiveInHierarchy>()
			.iter()
		{
			if !renderer.is_visible {
				continue;
			}

			let mesh = &renderer.mesh;
			let material = &renderer.material;

			let is_transparent = matches!(material.blend_mode(), BlendMode::Transparent | BlendMode::Additive);
			let alpha_masked = !is_transparent && material.is_alpha_masked();
			let class = if is_transparent {
				DrawClass::Transparent
			} else if alpha_masked {
				DrawClass::Masked
			} else {
				DrawClass::Opaque
			};

			// Filter by pass requirements
			match pass {
				PassKind::DepthPrepass => {
					if is_transparent {
						continue;
					}
				}
				PassKind::ShadowCaster => {
					if !renderer.cast_shadows || is_transparent {
						continue;
					}
				}
				PassKind::ForwardLit => {}
			}

			let (model_matrix, world_pos) = match global_tf {
				Some(gt) => (gt.to_array(), gt.translation()),
				None => (transform.to_array(), transform.translation),
			};

			// Frustum culling (skipped for skinned meshes whose pose can extend beyond bind-pose AABB)
			if let Some(f) = frustum
				&& skeleton.is_none()
				&& !f.intersects_padded_aabb(mesh.aabb(), &model_matrix, material.bounds_padding())
			{
				continue;
			}

			// Register material in storage and obtain its slot ID
			let slot_id = material_storage.register(Arc::clone(material));

			let depth = world_pos.dist(&camera_pos).clamp(0.0, 1000.0);

			let (pipeline_id, material_id) = match pass {
				PassKind::ForwardLit => (material.template().id(), slot_id),
				PassKind::DepthPrepass | PassKind::ShadowCaster if material.template().draws_own_depth() => (material.template().id(), slot_id),
				PassKind::DepthPrepass | PassKind::ShadowCaster => (0, 0),
			};
			let sort_key = Self::build_sort_key(
				pass,
				material.render_priority(),
				pipeline_id,
				material_id,
				mesh_sort_id(mesh),
				depth,
				class,
			);

			let joint_buffer_addr = if skeleton.is_some() { skins.address(entity) } else { 0 };

			self.packets.push(RenderPacket {
				entity,
				sort_key,
				model_matrix,
				vertex_buffer_addr: mesh.vertex_address(),
				index_buffer_addr: mesh.index_address(),
				joint_buffer_addr,
				index_count: mesh.index_count(),
				vertex_count: mesh.vertex_count(),
				material_id: slot_id,
				material: Arc::clone(material),
				mesh: Arc::clone(mesh),
				is_indexed: mesh.is_indexed(),
				alpha_masked,
			});
		}

		self.sort();
		self.build_batches(matches!(pass, PassKind::ForwardLit));
	}

	pub fn sort(&mut self) {
		self.packets.sort_unstable_by_key(|p| p.sort_key);
	}

	pub fn build_batches(&mut self, material_sensitive: bool) {
		self.batches.clear();
		let mut i = 0;
		while i < self.packets.len() {
			let head = &self.packets[i];
			let mut end = i + 1;
			while end < self.packets.len() {
				if !head.batches_with(&self.packets[end], material_sensitive) {
					break;
				}
				end += 1;
			}
			self.batches.push(DrawBatch {
				packet: i as u32,
				first_instance: i as u32,
				count: (end - i) as u32,
			});
			i = end;
		}
	}

	/// Layout: pass(4) | priority(8) | pipeline(16) | material(16) | 20 low bits.
	/// Transparent: 20-bit back-to-front depth. Opaque: mesh(12) | 8-bit front-to-back depth, so equal meshes become adjacent
	/// and can be instanced
	pub fn build_sort_key(
		pass: PassKind,
		render_priority: i32,
		pipeline_id: u16,
		material_id: u32,
		mesh_id: u16,
		depth: f32,
		class: DrawClass,
	) -> u64 {
		let is_transparent = class == DrawClass::Transparent;
		let pass_bits = match (pass, class) {
			(PassKind::DepthPrepass, _) => 0u64,
			(PassKind::ShadowCaster, _) => 1u64,
			(PassKind::ForwardLit, DrawClass::Opaque) => 2u64,
			(PassKind::ForwardLit, DrawClass::Masked) => 3u64,
			(PassKind::ForwardLit, DrawClass::Transparent) => 4u64,
		} & 0xF;

		let layer_bits = ((render_priority.clamp(-128, 127) + 128) as u64) & 0xFF;
		let pipeline_bits = (pipeline_id as u64) & 0xFFFF;
		let mat_bits = (material_id as u64) & 0xFFFF;

		let normalized_depth = (depth / 1000.0).clamp(0.0, 1.0);
		let low_bits = if is_transparent {
			0xFFFFF - (normalized_depth * 1048575.0) as u64
		} else {
			(((mesh_id as u64) & 0xFFF) << 8) | ((normalized_depth * 255.0) as u64 & 0xFF)
		};

		(pass_bits << 60) | (layer_bits << 52) | (pipeline_bits << 36) | (mat_bits << 20) | (low_bits & 0xFFFFF)
	}
}

fn mesh_sort_id(mesh: &Arc<Mesh>) -> u16 {
	let ptr = (Arc::as_ptr(mesh) as usize as u64) >> 4;
	(ptr.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 52) as u16
}

impl Default for RenderQueue {
	fn default() -> Self {
		Self::new()
	}
}


#[cfg(test)]
mod tests {
	use super::*;
	use mochi_math::{AABB, Mat4x4, Transform};

	#[test]
	fn frustum_culls_outside_aabbs_and_keeps_inside() {
		// Camera at origin looking down -Z (identity view)
		let proj = Mat4x4::perspective(60.0f32, 16.0 / 9.0, 0.1, 100.0);
		let vp = proj.to_array();
		let frustum = Frustum::from_view_proj(&vp);

		let unit_box = AABB::new(Vec3::new(-0.5, -0.5, -0.5), Vec3::new(0.5, 0.5, 0.5));

		// Directly in front of camera at z = -5
		let inside = LocalTransform(Transform::from_translation(Vec3::new(0.0, 0.0, -5.0))).to_array();
		assert!(frustum.intersects_transformed_aabb(&unit_box, &inside));

		// Just behind the camera; a vertex shader may move a part of it into sight
		let near = LocalTransform(Transform::from_translation(Vec3::new(0.0, 0.0, 1.0))).to_array();
		assert!(!frustum.intersects_padded_aabb(&unit_box, &near, 0.4));
		assert!(frustum.intersects_padded_aabb(&unit_box, &near, 0.7));

		// Behind camera at z = +5
		let behind = LocalTransform(Transform::from_translation(Vec3::new(0.0, 0.0, 5.0))).to_array();
		assert!(!frustum.intersects_transformed_aabb(&unit_box, &behind));

		// Beyond far plane at z = -150
		let too_far = LocalTransform(Transform::from_translation(Vec3::new(0.0, 0.0, -150.0))).to_array();
		assert!(!frustum.intersects_transformed_aabb(&unit_box, &too_far));

		// Far to the right of frustum at x = +50, z = -5
		let far_right = LocalTransform(Transform::from_translation(Vec3::new(50.0, 0.0, -5.0))).to_array();
		assert!(!frustum.intersects_transformed_aabb(&unit_box, &far_right));

		// Far above frustum at y = +50, z = -5
		let far_up = LocalTransform(Transform::from_translation(Vec3::new(0.0, 50.0, -5.0))).to_array();
		assert!(!frustum.intersects_transformed_aabb(&unit_box, &far_up));
	}
}
