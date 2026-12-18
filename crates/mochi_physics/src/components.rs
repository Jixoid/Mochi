// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use mochi_math::Vec3;
use mochi_phi::{BodyDef, BodyHandle, ColliderDef, ColliderHandle, JointHandle};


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

/// How a [`JointComponent`] connects its two bodies.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum JointKind {
	Spring {
		rest_length: f32,
		stiffness: f32,
		damping: f32,
	},
	Distance {
		target_distance: f32,
		stiffness: f32,
		damping: f32,
	},
	Fixed,
	Revolute {
		local_axis_a: [f32; 3],
		local_axis_b: [f32; 3],
		enable_limits: bool,
		lower_angle_rad: f32,
		upper_angle_rad: f32,
	},
}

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
