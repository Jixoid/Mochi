// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use mochi_material::PassKind;
use mochi_math::{AABB, Mat4x4, Quat, Rad, Transform, Vec3};
use mochi_rendering::{DrawClass, Frustum, RenderQueue};
use mochi_scene::TransformComponent;


#[test]
fn sort_key_preserves_pass_priority_and_opaque_vs_transparent_depth_order() {
	// Pass ordering: DepthPrepass < ShadowCaster < Opaque < Masked < Transparent ForwardLit
	let k_depth = RenderQueue::build_sort_key(PassKind::DepthPrepass, 0, 1, 1, 0, 10.0, DrawClass::Opaque);
	let k_shadow = RenderQueue::build_sort_key(PassKind::ShadowCaster, 0, 1, 1, 0, 10.0, DrawClass::Opaque);
	let k_opaque = RenderQueue::build_sort_key(PassKind::ForwardLit, 0, 1, 1, 0, 10.0, DrawClass::Opaque);
	let k_trans = RenderQueue::build_sort_key(PassKind::ForwardLit, 0, 1, 1, 0, 10.0, DrawClass::Transparent);
	let k_masked = RenderQueue::build_sort_key(PassKind::ForwardLit, 0, 1, 1, 0, 10.0, DrawClass::Masked);
	assert!(k_depth < k_shadow && k_shadow < k_opaque && k_opaque < k_masked && k_masked < k_trans);

	// Signed render_priority ordering (-100 < 0 < +100)
	let k_neg = RenderQueue::build_sort_key(PassKind::ForwardLit, -100, 1, 1, 0, 5.0, DrawClass::Opaque);
	let k_zero = RenderQueue::build_sort_key(PassKind::ForwardLit, 0, 1, 1, 0, 5.0, DrawClass::Opaque);
	let k_pos = RenderQueue::build_sort_key(PassKind::ForwardLit, 100, 1, 1, 0, 5.0, DrawClass::Opaque);
	assert!(k_neg < k_zero && k_zero < k_pos);

	// Opaque sorts Front-to-Back (closer depth first for Early-Z)
	let k_near_opaque = RenderQueue::build_sort_key(PassKind::ForwardLit, 0, 1, 1, 0, 5.0, DrawClass::Opaque);
	let k_far_opaque = RenderQueue::build_sort_key(PassKind::ForwardLit, 0, 1, 1, 0, 50.0, DrawClass::Opaque);
	assert!(k_near_opaque < k_far_opaque, "opaque objects must sort front-to-back");

	// Transparent sorts Back-to-Front (farther depth first for alpha blending)
	let k_near_trans = RenderQueue::build_sort_key(PassKind::ForwardLit, 0, 1, 1, 0, 5.0, DrawClass::Transparent);
	let k_far_trans = RenderQueue::build_sort_key(PassKind::ForwardLit, 0, 1, 1, 0, 50.0, DrawClass::Transparent);
	assert!(k_far_trans < k_near_trans, "transparent objects must sort back-to-front");
}

#[test]
fn opaque_sort_key_groups_equal_meshes_before_depth() {
	let mesh_a_far = RenderQueue::build_sort_key(PassKind::ForwardLit, 0, 1, 1, 3, 900.0, DrawClass::Opaque);
	let mesh_b_near = RenderQueue::build_sort_key(PassKind::ForwardLit, 0, 1, 1, 4, 1.0, DrawClass::Opaque);
	assert!(mesh_a_far < mesh_b_near);

	let other_material = RenderQueue::build_sort_key(PassKind::ForwardLit, 0, 1, 2, 3, 1.0, DrawClass::Opaque);
	assert!(mesh_b_near < other_material, "material still dominates the mesh id");

	let trans_a = RenderQueue::build_sort_key(PassKind::ForwardLit, 0, 1, 1, 3, 5.0, DrawClass::Transparent);
	let trans_b = RenderQueue::build_sort_key(PassKind::ForwardLit, 0, 1, 1, 4, 5.0, DrawClass::Transparent);
	assert_eq!(trans_a, trans_b, "transparent ordering ignores the mesh id");
}

#[test]
fn frustum_handles_rotated_scaled_aabbs_and_non_identity_camera_views() {
	// Camera at (10, 5, 10) looking at origin
	let view = Mat4x4::look_at(Vec3::new(10.0, 5.0, 10.0), Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 1.0, 0.0));
	let proj = Mat4x4::perspective(60.0f32, 16.0 / 9.0, 0.1, 100.0);
	let vp = (proj * view).to_array();
	let frustum = Frustum::from_view_proj(&vp);

	let unit = AABB::new(Vec3::new(-0.5, -0.5, -0.5), Vec3::new(0.5, 0.5, 0.5));

	// Object at origin (directly at camera look-at target) must be visible
	let at_origin = TransformComponent(Transform::IDENTITY).to_array();
	assert!(frustum.intersects_transformed_aabb(&unit, &at_origin));

	// Object behind camera at (20, 10, 20) must be culled
	let behind_cam = TransformComponent(Transform::from_translation(Vec3::new(20.0, 10.0, 20.0))).to_array();
	assert!(!frustum.intersects_transformed_aabb(&unit, &behind_cam));

	// Long rotated bar whose center is outside the frustum at (-30, 0, 0),
	// but scaled 80x along X so one end reaches into the origin -> MUST NOT be culled!
	let long_bar = TransformComponent(Transform::new(
		Vec3::new(-30.0, 0.0, 0.0),
		Quat::from_rotation_y(Rad::new(0.25)),
		Vec3::new(80.0, 1.0, 1.0),
	))
	.to_array();
	assert!(
		frustum.intersects_transformed_aabb(&unit, &long_bar),
		"scaled/rotated AABB poking into frustum must not be culled"
	);
}
