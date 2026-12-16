// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::collections::HashMap;
use std::ops::{Deref, DerefMut};
use std::sync::Arc;
use mochi_material::MaterialInstance;
use crate::mesh::Mesh;
use mochi_math::{Mat3x4, Mat4x4, Transform, Vec3, Vec4};
pub use mochi_phi::{BodyDef, BodyHandle, BodyType, ColliderDef, ColliderHandle, ColliderShape, JointHandle, PhysicsMaterial, SpringJointDef};


#[derive(Copy, Clone, Debug, PartialEq)]
pub struct TransformComponent(pub Transform<f32>);

impl Default for TransformComponent {
	fn default() -> Self {
		Self(Transform::IDENTITY)
	}
}

impl Deref for TransformComponent {
	type Target = Transform<f32>;

	fn deref(&self) -> &Self::Target {
		&self.0
	}
}

impl DerefMut for TransformComponent {
	fn deref_mut(&mut self) -> &mut Self::Target {
		&mut self.0
	}
}

impl TransformComponent {
	pub fn new(translation: Vec3<f32>) -> Self {
		let mut t = Transform::IDENTITY;
		t.translation = translation;
		Self(t)
	}

	pub fn matrix(&self) -> Mat4x4<f32> {
		self.0.to_mat4()
	}

	pub fn to_array(&self) -> [f32; 16] {
		self.0.to_mat4().to_array()
	}
}

/// World-space transform computed from the entity's local [`TransformComponent`]
/// and its ancestor hierarchy via [`crate::Scene::propagate_transforms`].
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct GlobalTransformComponent(pub Mat4x4<f32>);

impl Default for GlobalTransformComponent {
	fn default() -> Self {
		Self(Mat4x4::IDENTITY)
	}
}

impl GlobalTransformComponent {
	pub fn from_transform(t: &Transform<f32>) -> Self {
		Self(t.to_mat4())
	}

	pub fn matrix(&self) -> Mat4x4<f32> {
		self.0
	}

	pub fn to_array(&self) -> [f32; 16] {
		self.0.to_array()
	}

	pub fn translation(&self) -> Vec3<f32> {
		Vec3::new(self.0.rows[0].w, self.0.rows[1].w, self.0.rows[2].w)
	}
}

/// Extra submesh of a multi-submesh model, spawned as a child of the entity that owns the model.
/// It carries only rendering/skinning state; the owner holds every other component.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct SubmeshPart;

/// Links an entity to its parent in the scene hierarchy.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct Parent(pub hecs::Entity);

/// Ordered list of child entities owned by a parent in the scene hierarchy.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Children(pub Vec<hecs::Entity>);

impl Children {
	pub fn as_slice(&self) -> &[hecs::Entity] {
		&self.0
	}
}

#[derive(Copy, Clone, Debug)]
pub struct CameraComponent {
	pub fov_deg: f32,
	pub near: f32,
	pub far: f32,
	pub is_active: bool,
	pub clear_color: Vec4<f32>,
}

impl Default for CameraComponent {
	fn default() -> Self {
		Self {
			fov_deg: 60.0,
			near: 0.1,
			far: 1000.0,
			is_active: true,
			clear_color: Vec4::new_with(0.1, 0.15, 0.25, 1.0),
		}
	}
}

impl CameraComponent {
	pub fn new(fov_deg: f32, near: f32, far: f32) -> Self {
		Self {
			fov_deg,
			near,
			far,
			is_active: true,
			clear_color: Vec4::new_with(0.1, 0.15, 0.25, 1.0),
		}
	}

	pub fn view_matrix(&self, transform: &Transform<f32>) -> Mat4x4<f32> {
		let eye = transform.translation;
		let forward = transform.rotation * Vec3::new(0.0, 0.0, -1.0);
		let up = transform.rotation * Vec3::new(0.0, 1.0, 0.0);
		Mat4x4::look_at(eye, eye + forward, up)
	}

	pub fn projection_matrix(&self, aspect: f32) -> Mat4x4<f32> {
		Mat4x4::perspective(self.fov_deg, aspect, self.near, self.far)
	}
}

#[derive(Copy, Clone, Debug)]
pub struct DirectionalLightComponent {
	pub color: Vec3<f32>,
	pub intensity: f32,
	pub direction: Vec3<f32>,
	pub cast_shadows: bool,
}

impl Default for DirectionalLightComponent {
	fn default() -> Self {
		Self {
			color: Vec3::ONE,
			intensity: 1.0,
			direction: Vec3::new(0.5, -1.0, 0.5).normalize(),
			cast_shadows: true,
		}
	}
}

#[derive(Copy, Clone, Debug)]
pub struct PointLightComponent {
	pub color: Vec3<f32>,
	pub intensity: f32,
	pub radius: f32,
	pub cast_shadows: bool,
}

impl Default for PointLightComponent {
	fn default() -> Self {
		Self {
			color: Vec3::ONE,
			intensity: 1.0,
			radius: 10.0,
			cast_shadows: false,
		}
	}
}

#[derive(Copy, Clone, Debug)]
pub struct SpotLightComponent {
	pub color: Vec3<f32>,
	pub intensity: f32,
	pub radius: f32,
	pub inner_cone_angle_deg: f32,
	pub outer_cone_angle_deg: f32,
	pub cast_shadows: bool,
}

impl Default for SpotLightComponent {
	fn default() -> Self {
		Self {
			color: Vec3::ONE,
			intensity: 1.0,
			radius: 10.0,
			inner_cone_angle_deg: 25.0,
			outer_cone_angle_deg: 35.0,
			cast_shadows: true,
		}
	}
}

pub struct MeshRendererComponent {
	pub mesh: Arc<Mesh>,
	pub material: Arc<MaterialInstance>,
	pub cast_shadows: bool,
	pub receive_shadows: bool,
	pub is_visible: bool,
}

impl MeshRendererComponent {
	pub fn new(mesh: Arc<Mesh>, material: Arc<MaterialInstance>) -> Self {
		Self {
			mesh,
			material,
			cast_shadows: true,
			receive_shadows: true,
			is_visible: true,
		}
	}
}

const JOINT_BUFFER_FRAMES: usize = 2;

pub struct SkeletonComponent {
	pub joint_matrices: Vec<Mat3x4<f32>>,
	pub joint_buffers: [Option<Box<dyn mochi_rhi::Buffer>>; JOINT_BUFFER_FRAMES],
	active_joint_frame: usize,
}

impl SkeletonComponent {
	pub fn new(joint_count: usize) -> Self {
		Self {
			joint_matrices: vec![Mat3x4::IDENTITY; joint_count],
			joint_buffers: [None, None],
			active_joint_frame: 0,
		}
	}

	pub fn from_matrices(matrices: Vec<Mat3x4<f32>>) -> Self {
		Self {
			joint_matrices: matrices,
			joint_buffers: [None, None],
			active_joint_frame: 0,
		}
	}

	pub fn update_gpu(&mut self, alloc: &dyn mochi_rhi::Allocator, uploader: &dyn mochi_rhi::Uploader, frame_index: usize) {
		if self.joint_matrices.is_empty() {
			return;
		}

		let slot = frame_index % JOINT_BUFFER_FRAMES;
		self.active_joint_frame = slot;
		let byte_size = (self.joint_matrices.len() * std::mem::size_of::<Mat3x4<f32>>()) as u64;

		let needs_realloc = match &self.joint_buffers[slot] {
			Some(buf) => buf.size() < byte_size,
			None => true,
		};

		if needs_realloc {
			self.joint_buffers[slot] = Some(
				mochi_rhi::BufferBuilder::new(byte_size.max(256))
					.usage(mochi_rhi::BufferUsage::StorageBuffer | mochi_rhi::BufferUsage::DeviceAddress)
					.create(mochi_rhi::AllocationCreate::Mapped)
					.location(mochi_rhi::AllocationLocation::Auto)
					.build(alloc),
			);
		}

		if let Some(buf) = &mut self.joint_buffers[slot] {
			let bytes = unsafe {
				std::slice::from_raw_parts(
					self.joint_matrices.as_ptr() as *const u8,
					self.joint_matrices.len() * std::mem::size_of::<Mat3x4<f32>>(),
				)
			};
			mochi_rhi::UploadBufferBuilder::new(buf.as_mut(), bytes)
				.time(mochi_rhi::TransferTime::Now)
				.upload(uploader);
		}
	}

	pub fn joint_buffer_address(&self) -> u64 {
		self.joint_buffers[self.active_joint_frame]
			.as_ref()
			.map_or(0, |b| b.address())
	}
}

#[derive(Clone, Debug, PartialEq)]
pub struct RigidBodyComponent {
	pub def: BodyDef,
	pub handle: BodyHandle,
}

impl Default for RigidBodyComponent {
	fn default() -> Self {
		Self {
			def: BodyDef::default(),
			handle: BodyHandle::INVALID,
		}
	}
}

impl RigidBodyComponent {
	pub fn new(def: BodyDef) -> Self {
		Self {
			def,
			handle: BodyHandle::INVALID,
		}
	}

	pub fn dynamic() -> Self {
		Self::new(BodyDef::dynamic())
	}

	pub fn static_body() -> Self {
		Self::new(BodyDef::static_body())
	}

	pub fn kinematic() -> Self {
		Self::new(BodyDef::kinematic())
	}
}

#[derive(Clone, Debug, PartialEq)]
pub struct ColliderComponent {
	pub def: ColliderDef,
	pub handle: ColliderHandle,
}

impl Default for ColliderComponent {
	fn default() -> Self {
		Self {
			def: ColliderDef::default(),
			handle: ColliderHandle::INVALID,
		}
	}
}

impl ColliderComponent {
	pub fn new(def: ColliderDef) -> Self {
		Self {
			def,
			handle: ColliderHandle::INVALID,
		}
	}
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct NameComponent(pub String);

impl NameComponent {
	pub fn new(name: impl Into<String>) -> Self {
		Self(name.into())
	}
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct TagComponent(pub String);

impl TagComponent {
	pub fn new(tag: impl Into<String>) -> Self {
		Self(tag.into())
	}
}

/// Per-entity key-value numeric variables (e.g., `"hp"`, `"damage"`, `"team"`)
/// accessible from scripts without coupling entities via global variables.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ScriptVarsComponent {
	pub vars: HashMap<String, f32>,
}

impl ScriptVarsComponent {
	pub fn new() -> Self {
		Self { vars: HashMap::new() }
	}

	pub fn get(&self, key: &str) -> Option<f32> {
		self.vars.get(key).copied()
	}

	pub fn set(&mut self, key: impl Into<String>, value: f32) {
		self.vars.insert(key.into(), value);
	}
}

pub use mochi_files::mscene::JointKind;

#[derive(Clone, Debug, PartialEq)]
pub struct JointComponent {
	pub target_entity_name: String,
	pub local_anchor_a: Vec3<f32>,
	pub local_anchor_b: Vec3<f32>,
	pub kind: JointKind,
	pub handle: JointHandle,
}

impl JointComponent {
	pub fn new(target_entity_name: impl Into<String>, kind: JointKind) -> Self {
		Self {
			target_entity_name: target_entity_name.into(),
			local_anchor_a: Vec3::ZERO,
			local_anchor_b: Vec3::ZERO,
			kind,
			handle: JointHandle::INVALID,
		}
	}

	pub fn with_anchors(mut self, anchor_a: Vec3<f32>, anchor_b: Vec3<f32>) -> Self {
		self.local_anchor_a = anchor_a;
		self.local_anchor_b = anchor_b;
		self
	}
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct JointsComponent {
	pub joints: Vec<JointComponent>,
}

impl JointsComponent {
	pub fn new(joints: Vec<JointComponent>) -> Self {
		Self { joints }
	}

	pub fn single(joint: JointComponent) -> Self {
		Self { joints: vec![joint] }
	}
}
