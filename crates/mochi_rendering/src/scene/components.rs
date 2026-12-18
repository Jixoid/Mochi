// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::sync::Arc;

use mochi_ecs::{Entity, LocalTransform, World};
use mochi_material::MaterialInstance;
use mochi_math::{Mat4x4, Transform, Vec3, Vec4};

use super::Mesh;


/// Extra submesh of a multi-submesh model, spawned as a child of the entity that owns the model.
/// It carries only rendering/skinning state; the owner holds every other component.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct SubmeshPart;

#[derive(Copy, Clone, Debug)]
pub struct Camera {
	pub fov_deg: f32,
	pub near: f32,
	pub far: f32,
	pub is_active: bool,
	pub clear_color: Vec4<f32>,
}

impl Default for Camera {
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

impl Camera {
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
pub struct DirectionalLight {
	pub color: Vec3<f32>,
	pub intensity: f32,
	pub direction: Vec3<f32>,
	pub cast_shadows: bool,
}

impl Default for DirectionalLight {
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
pub struct PointLight {
	pub color: Vec3<f32>,
	pub intensity: f32,
	pub radius: f32,
	pub cast_shadows: bool,
}

impl Default for PointLight {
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
pub struct SpotLight {
	pub color: Vec3<f32>,
	pub intensity: f32,
	pub radius: f32,
	pub inner_cone_angle_deg: f32,
	pub outer_cone_angle_deg: f32,
	pub cast_shadows: bool,
}

impl Default for SpotLight {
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

pub struct MeshRenderer {
	pub mesh: Arc<Mesh>,
	pub material: Arc<MaterialInstance>,
	pub cast_shadows: bool,
	pub receive_shadows: bool,
	pub is_visible: bool,
}

impl MeshRenderer {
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


/// The first active camera, with its local transform.
pub fn active_camera(world: &World) -> Option<(Entity, LocalTransform, Camera)> {
	world
		.query::<(&LocalTransform, &Camera)>()
		.iter()
		.find(|(_, (_, camera))| camera.is_active)
		.map(|(e, (t, c))| (e, *t, *c))
}
