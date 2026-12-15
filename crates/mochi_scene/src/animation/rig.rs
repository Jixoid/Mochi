// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use mochi_math::{Mat4x4, Quat, Vec3, Vec4};


#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum AnimChannelPath {
	Translation,
	Rotation,
	Scale,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum AnimInterpolation {
	Linear,
	Step,
	CubicSpline,
}

#[derive(Clone, Debug)]
pub struct AnimationChannel {
	pub node_index: usize,
	pub path: AnimChannelPath,
	pub interpolation: AnimInterpolation,
	pub timestamps: Vec<f32>,
	pub values: Vec<f32>,
}

#[derive(Clone, Debug)]
pub struct AnimationClip {
	pub name: String,
	pub duration: f32,
	pub channels: Vec<AnimationChannel>,
}

#[derive(Clone, Debug)]
pub struct RigNode {
	pub name: String,
	pub parent: Option<usize>,
	pub translation: Vec3<f32>,
	pub rotation: Quat<f32>,
	pub scale: Vec3<f32>,
}

#[derive(Clone, Debug)]
pub struct RigSkin {
	pub name: String,
	pub joint_node_indices: Vec<usize>,
	pub inverse_bind_matrices: Vec<Mat4x4<f32>>,
}

/// Shared, immutable skeletal rig and animation clip library for a cooked model.
#[derive(Clone, Debug)]
pub struct SkeletonRig {
	pub nodes: Vec<RigNode>,
	pub topo_order: Vec<usize>,
	pub skins: Vec<RigSkin>,
	pub clips: Vec<AnimationClip>,
}

impl SkeletonRig {
	pub fn new(nodes: Vec<RigNode>, skins: Vec<RigSkin>, clips: Vec<AnimationClip>) -> Self {
		let topo_order = build_topo_order(&nodes);
		Self {
			nodes,
			topo_order,
			skins,
			clips,
		}
	}

	pub fn find_clip(&self, name_query: &str) -> Option<usize> {
		let q = name_query.to_ascii_lowercase();
		// Prefer exact match first, then suffix/substring match (e.g. "Walk" matches "CharacterArmature|Walk").
		if let Some(idx) = self.clips.iter().position(|c| c.name.to_ascii_lowercase() == q) {
			return Some(idx);
		}
		if let Some(idx) = self
			.clips
			.iter()
			.position(|c| c.name.to_ascii_lowercase().ends_with(&format!("|{q}")))
		{
			return Some(idx);
		}
		self.clips.iter().position(|c| c.name.to_ascii_lowercase().contains(&q))
	}
}

fn build_topo_order(nodes: &[RigNode]) -> Vec<usize> {
	let n = nodes.len();
	let mut order = Vec::with_capacity(n);
	let mut visited = vec![false; n];

	fn visit(idx: usize, nodes: &[RigNode], visited: &mut [bool], order: &mut Vec<usize>) {
		if idx >= nodes.len() || visited[idx] {
			return;
		}
		visited[idx] = true;
		if let Some(parent) = nodes[idx].parent {
			visit(parent, nodes, visited, order);
		}
		order.push(idx);
	}

	for i in 0..n {
		visit(i, nodes, &mut visited, &mut order);
	}
	order
}

/// Converts a cooked row-major 3x4 inverse bind matrix into a 4x4 homogeneous matrix.
pub fn mat3x4_to_mat4x4(rows: [[f32; 4]; 3]) -> Mat4x4<f32> {
	Mat4x4::new(
		Vec4::new(rows[0][0], rows[0][1], rows[0][2], rows[0][3]),
		Vec4::new(rows[1][0], rows[1][1], rows[1][2], rows[1][3]),
		Vec4::new(rows[2][0], rows[2][1], rows[2][2], rows[2][3]),
		Vec4::new(0.0, 0.0, 0.0, 1.0),
	)
}
