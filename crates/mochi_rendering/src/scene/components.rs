// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::sync::Arc;

use mochi_ecs::{Component, Entity, LocalTransform, World};
use mochi_files::primitive::MeshSource;
use mochi_material::MaterialInstance;
use mochi_math::{Mat4x4, Transform, Vec3, Vec4};

use super::Mesh;


/// Marks the extra entities a [`Model`] spawns for its second and later submeshes. They are rebuilt from the model,
/// never saved.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct SubmeshPart;

/// Draws a mesh file or a built shape. The asset manager loads it and adds the [`MeshRenderer`]s (one per submesh)
/// and, for skinned models, the skeleton and animation player.
#[derive(Component, Clone, Debug, PartialEq)]
pub struct Model {
	pub mesh: MeshSource,
	/// Material per slot of the mesh; an empty or missing entry keeps the mesh's own material.
	#[reflect(asset = "material")]
	pub materials: Vec<String>,
	pub visible: bool,
	pub cast_shadows: bool,
	pub receive_shadows: bool,
}

impl Default for Model {
	fn default() -> Self {
		Self {
			mesh: MeshSource::default(),
			materials: Vec::new(),
			visible: true,
			cast_shadows: true,
			receive_shadows: true,
		}
	}
}

/// What the asset manager built the entity's renderers from; differs from the [`Model`] after it is edited.
#[derive(Clone, Debug, PartialEq)]
pub struct ModelState {
	pub mesh: MeshSource,
	pub materials: Vec<String>,
}

impl Model {
	pub fn new(mesh: MeshSource) -> Self {
		Self {
			mesh,
			..Self::default()
		}
	}

	pub fn with_materials(mut self, materials: impl IntoIterator<Item = impl Into<String>>) -> Self {
		self.materials = materials.into_iter().map(Into::into).collect();
		self
	}
}

#[derive(Component, Copy, Clone, Debug)]
pub struct Camera {
	#[reflect(range(1.0, 179.0))]
	pub fov_deg: f32,
	pub near: f32,
	pub far: f32,
	pub is_active: bool,
	#[reflect(color)]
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

#[derive(Component, Copy, Clone, Debug)]
pub struct DirectionalLight {
	#[reflect(color)]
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

#[derive(Component, Copy, Clone, Debug)]
pub struct PointLight {
	#[reflect(color)]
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

#[derive(Component, Copy, Clone, Debug)]
pub struct SpotLight {
	#[reflect(color)]
	pub color: Vec3<f32>,
	pub intensity: f32,
	pub radius: f32,
	#[reflect(range(0.0, 90.0))]
	pub inner_cone_angle_deg: f32,
	#[reflect(range(0.0, 90.0))]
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

/// A mesh drawn with a material, added by the asset manager from a [`Model`].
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

	/// The material of this entity alone, copied from the shared one the first time.
	pub fn own_material(&mut self) -> &MaterialInstance {
		if !self.material.is_own() {
			self.material = self.material.to_own();
		}
		&self.material
	}
}

impl Clone for MeshRenderer {
	fn clone(&self) -> Self {
		Self {
			mesh: Arc::clone(&self.mesh),
			material: if self.material.is_own() { self.material.to_own() } else { Arc::clone(&self.material) },
			..*self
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
