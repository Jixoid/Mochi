// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use mochi_ecs::{Component, EntityId};
use mochi_math::Vec3;


/// Welds this entity's body to the target's body.
#[derive(Component, Copy, Clone, Debug, Default, PartialEq)]
#[component(category = "Physics")]
pub struct FixedJoint {
	pub target: Option<EntityId>,
	/// Attachment point in this entity's local space.
	pub anchor: Vec3<f32>,
	/// Attachment point in the target's local space.
	pub target_anchor: Vec3<f32>,
}

/// Lets the two bodies turn around one axis only, like a door hinge.
#[derive(Component, Copy, Clone, Debug, PartialEq)]
#[component(category = "Physics")]
pub struct HingeJoint {
	pub target: Option<EntityId>,
	pub anchor: Vec3<f32>,
	pub target_anchor: Vec3<f32>,
	/// Hinge axis in this entity's local space.
	pub axis: Vec3<f32>,
	/// Hinge axis in the target's local space.
	pub target_axis: Vec3<f32>,
	pub limits: bool,
	#[reflect(range(-180.0, 180.0))]
	pub lower_angle_deg: f32,
	#[reflect(range(-180.0, 180.0))]
	pub upper_angle_deg: f32,
}

impl Default for HingeJoint {
	fn default() -> Self {
		Self {
			target: None,
			anchor: Vec3::ZERO,
			target_anchor: Vec3::ZERO,
			axis: Vec3::new(0.0, 1.0, 0.0),
			target_axis: Vec3::new(0.0, 1.0, 0.0),
			limits: false,
			lower_angle_deg: 0.0,
			upper_angle_deg: 0.0,
		}
	}
}

/// Keeps the anchors `distance` apart, like a rod (or a soft rope with low stiffness).
#[derive(Component, Copy, Clone, Debug, PartialEq)]
#[component(category = "Physics")]
pub struct DistanceJoint {
	pub target: Option<EntityId>,
	pub anchor: Vec3<f32>,
	pub target_anchor: Vec3<f32>,
	pub distance: f32,
	pub stiffness: f32,
	pub damping: f32,
}

impl Default for DistanceJoint {
	fn default() -> Self {
		Self {
			target: None,
			anchor: Vec3::ZERO,
			target_anchor: Vec3::ZERO,
			distance: 1.0,
			stiffness: 1.0,
			damping: 0.1,
		}
	}
}

/// Pulls the anchors toward `rest_length` apart with a damped spring.
#[derive(Component, Copy, Clone, Debug, PartialEq)]
#[component(category = "Physics")]
pub struct SpringJoint {
	pub target: Option<EntityId>,
	pub anchor: Vec3<f32>,
	pub target_anchor: Vec3<f32>,
	pub rest_length: f32,
	pub stiffness: f32,
	pub damping: f32,
}

impl Default for SpringJoint {
	fn default() -> Self {
		Self {
			target: None,
			anchor: Vec3::ZERO,
			target_anchor: Vec3::ZERO,
			rest_length: 1.0,
			stiffness: 100.0,
			damping: 5.0,
		}
	}
}
