// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with QW. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use mochi_math::{Mat4x4, Quat, Rad, Transform, Vec3, Vec4};


fn assert_mat4_approx_eq(a: &Mat4x4<f32>, b: &Mat4x4<f32>, eps: f32, label: &str) {
	let aa = a.to_array();
	let ba = b.to_array();
	for i in 0..16 {
		assert!(
			(aa[i] - ba[i]).abs() <= eps,
			"{label}: mismatch at element {i}: {} vs {} (diff={})",
			aa[i],
			ba[i],
			(aa[i] - ba[i]).abs()
		);
	}
}

fn assert_vec3_approx_eq(a: Vec3<f32>, b: Vec3<f32>, eps: f32, label: &str) {
	assert!(
		(a.x - b.x).abs() <= eps && (a.y - b.y).abs() <= eps && (a.z - b.z).abs() <= eps,
		"{label}: expected ({}, {}, {}), got ({}, {}, {})",
		b.x,
		b.y,
		b.z,
		a.x,
		a.y,
		a.z
	);
}

#[test]
fn mat4_inverse_roundtrip_for_affine_view_proj_and_singular_safety() {
	// General affine matrix (non-uniform scale + rotation + translation)
	let t = Transform::new(
		Vec3::new(3.5, -2.25, 7.0),
		Quat::from_axis_angle(Vec3::new(1.0, 2.0, -0.5).normalize(), Rad::new(1.1)),
		Vec3::new(2.0, 0.5, 3.0),
	);
	let m = t.to_mat4();
	let m_inv = m.inverse();
	assert_mat4_approx_eq(&(m * m_inv), &Mat4x4::IDENTITY, 1e-4, "affine M * M^-1");
	assert_mat4_approx_eq(&(m_inv * m), &Mat4x4::IDENTITY, 1e-4, "affine M^-1 * M");

	// Perspective * LookAt (full camera view_proj)
	let view = Mat4x4::look_at(
		Vec3::new(4.0, 3.0, 8.0),
		Vec3::new(0.0, 1.0, 0.0),
		Vec3::new(0.0, 1.0, 0.0),
	);
	let proj = Mat4x4::perspective(60.0f32, 16.0 / 9.0, 0.1, 500.0);
	let vp = proj * view;
	let vp_inv = vp.inverse();
	assert_mat4_approx_eq(&(vp * vp_inv), &Mat4x4::IDENTITY, 1e-3, "VP * VP^-1");

	// Singular matrix must not produce NaN or Inf
	let singular_inv = Mat4x4::<f32>::ZERO.inverse();
	for v in singular_inv.to_array() {
		assert!(v.is_finite(), "singular matrix inverse produced non-finite value: {v}");
	}
}

#[test]
fn perspective_maps_vulkan_ndc_depth_zero_to_one_and_inverts_y() {
	let fov_deg = 60.0f32;
	let aspect = 16.0 / 9.0;
	let near = 0.5f32;
	let far = 100.0f32;
	let proj = Mat4x4::perspective(fov_deg, aspect, near, far);

	let project_ndc = |p: Vec3<f32>| -> Vec3<f32> {
		let clip = proj * Vec4::new_with(p.x, p.y, p.z, 1.0);
		Vec3::new(clip.x / clip.w, clip.y / clip.w, clip.z / clip.w)
	};

	// Near plane center -> NDC (0, 0, 0)
	assert_vec3_approx_eq(project_ndc(Vec3::new(0.0, 0.0, -near)), Vec3::new(0.0, 0.0, 0.0), 1e-5, "near plane");

	// Far plane center -> NDC (0, 0, 1)
	assert_vec3_approx_eq(project_ndc(Vec3::new(0.0, 0.0, -far)), Vec3::new(0.0, 0.0, 1.0), 1e-5, "far plane");

	// Top edge of near frustum (+Y in view space) -> NDC y = -1.0 (Vulkan inverted Y)
	let top_y = near * (fov_deg.to_radians() * 0.5).tan();
	assert_vec3_approx_eq(
		project_ndc(Vec3::new(0.0, top_y, -near)),
		Vec3::new(0.0, -1.0, 0.0),
		1e-5,
		"Vulkan inverted-Y top edge",
	);

	// Unproject via inverse(proj * view) recovers exact world point
	let view = Mat4x4::look_at(
		Vec3::new(2.0, 3.0, 10.0),
		Vec3::new(0.0, 0.0, 0.0),
		Vec3::new(0.0, 1.0, 0.0),
	);
	let vp = proj * view;
	let inv_vp = vp.inverse();

	let world_pt = Vec3::new(-1.5, 2.25, -4.0);
	let clip = vp * Vec4::new_with(world_pt.x, world_pt.y, world_pt.z, 1.0);
	let ndc = Vec4::new_with(clip.x / clip.w, clip.y / clip.w, clip.z / clip.w, 1.0);
	let unproj = inv_vp * ndc;
	let recovered = Vec3::new(unproj.x / unproj.w, unproj.y / unproj.w, unproj.z / unproj.w);
	assert_vec3_approx_eq(recovered, world_pt, 1e-3, "unproject world point");
}

#[test]
fn quat_matches_mat4_handles_antipodal_slerp_and_180_deg_from_two_vectors() {
	let q = Quat::from_axis_angle(Vec3::new(0.3, -0.8, 0.5).normalize(), Rad::new(1.37));
	let v = Vec3::new(1.5, -2.0, 0.75);

	// Quat::rotate must match Transform::from_rotation(q).to_mat4()
	let via_quat = q.rotate(v);
	let m = Transform::from_rotation(q).to_mat4();
	let via_mat_v4 = m * Vec4::new_with(v.x, v.y, v.z, 0.0);
	let via_mat = Vec3::new(via_mat_v4.x, via_mat_v4.y, via_mat_v4.z);
	assert_vec3_approx_eq(via_quat, via_mat, 1e-5, "quat vs mat4 rotation");

	// Inverse undoes rotation
	let back = q.inverse().rotate(via_quat);
	assert_vec3_approx_eq(back, v, 1e-5, "quat inverse");

	// Antipodal slerp(q, -q, 0.5) must take the shortest path (same orientation, no NaN/flip)
	let neg_q = Quat::new(-q.x, -q.y, -q.z, -q.w);
	let mid = q.slerp(neg_q, 0.5);
	assert!(mid.is_normalized(1e-4), "slerp(q, -q, 0.5) must stay unit-length");
	assert_vec3_approx_eq(mid.rotate(v), via_quat, 1e-4, "antipodal slerp shortest path");

	// 180-degree opposite vectors (classic NaN/zero-axis edge case)
	let q180 = Quat::from_two_vectors(Vec3::new(1.0, 0.0, 0.0), Vec3::new(-1.0, 0.0, 0.0));
	assert!(q180.is_normalized(1e-4), "from_two_vectors 180deg must be normalized");
	assert_vec3_approx_eq(
		q180.rotate(Vec3::new(1.0, 0.0, 0.0)),
		Vec3::new(-1.0, 0.0, 0.0),
		1e-4,
		"180deg rotation",
	);

	// Parallel identical vectors
	let q0 = Quat::from_two_vectors(Vec3::new(0.0, 1.0, 0.0), Vec3::new(0.0, 1.0, 0.0));
	assert_vec3_approx_eq(q0.rotate(v), v, 1e-5, "0deg parallel vectors");
}

#[test]
fn transform_point_matches_to_mat4_and_inverse_undoes_uniform_transform() {
	let t = Transform::new(
		Vec3::new(-4.0, 2.5, 9.0),
		Quat::from_axis_angle(Vec3::new(0.0, 1.0, 0.0), Rad::new(std::f32::consts::FRAC_PI_3)),
		Vec3::new(2.0, 0.5, 3.0),
	);
	let p = Vec3::new(1.0, -3.0, 2.0);

	// Transform::transform_point must agree with to_mat4() even under non-uniform scale
	let via_fn = t.transform_point(p);
	let via_mat = t.to_mat4() * Vec4::new_with(p.x, p.y, p.z, 1.0);
	assert_vec3_approx_eq(
		via_fn,
		Vec3::new(via_mat.x, via_mat.y, via_mat.z),
		1e-4,
		"transform_point vs to_mat4 (non-uniform scale)",
	);

	// Uniform-scale transform inverse must roundtrip points cleanly
	let uniform_t = Transform::new(
		Vec3::new(5.0, -3.0, 2.0),
		Quat::from_axis_angle(Vec3::new(1.0, 1.0, 0.0).normalize(), Rad::new(0.9)),
		Vec3::new(2.5, 2.5, 2.5),
	);
	let transformed = uniform_t.transform_point(p);
	let roundtrip = uniform_t.inverse().transform_point(transformed);
	assert_vec3_approx_eq(roundtrip, p, 1e-4, "uniform transform inverse roundtrip");

	// Transform::looking_at points local -Z toward target
	let cam = Transform::from_translation(Vec3::new(0.0, 2.0, 5.0))
		.looking_at(Vec3::new(0.0, 2.0, 0.0), Vec3::new(0.0, 1.0, 0.0));
	let forward = cam.rotation.rotate(Vec3::new(0.0, 0.0, -1.0));
	assert_vec3_approx_eq(forward, Vec3::new(0.0, 0.0, -1.0), 1e-4, "looking_at forward -Z");
}

#[test]
fn transform_inverse_handles_non_uniform_scale_and_zero_scale_guard() {
	// Non-uniform scale + rotation + translation:
	// Transform::inverse() must produce inv_scale * (inv_rot * (-translation)),
	// so applying inverse to the origin recovers T^-1 * (0,0,0) = -S^-1 * R^-1 * t.
	let t = Transform::new(
		Vec3::new(4.0, -6.0, 8.0),
		Quat::from_axis_angle(Vec3::new(0.0, 0.0, 1.0), Rad::new(std::f32::consts::FRAC_PI_2)),
		Vec3::new(2.0, 4.0, 0.5),
	);
	let inv = t.inverse();

	// With 90 deg rotation around Z: R^-1 * (-4, 6, -8) = (6, 4, -8)
	// Then S^-1 * (6, 4, -8) = (6 / 2, 4 / 4, -8 / 0.5) = (3, 1, -16)
	assert_vec3_approx_eq(
		inv.translation,
		Vec3::new(3.0, 1.0, -16.0),
		1e-4,
		"non-uniform scale inverse translation",
	);

	// Zero-scale component must NOT produce NaN or Inf
	let degenerate = Transform::<f32>::new(
		Vec3::new(1.0, 2.0, 3.0),
		Quat::IDENTITY,
		Vec3::new(2.0, 0.0, -4.0),
	);
	let deg_inv = degenerate.inverse();
	assert!(deg_inv.scale.x.is_finite() && deg_inv.scale.y.is_finite() && deg_inv.scale.z.is_finite());
	assert!(deg_inv.translation.x.is_finite() && deg_inv.translation.y.is_finite() && deg_inv.translation.z.is_finite());
	assert_eq!(deg_inv.scale.y, 0.0);
	assert_eq!(deg_inv.translation.y, 0.0);
}
