// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use std::sync::Arc;
use mochi_material::{BlendMode, MaterialInstance, MaterialStorage, PassKind};
use mochi_rhi::{self as rhi, AllocationCreate, AllocationLocation, BufferBuilder, BufferUsage, TransferTime, UploadBufferBuilder};
use mochi_scene::{GlobalTransformComponent, Mesh, MeshRendererComponent, Scene, SkeletonComponent, TransformComponent};
pub use mochi_math::Frustum;
use mochi_math::Vec3;


pub struct RenderPacket {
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
}

impl RenderPacket {
	pub fn is_transparent(&self) -> bool {
		matches!(self.material.blend_mode(), BlendMode::Transparent | BlendMode::Additive)
	}

	pub fn record_draw(&self, pass: &mut dyn rhi::RecordGraphics, instance_count: u32, first_instance: u32) {
		if self.is_indexed
			&& self.index_count > 0
			&& let Some(index_buf) = self.mesh.index_buffer()
		{
			pass.bind_index_buffer(index_buf, 0, rhi::IndexType::Uint32);
			pass.draw_indexed(self.index_count, instance_count, 0, 0, first_instance);
		} else {
			pass.draw(self.vertex_count, instance_count, 0, first_instance);
		}
	}
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct DrawBatch {
	pub first: u32,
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

const INSTANCE_FRAMES: usize = 2;

pub struct RenderQueue {
	pub packets: Vec<RenderPacket>,
	pub batches: Vec<DrawBatch>,
	instance_buffers: [InstanceBuffer; INSTANCE_FRAMES],
	instance_scratch: Vec<GpuInstance>,
	instance_address: u64,
}

impl RenderQueue {
	pub fn new() -> Self {
		Self {
			packets: Vec::with_capacity(128),
			batches: Vec::with_capacity(128),
			instance_buffers: Default::default(),
			instance_scratch: Vec::with_capacity(128),
			instance_address: 0,
		}
	}

	pub fn clear(&mut self) {
		self.packets.clear();
		self.batches.clear();
	}

	pub fn instance_address(&self) -> u64 {
		self.instance_address
	}

	pub fn stats(&self) -> DrawStats {
		DrawStats {
			draw_calls: self.batches.len() as u32,
			instances: self.packets.len() as u32,
		}
	}

	pub fn batch_packet(&self, batch: &DrawBatch) -> &RenderPacket {
		&self.packets[batch.first as usize]
	}

	pub fn upload_instances(&mut self, alloc: &dyn rhi::Allocator, uploader: &dyn rhi::Uploader, frame: usize) {
		self.instance_scratch.clear();
		self.instance_scratch.extend(self.packets.iter().map(|p| GpuInstance {
			model: p.model_matrix,
			joint_addr: p.joint_buffer_addr,
			_pad: 0,
		}));
		let slot = &mut self.instance_buffers[frame % INSTANCE_FRAMES];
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

	pub fn extract_from_scene(
		&mut self,
		scene: &Scene,
		pass: PassKind,
		camera_pos: Vec3<f32>,
		frustum: Option<&Frustum>,
		material_storage: &mut MaterialStorage,
	) {
		self.clear();

		for (_entity, (transform, global_tf, renderer, skeleton)) in scene
			.world()
			.query::<(
				&TransformComponent,
				Option<&GlobalTransformComponent>,
				&MeshRendererComponent,
				Option<&SkeletonComponent>,
			)>()
			.iter()
		{
			if !renderer.is_visible {
				continue;
			}

			let mesh = &renderer.mesh;
			let material = &renderer.material;

			let is_transparent = matches!(material.blend_mode(), BlendMode::Transparent | BlendMode::Additive);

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
				&& !f.intersects_transformed_aabb(mesh.aabb(), &model_matrix)
			{
				continue;
			}

			// Register material in storage and obtain its slot ID
			let slot_id = material_storage.register(Arc::clone(material));

			let depth = world_pos.dist(&camera_pos).clamp(0.0, 1000.0);

			let (pipeline_id, material_id) = match pass {
				PassKind::ForwardLit => (material.template().id(), slot_id),
				PassKind::DepthPrepass | PassKind::ShadowCaster => (0, 0),
			};
			let sort_key = Self::build_sort_key(
				pass,
				material.render_priority(),
				pipeline_id,
				material_id,
				mesh_sort_id(mesh),
				depth,
				is_transparent,
			);

			let joint_buffer_addr = skeleton.map_or(0, |s| s.joint_buffer_address());

			self.packets.push(RenderPacket {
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
				let p = &self.packets[end];
				if !Arc::ptr_eq(&p.mesh, &head.mesh) || (material_sensitive && p.material_id != head.material_id) {
					break;
				}
				end += 1;
			}
			self.batches.push(DrawBatch {
				first: i as u32,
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
		is_transparent: bool,
	) -> u64 {
		let pass_bits = match pass {
			PassKind::DepthPrepass => 0u64,
			PassKind::ShadowCaster => 1u64,
			PassKind::ForwardLit if !is_transparent => 2u64,
			PassKind::ForwardLit => 3u64,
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
		let inside = TransformComponent(Transform::from_translation(Vec3::new(0.0, 0.0, -5.0))).to_array();
		assert!(frustum.intersects_transformed_aabb(&unit_box, &inside));

		// Behind camera at z = +5
		let behind = TransformComponent(Transform::from_translation(Vec3::new(0.0, 0.0, 5.0))).to_array();
		assert!(!frustum.intersects_transformed_aabb(&unit_box, &behind));

		// Beyond far plane at z = -150
		let too_far = TransformComponent(Transform::from_translation(Vec3::new(0.0, 0.0, -150.0))).to_array();
		assert!(!frustum.intersects_transformed_aabb(&unit_box, &too_far));

		// Far to the right of frustum at x = +50, z = -5
		let far_right = TransformComponent(Transform::from_translation(Vec3::new(50.0, 0.0, -5.0))).to_array();
		assert!(!frustum.intersects_transformed_aabb(&unit_box, &far_right));

		// Far above frustum at y = +50, z = -5
		let far_up = TransformComponent(Transform::from_translation(Vec3::new(0.0, 50.0, -5.0))).to_array();
		assert!(!frustum.intersects_transformed_aabb(&unit_box, &far_up));
	}
}
