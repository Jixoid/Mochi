// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın

//! Engine-side physics. Entities describe physics with plain components ([`RigidBody`], colliders, joints,
//! [`CharacterController`]); [`Physics`] owns the backend world and keeps it in step with them.


mod body;
mod character;
mod collider;
mod joint;
mod physics;


pub use body::{AxisLock, BodyKind, PhysicsSettings, RigidBody};
pub use character::CharacterController;
pub use collider::{BoxCollider, CapsuleCollider, ColliderMaterial, CollisionLayers, CylinderCollider, SphereCollider, TilemapCollider, TilemapColliderShapes};
pub use joint::{DistanceJoint, FixedJoint, HingeJoint, SpringJoint};
pub use mochi_phi::{BodyHandle, ColliderHandle, ColliderShape, JointHandle, ONE_WAY_LAYER, PhysicsConfig, PhysicsEvent, PhysicsWorld};
pub use physics::Physics;


/// Registers the components defined in this crate.
pub fn register(registry: &mut mochi_ecs::ComponentRegistry) {
	registry.register::<PhysicsSettings>();
	registry.register::<RigidBody>();
	registry.register::<BoxCollider>();
	registry.register::<SphereCollider>();
	registry.register::<CapsuleCollider>();
	registry.register::<CylinderCollider>();
	registry.register::<TilemapCollider>();
	registry.register::<FixedJoint>();
	registry.register::<HingeJoint>();
	registry.register::<DistanceJoint>();
	registry.register::<SpringJoint>();
	registry.register::<CharacterController>();
}
