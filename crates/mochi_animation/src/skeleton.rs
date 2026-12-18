// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use mochi_ecs::World;
use mochi_math::Mat3x4;

use crate::{AnimationPlayer, AnimatorState, InverseKinematics};


/// The joint matrices of a skinned mesh, written by [`AnimatorState`] or [`AnimationPlayer`] and read by the renderer.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Skeleton {
	pub joint_matrices: Vec<Mat3x4<f32>>,
}

impl Skeleton {
	pub fn new(joint_count: usize) -> Self {
		Self {
			joint_matrices: vec![Mat3x4::IDENTITY; joint_count],
		}
	}

	pub fn from_matrices(matrices: Vec<Mat3x4<f32>>) -> Self {
		Self { joint_matrices: matrices }
	}
}


/// Advances every animator and clip player and writes their entity's [`Skeleton`].
pub fn update_animations(world: &mut World, dt: f32) {
	for (_entity, (animator, skeleton, ik)) in world.query_mut::<(&mut AnimatorState, &mut Skeleton, Option<&InverseKinematics>)>() {
		animator.evaluate(dt, skeleton, ik);
	}
	for (_entity, (player, skeleton, ik)) in world
		.query_mut::<(&mut AnimationPlayer, &mut Skeleton, Option<&InverseKinematics>)>()
		.without::<&AnimatorState>()
	{
		player.evaluate_with_ik(dt, skeleton, ik);
	}
}
