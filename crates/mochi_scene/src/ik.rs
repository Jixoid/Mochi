// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use mochi_math::{Mat4x4, Quat, Rad, Transform, Vec3};

use crate::animation::SkeletonRig;


#[derive(Clone, Debug)]
pub struct LookAtIkConstraint {
	pub bone_index: usize,
	pub target_model_pos: Vec3<f32>,
	pub forward_axis: Vec3<f32>,
	pub max_angle_rad: f32,
	pub weight: f32,
}

#[derive(Clone, Debug)]
pub struct TwoBoneIkConstraint {
	pub root_bone: usize,
	pub mid_bone: usize,
	pub end_bone: usize,
	pub target_model_pos: Vec3<f32>,
	pub pole_model_pos: Vec3<f32>,
	pub weight: f32,
}

/// Post-animation, pre-skinning inverse kinematics constraints in model space.
#[derive(Clone, Debug, Default)]
pub struct IkComponent {
	pub look_at: Vec<LookAtIkConstraint>,
	pub two_bone: Vec<TwoBoneIkConstraint>,
}

impl IkComponent {
	pub fn set_look_at(&mut self, constraint: LookAtIkConstraint) {
		if let Some(existing) = self.look_at.iter_mut().find(|c| c.bone_index == constraint.bone_index) {
			*existing = constraint;
		} else {
			self.look_at.push(constraint);
		}
	}

	pub fn set_two_bone(&mut self, constraint: TwoBoneIkConstraint) {
		if let Some(existing) = self
			.two_bone
			.iter_mut()
			.find(|c| c.root_bone == constraint.root_bone && c.end_bone == constraint.end_bone)
		{
			*existing = constraint;
		} else {
			self.two_bone.push(constraint);
		}
	}

	pub fn clear(&mut self) {
		self.look_at.clear();
		self.two_bone.clear();
	}
}

fn nlerp_quat(a: Quat<f32>, b: Quat<f32>, t: f32) -> Quat<f32> {
	let dot = a.x * b.x + a.y * b.y + a.z * b.z + a.w * b.w;
	let b = if dot < 0.0 {
		Quat::new(-b.x, -b.y, -b.z, -b.w)
	} else {
		b
	};
	Quat::new(
		a.x + (b.x - a.x) * t,
		a.y + (b.y - a.y) * t,
		a.z + (b.z - a.z) * t,
		a.w + (b.w - a.w) * t,
	)
	.normalize()
}

fn recompute_globals(
	rig: &SkeletonRig,
	local_t: &[Vec3<f32>],
	local_r: &[Quat<f32>],
	local_s: &[Vec3<f32>],
	globals: &mut [Mat4x4<f32>],
) {
	for &idx in &rig.topo_order {
		let local_mat = Transform::new(local_t[idx], local_r[idx], local_s[idx]).to_mat4();
		globals[idx] = if let Some(parent) = rig.nodes[idx].parent {
			globals[parent] * local_mat
		} else {
			local_mat
		};
	}
}

fn model_translation(m: &Mat4x4<f32>) -> Vec3<f32> {
	Vec3::new(m.rows[0][3], m.rows[1][3], m.rows[2][3])
}

fn model_rotation(rig: &SkeletonRig, local_r: &[Quat<f32>], idx: usize) -> Quat<f32> {
	let mut chain = Vec::new();
	let mut cur = Some(idx);
	while let Some(i) = cur {
		chain.push(i);
		cur = rig.nodes.get(i).and_then(|n| n.parent);
	}
	let mut q = Quat::IDENTITY;
	for &i in chain.iter().rev() {
		q = (q * local_r[i]).normalize();
	}
	q
}

fn parent_model_rotation(rig: &SkeletonRig, local_r: &[Quat<f32>], idx: usize) -> Quat<f32> {
	match rig.nodes.get(idx).and_then(|n| n.parent) {
		Some(parent) => model_rotation(rig, local_r, parent),
		None => Quat::IDENTITY,
	}
}

pub(crate) fn apply_ik_constraints(
	rig: &SkeletonRig,
	local_t: &[Vec3<f32>],
	local_r: &mut [Quat<f32>],
	local_s: &[Vec3<f32>],
	globals: &mut [Mat4x4<f32>],
	ik: &IkComponent,
) {
	for c in &ik.two_bone {
		if solve_two_bone(rig, local_r, globals, c) {
			recompute_globals(rig, local_t, local_r, local_s, globals);
		}
	}
	for c in &ik.look_at {
		if solve_look_at(rig, local_r, globals, c) {
			recompute_globals(rig, local_t, local_r, local_s, globals);
		}
	}
}

fn solve_look_at(
	rig: &SkeletonRig,
	local_r: &mut [Quat<f32>],
	globals: &[Mat4x4<f32>],
	c: &LookAtIkConstraint,
) -> bool {
	let w = c.weight.clamp(0.0, 1.0);
	if w <= 1e-5 || c.bone_index >= rig.nodes.len() {
		return false;
	}
	let pos = model_translation(&globals[c.bone_index]);
	let to_target = c.target_model_pos - pos;
	if to_target.dot(&to_target) <= 1e-8 {
		return false;
	}
	let desired_dir = to_target.normalize();
	let fwd_local = if c.forward_axis.dot(&c.forward_axis) > 1e-8 {
		c.forward_axis.normalize()
	} else {
		Vec3::new(0.0, 0.0, 1.0)
	};

	let bone_model_rot = model_rotation(rig, local_r, c.bone_index);
	let cur_dir = bone_model_rot.rotate(fwd_local).normalize();
	let cos_theta = cur_dir.dot(&desired_dir).clamp(-1.0, 1.0);
	let full_angle = cos_theta.acos();
	if full_angle <= 1e-5 {
		return false;
	}

	let clamped_angle = if c.max_angle_rad > 0.0 {
		full_angle.min(c.max_angle_rad)
	} else {
		full_angle
	};

	let delta_model = if full_angle > 1e-5 {
		let axis = cur_dir.cross(&desired_dir);
		if axis.dot(&axis) > 1e-8 {
			Quat::from_axis_angle(axis.normalize(), Rad::new(clamped_angle))
		} else {
			Quat::from_two_vectors(cur_dir, desired_dir)
		}
	} else {
		Quat::IDENTITY
	};

	let target_model_rot = (delta_model * bone_model_rot).normalize();
	let parent_rot = parent_model_rotation(rig, local_r, c.bone_index);
	let target_local = (parent_rot.inverse() * target_model_rot).normalize();
	local_r[c.bone_index] = nlerp_quat(local_r[c.bone_index], target_local, w);
	true
}

fn solve_two_bone(
	rig: &SkeletonRig,
	local_r: &mut [Quat<f32>],
	globals: &[Mat4x4<f32>],
	c: &TwoBoneIkConstraint,
) -> bool {
	let w = c.weight.clamp(0.0, 1.0);
	let n = rig.nodes.len();
	if w <= 1e-5 || c.root_bone >= n || c.mid_bone >= n || c.end_bone >= n {
		return false;
	}
	if c.root_bone == c.mid_bone || c.mid_bone == c.end_bone || c.root_bone == c.end_bone {
		return false;
	}

	let p_root = model_translation(&globals[c.root_bone]);
	let p_mid = model_translation(&globals[c.mid_bone]);
	let p_end = model_translation(&globals[c.end_bone]);

	let a_vec = p_mid - p_root;
	let b_vec = p_end - p_mid;
	let a = a_vec.length();
	let b = b_vec.length();
	if a <= 1e-5 || b <= 1e-5 {
		return false;
	}

	let to_target = c.target_model_pos - p_root;
	let raw_c = to_target.length();
	if raw_c <= 1e-5 {
		return false;
	}
	let min_reach = (a - b).abs() + 1e-4;
	let max_reach = (a + b) - 1e-4;
	let dist = raw_c.clamp(min_reach, max_reach.max(min_reach));
	let dir_t = to_target / raw_c;

	// Law of cosines for upper-bone angle from target line and mid-bone bend angle
	let cos_alpha = ((a * a + dist * dist - b * b) / (2.0 * a * dist)).clamp(-1.0, 1.0);
	let sin_alpha = (1.0 - cos_alpha * cos_alpha).max(0.0).sqrt();

	// Bend plane normal from pole vector (orthogonalized to dir_t)
	let to_pole = c.pole_model_pos - p_root;
	let mut bend_dir = to_pole - dir_t * to_pole.dot(&dir_t);
	if bend_dir.dot(&bend_dir) <= 1e-8 {
		let cur_mid_perp = a_vec - dir_t * a_vec.dot(&dir_t);
		bend_dir = if cur_mid_perp.dot(&cur_mid_perp) > 1e-8 {
			cur_mid_perp
		} else {
			let fallback = if dir_t.y.abs() < 0.9 {
				Vec3::new(0.0, 1.0, 0.0)
			} else {
				Vec3::new(1.0, 0.0, 0.0)
			};
			fallback.cross(&dir_t)
		};
	}
	bend_dir = bend_dir.normalize();

	let desired_p_mid = p_root + dir_t * (a * cos_alpha) + bend_dir * (a * sin_alpha);
	let desired_p_end = p_root + dir_t * dist;

	// Rotate root bone so (p_mid - p_root) aligns with (desired_p_mid - p_root)
	let cur_upper_dir = a_vec.normalize();
	let desired_upper_dir = (desired_p_mid - p_root).normalize();
	let delta_root_model = Quat::from_two_vectors(cur_upper_dir, desired_upper_dir);

	let old_root_model = model_rotation(rig, local_r, c.root_bone);
	let new_root_model = (delta_root_model * old_root_model).normalize();
	let root_parent_rot = parent_model_rotation(rig, local_r, c.root_bone);
	let target_root_local = (root_parent_rot.inverse() * new_root_model).normalize();
	local_r[c.root_bone] = nlerp_quat(local_r[c.root_bone], target_root_local, w);

	// Rotate mid bone so its lower segment aligns with (desired_p_end - desired_p_mid)
	let cur_lower_dir = delta_root_model.rotate(b_vec.normalize()).normalize();
	let desired_lower_dir = (desired_p_end - desired_p_mid).normalize();
	let delta_mid_model = Quat::from_two_vectors(cur_lower_dir, desired_lower_dir);

	let mid_model_after_root = model_rotation(rig, local_r, c.mid_bone);
	let new_mid_model = (delta_mid_model * mid_model_after_root).normalize();
	let mid_parent_rot = parent_model_rotation(rig, local_r, c.mid_bone);
	let target_mid_local = (mid_parent_rot.inverse() * new_mid_model).normalize();
	local_r[c.mid_bone] = nlerp_quat(local_r[c.mid_bone], target_mid_local, w);

	true
}


#[cfg(test)]
mod tests {
	use std::sync::Arc;
	use super::*;
	use crate::animation::{RigNode, RigSkin};

	fn chain_rig() -> Arc<SkeletonRig> {
		let nodes = vec![
			RigNode {
				name: "root".into(),
				parent: None,
				translation: Vec3::ZERO,
				rotation: Quat::IDENTITY,
				scale: Vec3::ONE,
			},
			RigNode {
				name: "mid".into(),
				parent: Some(0),
				translation: Vec3::new(0.0, 1.0, 0.0),
				rotation: Quat::IDENTITY,
				scale: Vec3::ONE,
			},
			RigNode {
				name: "end".into(),
				parent: Some(1),
				translation: Vec3::new(0.0, 1.0, 0.0),
				rotation: Quat::IDENTITY,
				scale: Vec3::ONE,
			},
		];
		Arc::new(SkeletonRig::new(
			nodes,
			vec![RigSkin {
				name: "skin".into(),
				joint_node_indices: vec![0, 1, 2],
				inverse_bind_matrices: vec![Mat4x4::IDENTITY; 3],
			}],
			vec![],
		))
	}

	#[test]
	fn two_bone_ik_reaches_target_within_tolerance() {
		let rig = chain_rig();
		let local_t: Vec<_> = rig.nodes.iter().map(|n| n.translation).collect();
		let mut local_r: Vec<_> = rig.nodes.iter().map(|n| n.rotation).collect();
		let local_s: Vec<_> = rig.nodes.iter().map(|n| n.scale).collect();
		let mut globals = vec![Mat4x4::IDENTITY; 3];
		recompute_globals(&rig, &local_t, &local_r, &local_s, &mut globals);

		let target = Vec3::new(1.0, 1.0, 0.0);
		let mut ik = IkComponent::default();
		ik.set_two_bone(TwoBoneIkConstraint {
			root_bone: 0,
			mid_bone: 1,
			end_bone: 2,
			target_model_pos: target,
			pole_model_pos: Vec3::new(0.0, 1.0, 2.0),
			weight: 1.0,
		});

		apply_ik_constraints(&rig, &local_t, &mut local_r, &local_s, &mut globals, &ik);
		let end_pos = model_translation(&globals[2]);
		assert!(
			(end_pos - target).length() < 1e-3,
			"expected end effector near {target:?}, got {end_pos:?}"
		);
	}

	#[test]
	fn look_at_ik_aims_and_respects_max_angle() {
		let rig = chain_rig();
		let local_t: Vec<_> = rig.nodes.iter().map(|n| n.translation).collect();
		let mut local_r: Vec<_> = rig.nodes.iter().map(|n| n.rotation).collect();
		let local_s: Vec<_> = rig.nodes.iter().map(|n| n.scale).collect();
		let mut globals = vec![Mat4x4::IDENTITY; 3];
		recompute_globals(&rig, &local_t, &local_r, &local_s, &mut globals);

		// Bone 1 is at (0, 1, 0) with default forward +Z. Target is +X (90 deg away), clamped to 30 deg.
		let max_angle = 30.0_f32.to_radians();
		let mut ik = IkComponent::default();
		ik.set_look_at(LookAtIkConstraint {
			bone_index: 1,
			target_model_pos: Vec3::new(2.0, 1.0, 0.0),
			forward_axis: Vec3::new(0.0, 0.0, 1.0),
			max_angle_rad: max_angle,
			weight: 1.0,
		});

		apply_ik_constraints(&rig, &local_t, &mut local_r, &local_s, &mut globals, &ik);
		let rot = model_rotation(&rig, &local_r, 1);
		let aimed = rot.rotate(Vec3::new(0.0, 0.0, 1.0)).normalize();
		let angle = aimed.dot(&Vec3::new(0.0, 0.0, 1.0)).clamp(-1.0, 1.0).acos();
		assert!(
			(angle - max_angle).abs() < 1e-3,
			"expected angle ~{max_angle}, got {angle}"
		);
		assert!(aimed.x > 0.4, "expected bone to turn toward +X, got {aimed:?}");
	}
}
