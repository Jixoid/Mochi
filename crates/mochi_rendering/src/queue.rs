/*
	This file is part of QAOS

	This file is licensed under the GNU General Public License version 3 (GPL3).

	You should have received a copy of the GNU General Public License
	along with QAOS. If not, see <https://www.gnu.org/licenses/>.

	Copyright (c) 2025-2026 by Kadir Aydın.
*/


use std::sync::Arc;
use mochi_material::{BlendMode, MaterialInstance, MaterialStorage, PassKind};
use mochi_scene::{Mesh, MeshRendererComponent, Scene, SkeletonComponent, TransformComponent};
use mochi_math::{AABB, Vec3};


/// Six inward-facing clip planes `(a, b, c, d)` where `a*x + b*y + c*z + d >= 0` is inside.
#[derive(Copy, Clone, Debug)]
pub struct Frustum {
	pub planes: [[f32; 4]; 6],
}

impl Frustum {
	/// Extracts frustum planes from a row-major Vulkan `[0, 1]` depth view-projection matrix.
	pub fn from_view_proj(vp: &[f32; 16]) -> Self {
		let r0 = [vp[0], vp[1], vp[2], vp[3]];
		let r1 = [vp[4], vp[5], vp[6], vp[7]];
		let r2 = [vp[8], vp[9], vp[10], vp[11]];
		let r3 = [vp[12], vp[13], vp[14], vp[15]];

		let normalize = |p: [f32; 4]| -> [f32; 4] {
			let len = (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt();
			if len > 1e-8 {
				[p[0] / len, p[1] / len, p[2] / len, p[3] / len]
			} else {
				p
			}
		};

		let add = |a: [f32; 4], b: [f32; 4]| [a[0] + b[0], a[1] + b[1], a[2] + b[2], a[3] + b[3]];
		let sub = |a: [f32; 4], b: [f32; 4]| [a[0] - b[0], a[1] - b[1], a[2] - b[2], a[3] - b[3]];

		Self {
			planes: [
				normalize(add(r3, r0)), // Left   (x >= -w)
				normalize(sub(r3, r0)), // Right  (x <=  w)
				normalize(add(r3, r1)), // Bottom (y >= -w)
				normalize(sub(r3, r1)), // Top    (y <=  w)
				normalize(r2),          // Near   (z >=  0)
				normalize(sub(r3, r2)), // Far    (z <=  w)
			],
		}
	}

	/// Tests whether a local-space `aabb` transformed by row-major `model` intersects this frustum.
	#[inline]
	pub fn intersects_aabb(&self, aabb: &AABB<f32>, model: &[f32; 16]) -> bool {
		let cx = (aabb.min.x + aabb.max.x) * 0.5;
		let cy = (aabb.min.y + aabb.max.y) * 0.5;
		let cz = (aabb.min.z + aabb.max.z) * 0.5;

		let ex = (aabb.max.x - aabb.min.x) * 0.5;
		let ey = (aabb.max.y - aabb.min.y) * 0.5;
		let ez = (aabb.max.z - aabb.min.z) * 0.5;

		let wc_x = model[0] * cx + model[1] * cy + model[2] * cz + model[3];
		let wc_y = model[4] * cx + model[5] * cy + model[6] * cz + model[7];
		let wc_z = model[8] * cx + model[9] * cy + model[10] * cz + model[11];

		let we_x = model[0].abs() * ex + model[1].abs() * ey + model[2].abs() * ez;
		let we_y = model[4].abs() * ex + model[5].abs() * ey + model[6].abs() * ez;
		let we_z = model[8].abs() * ex + model[9].abs() * ey + model[10].abs() * ez;

		for p in &self.planes {
			let dist = p[0] * wc_x + p[1] * wc_y + p[2] * wc_z + p[3];
			let radius = p[0].abs() * we_x + p[1].abs() * we_y + p[2].abs() * we_z;
			if dist + radius < 0.0 {
				return false;
			}
		}
		true
	}
}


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

pub struct RenderQueue {
	pub packets: Vec<RenderPacket>,
}

impl RenderQueue {
	pub fn new() -> Self {
		Self {
			packets: Vec::with_capacity(128),
		}
	}

	pub fn clear(&mut self) {
		self.packets.clear();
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

		for (_entity, (transform, renderer, skeleton)) in scene
			.world()
			.query::<(&TransformComponent, &MeshRendererComponent, Option<&SkeletonComponent>)>()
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

			let model_matrix = transform.to_array();

			// Frustum culling (skipped for skinned meshes whose pose can extend beyond bind-pose AABB)
			if let Some(f) = frustum
				&& skeleton.is_none()
				&& !f.intersects_aabb(mesh.aabb(), &model_matrix)
			{
				continue;
			}

			// Register material in storage and obtain its slot ID
			let slot_id = material_storage.register(Arc::clone(material));

			let depth = transform.translation.dist(&camera_pos).clamp(0.0, 1000.0);

			let sort_key = Self::build_sort_key(
				pass,
				material.render_priority(),
				material.template().id(),
				slot_id,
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
	}

	pub fn sort(&mut self) {
		self.packets.sort_unstable_by_key(|p| p.sort_key);
	}

	pub fn build_sort_key(pass: PassKind, render_priority: i32, pipeline_id: u16, material_id: u32, depth: f32, is_transparent: bool) -> u64 {
		let pass_bits = match pass {
			PassKind::DepthPrepass => 0u64,
			PassKind::ShadowCaster => 1u64,
			PassKind::ForwardLit if !is_transparent => 2u64,
			PassKind::ForwardLit => 3u64,
		} & 0xF;

		let layer_bits = ((render_priority.clamp(-128, 127) + 128) as u64) & 0xFF;
		let pipeline_bits = (pipeline_id as u64) & 0xFFFF;
		let mat_bits = (material_id as u64) & 0xFFFF;

		// 20-bit quantized depth (0..1048575)
		let normalized_depth = (depth / 1000.0).clamp(0.0, 1.0);
		let raw_depth_quantized = (normalized_depth * 1048575.0) as u64;

		let depth_bits = if is_transparent {
			// Back-to-Front (highest depth first)
			1048575 - raw_depth_quantized
		} else {
			// Front-to-Back (lowest depth first) for Early-Z
			raw_depth_quantized
		} & 0xFFFFF;

		(pass_bits << 60) | (layer_bits << 52) | (pipeline_bits << 36) | (mat_bits << 20) | depth_bits
	}
}

impl Default for RenderQueue {
	fn default() -> Self {
		Self::new()
	}
}


#[cfg(test)]
mod tests {
	use super::*;
	use mochi_math::{Mat4x4, Transform};

	#[test]
	fn frustum_culls_outside_aabbs_and_keeps_inside() {
		// Camera at origin looking down -Z (identity view)
		let proj = Mat4x4::perspective(60.0f32, 16.0 / 9.0, 0.1, 100.0);
		let vp = proj.to_array();
		let frustum = Frustum::from_view_proj(&vp);

		let unit_box = AABB::new(Vec3::new(-0.5, -0.5, -0.5), Vec3::new(0.5, 0.5, 0.5));

		// Directly in front of camera at z = -5
		let inside = TransformComponent(Transform::from_translation(Vec3::new(0.0, 0.0, -5.0))).to_array();
		assert!(frustum.intersects_aabb(&unit_box, &inside));

		// Behind camera at z = +5
		let behind = TransformComponent(Transform::from_translation(Vec3::new(0.0, 0.0, 5.0))).to_array();
		assert!(!frustum.intersects_aabb(&unit_box, &behind));

		// Beyond far plane at z = -150
		let too_far = TransformComponent(Transform::from_translation(Vec3::new(0.0, 0.0, -150.0))).to_array();
		assert!(!frustum.intersects_aabb(&unit_box, &too_far));

		// Far to the right of frustum at x = +50, z = -5
		let far_right = TransformComponent(Transform::from_translation(Vec3::new(50.0, 0.0, -5.0))).to_array();
		assert!(!frustum.intersects_aabb(&unit_box, &far_right));

		// Far above frustum at y = +50, z = -5
		let far_up = TransformComponent(Transform::from_translation(Vec3::new(0.0, 50.0, -5.0))).to_array();
		assert!(!frustum.intersects_aabb(&unit_box, &far_up));
	}
}
