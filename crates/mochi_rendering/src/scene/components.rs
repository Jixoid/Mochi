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
use mochi_reflect::Reflect;

use super::Mesh;


/// Marks the extra entities a [`Model`] spawns for its second and later submeshes. They are rebuilt from the model,
/// never saved.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct SubmeshPart;

/// Draws a mesh file or a built shape. The asset manager loads it and adds the [`MeshRenderer`]s (one per submesh)
/// and, for skinned models, the skeleton and animation player.
#[derive(Component, Clone, Debug, PartialEq)]
#[component(category = "Rendering")]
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

#[derive(Reflect, Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum Projection {
	#[default]
	Perspective,
	/// Things keep their size at any distance, for 2D games and isometric views.
	Orthographic,
}

/// Shows the scene from where the entity is, along its -Z axis.
#[derive(Component, Copy, Clone, Debug)]
#[component(category = "Rendering")]
pub struct Camera {
	pub projection: Projection,
	/// Vertical angle of view of a perspective camera.
	#[reflect(range(1.0, 179.0))]
	pub fov_deg: f32,
	/// How many world units an orthographic camera shows from the bottom to the top of the screen.
	#[reflect(range(0.001, 100000.0))]
	pub ortho_height: f32,
	/// Must be above 0 with either projection.
	pub near: f32,
	pub far: f32,
	pub is_active: bool,
	#[reflect(color)]
	pub clear_color: Vec4<f32>,
}

impl Default for Camera {
	fn default() -> Self {
		Self {
			projection: Projection::Perspective,
			fov_deg: 60.0,
			ortho_height: 10.0,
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
			..Self::default()
		}
	}

	pub fn orthographic(ortho_height: f32, near: f32, far: f32) -> Self {
		Self {
			projection: Projection::Orthographic,
			ortho_height,
			near,
			far,
			..Self::default()
		}
	}

	pub fn is_orthographic(&self) -> bool {
		self.projection == Projection::Orthographic
	}

	pub fn view_matrix(&self, transform: &Transform<f32>) -> Mat4x4<f32> {
		let eye = transform.translation;
		let forward = transform.rotation * Vec3::new(0.0, 0.0, -1.0);
		let up = transform.rotation * Vec3::new(0.0, 1.0, 0.0);
		Mat4x4::look_at(eye, eye + forward, up)
	}

	pub fn projection_matrix(&self, aspect: f32) -> Mat4x4<f32> {
		match self.projection {
			Projection::Perspective => Mat4x4::perspective(self.fov_deg, aspect, self.near, self.far),
			Projection::Orthographic => {
				let h = self.half_height_at(self.near);
				let w = h * aspect;
				Mat4x4::orthographic(-w, w, -h, h, self.near, self.far)
			}
		}
	}

	/// Half the height of what the camera sees `depth` units in front of it.
	pub fn half_height_at(&self, depth: f32) -> f32 {
		match self.projection {
			Projection::Perspective => depth * (self.fov_deg.to_radians() * 0.5).tan(),
			Projection::Orthographic => self.ortho_height.max(1e-3) * 0.5,
		}
	}

	/// The ray under a point of the screen: where it starts, on the camera's plane, and its direction. `x` and `y` go
	/// from 0 to 1, from the top left.
	pub fn screen_ray(&self, transform: &Transform<f32>, aspect: f32, x: f32, y: f32) -> (Vec3<f32>, Vec3<f32>) {
		let (ndc_x, ndc_y) = (x * 2.0 - 1.0, 1.0 - y * 2.0);
		let forward = transform.rotation * Vec3::new(0.0, 0.0, -1.0);
		let half_h = self.half_height_at(1.0);
		let offset = transform.rotation * Vec3::new(ndc_x * half_h * aspect, ndc_y * half_h, 0.0);
		match self.projection {
			Projection::Perspective => (transform.translation, (forward + offset).normalize()),
			Projection::Orthographic => (transform.translation + offset, forward),
		}
	}
}

/// Light from far away that falls the same way everywhere, like the sun.
#[derive(Component, Copy, Clone, Debug)]
#[component(category = "Lights")]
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

/// Light in all directions from one place, like a bulb.
#[derive(Component, Copy, Clone, Debug)]
#[component(category = "Lights")]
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

/// A cone of light, like a torch.
#[derive(Component, Copy, Clone, Debug)]
#[component(category = "Lights")]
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


/// The first active camera that draws into the window, with its local transform.
pub fn active_camera(world: &World) -> Option<(Entity, LocalTransform, Camera)> {
	world
		.query::<(&LocalTransform, &Camera)>()
		.without::<&super::SubViewport>()
		.iter()
		.find(|(_, (_, camera))| camera.is_active)
		.map(|(e, (t, c))| (e, *t, *c))
}


#[cfg(test)]
mod tests {
	use super::*;

	fn project(camera: &Camera, tf: &Transform<f32>, aspect: f32, p: Vec3<f32>) -> (f32, f32, f32) {
		let clip = camera.projection_matrix(aspect) * camera.view_matrix(tf) * Vec4::new_with(p.x, p.y, p.z, 1.0);
		(clip.x / clip.w * 0.5 + 0.5, 0.5 - clip.y / clip.w * 0.5, clip.z / clip.w)
	}

	#[test]
	fn screen_ray_meets_what_the_camera_shows_there() {
		let tf = Transform::from_translation(Vec3::new(3.0, -2.0, 10.0));
		for camera in [Camera::default(), Camera::orthographic(8.0, 0.1, 100.0)] {
			let (from, dir) = camera.screen_ray(&tf, 1.5, 0.2, 0.7);
			for t in [1.0, 25.0] {
				let (x, y, _) = project(&camera, &tf, 1.5, from + dir * t);
				assert!((x - 0.2).abs() < 1e-3 && (y - 0.7).abs() < 1e-3, "{:?} at {t}: {x} {y}", camera.projection);
			}
		}
	}

	#[test]
	fn orthographic_camera_shows_its_height() {
		let camera = Camera::orthographic(8.0, 1.0, 21.0);
		let tf = Transform::from_translation(Vec3::new(0.0, 0.0, 11.0));
		let (_, top, depth) = project(&camera, &tf, 2.0, Vec3::new(0.0, 4.0, 0.0));
		let (right, _, _) = project(&camera, &tf, 2.0, Vec3::new(8.0, 0.0, 0.0));
		assert!(top.abs() < 1e-5 && (right - 1.0).abs() < 1e-5);
		assert!((depth - 0.5).abs() < 1e-5);
	}
}
