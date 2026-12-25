// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::ops::{Deref, DerefMut};

use mochi_math::{Mat4x4, Transform, Vec3};

use crate::Component;


/// Position, rotation and scale relative to the parent entity (relative to the world for a root entity).
///
/// This is the transform that scenes store and that scripts, physics sync and the editor write. The engine turns it
/// into a [`WorldTransform`] every frame; read that one when you need where the entity actually is.
#[derive(Component, Copy, Clone, Debug, PartialEq)]
#[component(name = "Transform", category = "General")]
pub struct LocalTransform(pub Transform<f32>);

impl Default for LocalTransform {
	fn default() -> Self {
		Self(Transform::IDENTITY)
	}
}

impl Deref for LocalTransform {
	type Target = Transform<f32>;

	fn deref(&self) -> &Self::Target {
		&self.0
	}
}

impl DerefMut for LocalTransform {
	fn deref_mut(&mut self) -> &mut Self::Target {
		&mut self.0
	}
}

impl From<Transform<f32>> for LocalTransform {
	fn from(t: Transform<f32>) -> Self {
		Self(t)
	}
}

impl LocalTransform {
	pub fn new(translation: Vec3<f32>) -> Self {
		Self(Transform::from_translation(translation))
	}

	pub fn matrix(&self) -> Mat4x4<f32> {
		self.0.to_mat4()
	}

	pub fn to_array(&self) -> [f32; 16] {
		self.0.to_mat4().to_array()
	}
}


/// The entity's final placement in the world: its [`LocalTransform`] multiplied by every ancestor's.
///
/// Derived data, never saved or edited: [`crate::propagate_transforms`] rewrites it from the local transforms each
/// frame, so rendering, audio and physics can read a world matrix without walking the hierarchy themselves.
/// Writes to it are lost on the next propagation; change the [`LocalTransform`] instead.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct WorldTransform(pub Mat4x4<f32>);

impl Default for WorldTransform {
	fn default() -> Self {
		Self(Mat4x4::IDENTITY)
	}
}

impl WorldTransform {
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
