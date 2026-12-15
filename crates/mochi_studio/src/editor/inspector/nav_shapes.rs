// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::sync::{Arc, Mutex};

use mochi_files::mscene::NavObstacleShape;
use mochi_files::mscene_raw::{RawComponent, RawEntity};
use nimbus::core::{ObjectID, TaskQueue, UiTree};

use super::super::state::EditorState;
use super::fields::{
	insert_combo_field, insert_float_field, insert_label, insert_remove_component_button, insert_section, insert_switch_field,
	insert_vec3_field,
};


const SHAPES: [&str; 2] = ["Kutu", "Silindir"];


pub(super) fn build_nav_shape_sections(
	tree: &mut UiTree,
	parent: ObjectID,
	entity: &RawEntity,
	state: &Arc<Mutex<EditorState>>,
	tasks: &TaskQueue,
) {
	for comp in &entity.components {
		match comp {
			RawComponent::NavObstacle { shape } => build_obstacle(tree, parent, *shape, state, tasks),
			RawComponent::NavLink {
				end,
				radius,
				bidirectional,
			} => build_link(tree, parent, *end, *radius, *bidirectional, state, tasks),
			_ => {}
		}
	}
}


fn edit_obstacle(e: &mut RawEntity, f: impl FnOnce(&mut NavObstacleShape)) {
	for c in &mut e.components {
		if let RawComponent::NavObstacle { shape } = c {
			f(shape);
			return;
		}
	}
}

fn build_obstacle(tree: &mut UiTree, parent: ObjectID, shape: NavObstacleShape, state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue) {
	let sec = insert_section(tree, parent, "NavMesh Engeli", true);
	let is_box = matches!(shape, NavObstacleShape::Box { .. });
	insert_combo_field(
		tree,
		sec,
		"Şekil",
		&SHAPES,
		if is_box { 0 } else { 1 },
		true,
		Arc::clone(state),
		tasks.clone(),
		|e, _, _, label| {
			edit_obstacle(e, |s| {
				*s = if label == SHAPES[0] {
					NavObstacleShape::default()
				} else {
					NavObstacleShape::Cylinder { radius: 0.5, height: 2.0 }
				};
			})
		},
	);
	match shape {
		NavObstacleShape::Box { half_extents } => insert_vec3_field(
			tree,
			sec,
			"Yarı Boyutlar",
			half_extents,
			[0.5, 0.5, 0.5],
			0.05,
			Some(0.01),
			None,
			" m",
			Arc::clone(state),
			tasks.clone(),
			|e, _, _, v| {
				edit_obstacle(e, |s| {
					*s = NavObstacleShape::Box {
						half_extents: v.map(|c| c.max(0.01)),
					}
				})
			},
		),
		NavObstacleShape::Cylinder { radius, height } => {
			insert_float_field(tree, sec, "Yarıçap", radius, 0.05, 50.0, 0.05, " m", Arc::clone(state), tasks.clone(), |e, _, _, v| {
				edit_obstacle(e, |s| {
					if let NavObstacleShape::Cylinder { radius, .. } = s {
						*radius = v.max(0.05);
					}
				})
			});
			insert_float_field(tree, sec, "Yükseklik", height, 0.1, 50.0, 0.1, " m", Arc::clone(state), tasks.clone(), |e, _, _, v| {
				edit_obstacle(e, |s| {
					if let NavObstacleShape::Cylinder { height, .. } = s {
						*height = v.max(0.1);
					}
				})
			});
		}
	}
	insert_label(
		tree,
		sec,
		"Navmesh'ten çalışma zamanında oyulur ve nesneyi takip eder. Sahne, engel içerdiği için yeniden inşa edilebilir pişirilir.",
	);
	insert_remove_component_button(tree, sec, "NavMesh Engeli", true, Arc::clone(state), tasks.clone(), |e| {
		e.components.retain(|c| !matches!(c, RawComponent::NavObstacle { .. }));
	});
}


fn edit_link(e: &mut RawEntity, f: impl FnOnce(&mut [f32; 3], &mut f32, &mut bool)) {
	for c in &mut e.components {
		if let RawComponent::NavLink {
			end,
			radius,
			bidirectional,
		} = c
		{
			f(end, radius, bidirectional);
			return;
		}
	}
}

#[allow(clippy::too_many_arguments)]
fn build_link(
	tree: &mut UiTree,
	parent: ObjectID,
	end: [f32; 3],
	radius: f32,
	bidirectional: bool,
	state: &Arc<Mutex<EditorState>>,
	tasks: &TaskQueue,
) {
	let sec = insert_section(tree, parent, "NavMesh Bağlantısı", true);
	insert_vec3_field(
		tree,
		sec,
		"Bitiş Noktası (yerel)",
		end,
		[0.0, 0.0, 2.0],
		0.1,
		None,
		None,
		" m",
		Arc::clone(state),
		tasks.clone(),
		|e, _, _, v| edit_link(e, |end, _, _| *end = v),
	);
	insert_float_field(tree, sec, "Yakalama Yarıçapı", radius, 0.05, 5.0, 0.05, " m", Arc::clone(state), tasks.clone(), |e, _, _, v| {
		edit_link(e, |_, r, _| *r = v.max(0.05))
	});
	insert_switch_field(tree, sec, "Çift Yönlü", bidirectional, Arc::clone(state), tasks.clone(), |e, _, _, v| {
		edit_link(e, |_, _, b| *b = v)
	});
	insert_label(tree, sec, "Nesnenin konumundan bitiş noktasına atlama/merdiven bağlantısı; navmesh pişirilirken eklenir.");
	insert_remove_component_button(tree, sec, "NavMesh Bağlantısı", true, Arc::clone(state), tasks.clone(), |e| {
		e.components.retain(|c| !matches!(c, RawComponent::NavLink { .. }));
	});
}
