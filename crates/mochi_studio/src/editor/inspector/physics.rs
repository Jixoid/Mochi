// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::sync::{Arc, Mutex};

use mochi_files::mscene::{BodyType, ColliderShape, JointKind};
use mochi_files::mscene_raw::{RawComponent, RawEntity};
use nimbus::core::{ObjectID, TaskQueue, UiTree};

use super::super::state::EditorState;
use super::fields::{
	insert_combo_field, insert_edit_field, insert_float_field, insert_remove_component_button, insert_section, insert_switch_field,
	insert_vec3_field,
};


pub(super) fn build_physics_sections(tree: &mut UiTree, parent: ObjectID, entity: &RawEntity, state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue) {
	if let Some((body_type, mass, linear_damping, angular_damping, gravity_scale, use_ccd)) =
		entity.components.iter().find_map(|c| match *c {
			RawComponent::RigidBody {
				body_type,
				mass,
				linear_damping,
				angular_damping,
				gravity_scale,
				use_ccd,
			} => Some((body_type, mass, linear_damping, angular_damping, gravity_scale, use_ccd)),
			_ => None,
		}) {
		let sec = insert_section(tree, parent, "RigidBody (Physics)", true);

		let body_types = ["Dynamic", "Static", "Kinematic"];
		let selected_bt = match body_type {
			BodyType::Dynamic => 0,
			BodyType::Static => 1,
			BodyType::Kinematic => 2,
		};
		insert_combo_field(
			tree,
			sec,
			"Body Type",
			&body_types,
			selected_bt,
			false,
			Arc::clone(state),
			tasks.clone(),
			|e, _idx, _vp, label| {
				let bt = match label.to_lowercase().as_str() {
					"static" => BodyType::Static,
					"kinematic" => BodyType::Kinematic,
					_ => BodyType::Dynamic,
				};
				for c in &mut e.components {
					if let RawComponent::RigidBody { body_type, .. } = c {
						*body_type = bt;
					}
				}
			},
		);

		insert_float_field(
			tree,
			sec,
			"Mass",
			mass,
			0.0,
			10_000.0,
			0.5,
			" kg",
			Arc::clone(state),
			tasks.clone(),
			|e, _idx, _vp, val| {
				for c in &mut e.components {
					if let RawComponent::RigidBody { mass, .. } = c {
						*mass = val.max(0.0);
					}
				}
			},
		);

		insert_float_field(
			tree,
			sec,
			"Linear Damping",
			linear_damping,
			0.0,
			10.0,
			0.02,
			"",
			Arc::clone(state),
			tasks.clone(),
			|e, _idx, _vp, val| {
				for c in &mut e.components {
					if let RawComponent::RigidBody { linear_damping, .. } = c {
						*linear_damping = val.max(0.0);
					}
				}
			},
		);

		insert_float_field(
			tree,
			sec,
			"Angular Damping",
			angular_damping,
			0.0,
			10.0,
			0.02,
			"",
			Arc::clone(state),
			tasks.clone(),
			|e, _idx, _vp, val| {
				for c in &mut e.components {
					if let RawComponent::RigidBody { angular_damping, .. } = c {
						*angular_damping = val.max(0.0);
					}
				}
			},
		);

		insert_float_field(
			tree,
			sec,
			"Gravity Scale",
			gravity_scale,
			-10.0,
			10.0,
			0.1,
			"",
			Arc::clone(state),
			tasks.clone(),
			|e, _idx, _vp, val| {
				for c in &mut e.components {
					if let RawComponent::RigidBody { gravity_scale, .. } = c {
						*gravity_scale = val;
					}
				}
			},
		);

		insert_switch_field(
			tree,
			sec,
			"Continuous Collision (CCD)",
			use_ccd,
			Arc::clone(state),
			tasks.clone(),
			|e, _idx, _vp, checked| {
				for c in &mut e.components {
					if let RawComponent::RigidBody { use_ccd, .. } = c {
						*use_ccd = checked;
					}
				}
			},
		);

		insert_remove_component_button(tree, sec, "RigidBody", false, Arc::clone(state), tasks.clone(), |e| {
			e.components.retain(|c| !matches!(c, RawComponent::RigidBody { .. }));
		});
	}

	if let Some((shape, friction, restitution)) = entity.components.iter().find_map(|c| match *c {
		RawComponent::Collider {
			shape,
			friction,
			restitution,
			..
		} => Some((shape, friction, restitution)),
		_ => None,
	}) {
		let sec = insert_section(tree, parent, "Collider", true);

		let shapes = ["Box", "Sphere", "Capsule"];
		let selected_sh = match shape {
			ColliderShape::Box { .. } => 0,
			ColliderShape::Sphere { .. } => 1,
			ColliderShape::Capsule { .. } => 2,
		};
		insert_combo_field(
			tree,
			sec,
			"Shape",
			&shapes,
			selected_sh,
			true,
			Arc::clone(state),
			tasks.clone(),
			|e, _idx, _vp, label| {
				let next = match label.to_lowercase().as_str() {
					"sphere" => ColliderShape::Sphere { radius: 0.5 },
					"capsule" => ColliderShape::Capsule { radius: 0.5, height: 1.0 },
					_ => ColliderShape::Box {
						half_extents: [0.5, 0.5, 0.5],
					},
				};
				for c in &mut e.components {
					if let RawComponent::Collider { shape, .. } = c {
						*shape = next;
					}
				}
			},
		);

		match shape {
			ColliderShape::Sphere { radius } => {
				insert_float_field(
					tree,
					sec,
					"Radius",
					radius,
					0.01,
					1000.0,
					0.05,
					" m",
					Arc::clone(state),
					tasks.clone(),
					|e, _idx, _vp, val| {
						for c in &mut e.components {
							if let RawComponent::Collider {
								shape: ColliderShape::Sphere { radius },
								..
							} = c
							{
								*radius = val.max(0.01);
							}
						}
					},
				);
			}
			ColliderShape::Capsule { radius, height } => {
				insert_float_field(
					tree,
					sec,
					"Radius",
					radius,
					0.01,
					1000.0,
					0.05,
					" m",
					Arc::clone(state),
					tasks.clone(),
					|e, _idx, _vp, val| {
						for c in &mut e.components {
							if let RawComponent::Collider {
								shape: ColliderShape::Capsule { radius, .. },
								..
							} = c
							{
								*radius = val.max(0.01);
							}
						}
					},
				);
				insert_float_field(
					tree,
					sec,
					"Height",
					height,
					0.01,
					1000.0,
					0.05,
					" m",
					Arc::clone(state),
					tasks.clone(),
					|e, _idx, _vp, val| {
						for c in &mut e.components {
							if let RawComponent::Collider {
								shape: ColliderShape::Capsule { height, .. },
								..
							} = c
							{
								*height = val.max(0.01);
							}
						}
					},
				);
			}
			ColliderShape::Box { half_extents } => {
				insert_vec3_field(
					tree,
					sec,
					"Half Extents",
					half_extents,
					[0.5, 0.5, 0.5],
					0.05,
					Some(0.01),
					None,
					"",
					Arc::clone(state),
					tasks.clone(),
					|e, _idx, _vp, val| {
						for c in &mut e.components {
							if let RawComponent::Collider {
								shape: ColliderShape::Box { half_extents },
								..
							} = c
							{
								*half_extents = [val[0].max(0.01), val[1].max(0.01), val[2].max(0.01)];
							}
						}
					},
				);
			}
		}

		insert_float_field(
			tree,
			sec,
			"Friction",
			friction,
			0.0,
			2.0,
			0.05,
			"",
			Arc::clone(state),
			tasks.clone(),
			|e, _idx, _vp, val| {
				for c in &mut e.components {
					if let RawComponent::Collider { friction, .. } = c {
						*friction = val.clamp(0.0, 2.0);
					}
				}
			},
		);

		insert_float_field(
			tree,
			sec,
			"Restitution",
			restitution,
			0.0,
			1.0,
			0.05,
			"",
			Arc::clone(state),
			tasks.clone(),
			|e, _idx, _vp, val| {
				for c in &mut e.components {
					if let RawComponent::Collider { restitution, .. } = c {
						*restitution = val.clamp(0.0, 1.0);
					}
				}
			},
		);

		insert_remove_component_button(tree, sec, "Collider", false, Arc::clone(state), tasks.clone(), |e| {
			e.components.retain(|c| !matches!(c, RawComponent::Collider { .. }));
		});
	}

	let joints: Vec<(String, [f32; 3], [f32; 3], JointKind)> = entity
		.components
		.iter()
		.filter_map(|c| match c {
			RawComponent::Joint {
				target_entity,
				local_anchor_a,
				local_anchor_b,
				kind,
			} => Some((target_entity.clone(), *local_anchor_a, *local_anchor_b, *kind)),
			_ => None,
		})
		.collect();
	for (n, (target_entity, anchor_a, anchor_b, kind)) in joints.into_iter().enumerate() {
		build_joint_section(tree, parent, n, target_entity, anchor_a, anchor_b, kind, state, tasks);
	}
}


const JOINT_KINDS: [&str; 4] = ["Spring", "Distance", "Fixed", "Revolute"];

fn joint_kind_index(kind: &JointKind) -> usize {
	match kind {
		JointKind::Spring { .. } => 0,
		JointKind::Distance { .. } => 1,
		JointKind::Fixed => 2,
		JointKind::Revolute { .. } => 3,
	}
}

fn default_joint_kind(index: usize) -> JointKind {
	match index {
		0 => JointKind::Spring {
			rest_length: 1.0,
			stiffness: 100.0,
			damping: 5.0,
		},
		1 => JointKind::Distance {
			target_distance: 1.0,
			stiffness: 1000.0,
			damping: 10.0,
		},
		2 => JointKind::Fixed,
		_ => JointKind::Revolute {
			local_axis_a: [0.0, 1.0, 0.0],
			local_axis_b: [0.0, 1.0, 0.0],
			enable_limits: false,
			lower_angle_rad: -std::f32::consts::FRAC_PI_2,
			upper_angle_rad: std::f32::consts::FRAC_PI_2,
		},
	}
}

/// Runs `f` on the `n`-th `Joint` component of the entity (entities may hold several joints).
fn with_joint(e: &mut RawEntity, n: usize, f: impl FnOnce(&mut String, &mut [f32; 3], &mut [f32; 3], &mut JointKind)) {
	if let Some(RawComponent::Joint {
		target_entity,
		local_anchor_a,
		local_anchor_b,
		kind,
	}) = e.components.iter_mut().filter(|c| matches!(c, RawComponent::Joint { .. })).nth(n)
	{
		f(target_entity, local_anchor_a, local_anchor_b, kind);
	}
}

#[allow(clippy::too_many_arguments)]
fn build_joint_section(
	tree: &mut UiTree,
	parent: ObjectID,
	n: usize,
	target_entity: String,
	anchor_a: [f32; 3],
	anchor_b: [f32; 3],
	kind: JointKind,
	state: &Arc<Mutex<EditorState>>,
	tasks: &TaskQueue,
) {
	let kind_idx = joint_kind_index(&kind);
	let sec = insert_section(tree, parent, &format!("{} Joint", JOINT_KINDS[kind_idx]), true);

	insert_combo_field(
		tree,
		sec,
		"Kind",
		&JOINT_KINDS,
		kind_idx,
		true,
		Arc::clone(state),
		tasks.clone(),
		move |e, idx, _vp, _label| {
			with_joint(e, n, |_, _, _, kind| {
				if joint_kind_index(kind) != idx {
					*kind = default_joint_kind(idx);
				}
			});
		},
	);

	insert_edit_field(
		tree,
		sec,
		"Target Entity",
		target_entity,
		Arc::clone(state),
		tasks.clone(),
		move |e, _idx, _vp, val| with_joint(e, n, |target, _, _, _| *target = val.clone()),
	);

	insert_vec3_field(
		tree,
		sec,
		"Local Anchor A",
		anchor_a,
		[0.0, 0.0, 0.0],
		0.05,
		None,
		None,
		"",
		Arc::clone(state),
		tasks.clone(),
		move |e, _idx, _vp, val| with_joint(e, n, |_, a, _, _| *a = val),
	);

	insert_vec3_field(
		tree,
		sec,
		"Local Anchor B",
		anchor_b,
		[0.0, 0.0, 0.0],
		0.05,
		None,
		None,
		"",
		Arc::clone(state),
		tasks.clone(),
		move |e, _idx, _vp, val| with_joint(e, n, |_, _, b, _| *b = val),
	);

	match kind {
		JointKind::Spring {
			rest_length,
			stiffness,
			damping,
		} => {
			let set_rest = move |e: &mut RawEntity, _idx, _vp: &_, val: f32| {
				with_joint(e, n, |_, _, _, k| {
					if let JointKind::Spring { rest_length, .. } = k {
						*rest_length = val.max(0.0);
					}
				})
			};
			insert_float_field(
				tree,
				sec,
				"Rest Length",
				rest_length,
				0.0,
				1000.0,
				0.1,
				" m",
				Arc::clone(state),
				tasks.clone(),
				set_rest,
			);
			insert_stiffness_damping(tree, sec, n, stiffness, damping, state, tasks);
		}
		JointKind::Distance {
			target_distance,
			stiffness,
			damping,
		} => {
			let set_dist = move |e: &mut RawEntity, _idx, _vp: &_, val: f32| {
				with_joint(e, n, |_, _, _, k| {
					if let JointKind::Distance { target_distance, .. } = k {
						*target_distance = val.max(0.0);
					}
				})
			};
			insert_float_field(
				tree,
				sec,
				"Distance",
				target_distance,
				0.0,
				1000.0,
				0.1,
				" m",
				Arc::clone(state),
				tasks.clone(),
				set_dist,
			);
			insert_stiffness_damping(tree, sec, n, stiffness, damping, state, tasks);
		}
		JointKind::Fixed => {}
		JointKind::Revolute {
			local_axis_a,
			local_axis_b,
			enable_limits,
			lower_angle_rad,
			upper_angle_rad,
		} => {
			insert_vec3_field(
				tree,
				sec,
				"Axis A",
				local_axis_a,
				[0.0, 1.0, 0.0],
				0.05,
				Some(-1.0),
				Some(1.0),
				"",
				Arc::clone(state),
				tasks.clone(),
				move |e, _idx, _vp, val| {
					with_joint(e, n, |_, _, _, k| {
						if let JointKind::Revolute { local_axis_a, .. } = k {
							*local_axis_a = val;
						}
					})
				},
			);
			insert_vec3_field(
				tree,
				sec,
				"Axis B",
				local_axis_b,
				[0.0, 1.0, 0.0],
				0.05,
				Some(-1.0),
				Some(1.0),
				"",
				Arc::clone(state),
				tasks.clone(),
				move |e, _idx, _vp, val| {
					with_joint(e, n, |_, _, _, k| {
						if let JointKind::Revolute { local_axis_b, .. } = k {
							*local_axis_b = val;
						}
					})
				},
			);
			insert_switch_field(
				tree,
				sec,
				"Limits",
				enable_limits,
				Arc::clone(state),
				tasks.clone(),
				move |e, _idx, _vp, val| {
					with_joint(e, n, |_, _, _, k| {
						if let JointKind::Revolute { enable_limits, .. } = k {
							*enable_limits = val;
						}
					})
				},
			);
			insert_float_field(
				tree,
				sec,
				"Lower Angle",
				lower_angle_rad.to_degrees(),
				-180.0,
				180.0,
				1.0,
				"°",
				Arc::clone(state),
				tasks.clone(),
				move |e, _idx, _vp, val| {
					with_joint(e, n, |_, _, _, k| {
						if let JointKind::Revolute { lower_angle_rad, .. } = k {
							*lower_angle_rad = val.to_radians();
						}
					})
				},
			);
			insert_float_field(
				tree,
				sec,
				"Upper Angle",
				upper_angle_rad.to_degrees(),
				-180.0,
				180.0,
				1.0,
				"°",
				Arc::clone(state),
				tasks.clone(),
				move |e, _idx, _vp, val| {
					with_joint(e, n, |_, _, _, k| {
						if let JointKind::Revolute { upper_angle_rad, .. } = k {
							*upper_angle_rad = val.to_radians();
						}
					})
				},
			);
		}
	}

	insert_remove_component_button(tree, sec, "Joint", false, Arc::clone(state), tasks.clone(), move |e| {
		let mut seen = 0usize;
		e.components.retain(|c| {
			if !matches!(c, RawComponent::Joint { .. }) {
				return true;
			}
			seen += 1;
			seen - 1 != n
		});
	});
}

fn insert_stiffness_damping(
	tree: &mut UiTree,
	sec: ObjectID,
	n: usize,
	stiffness: f32,
	damping: f32,
	state: &Arc<Mutex<EditorState>>,
	tasks: &TaskQueue,
) {
	insert_float_field(
		tree,
		sec,
		"Stiffness",
		stiffness,
		0.0,
		100_000.0,
		5.0,
		"",
		Arc::clone(state),
		tasks.clone(),
		move |e, _idx, _vp, val| {
			with_joint(e, n, |_, _, _, k| match k {
				JointKind::Spring { stiffness, .. } | JointKind::Distance { stiffness, .. } => *stiffness = val.max(0.0),
				_ => {}
			})
		},
	);
	insert_float_field(
		tree,
		sec,
		"Damping",
		damping,
		0.0,
		10_000.0,
		0.5,
		"",
		Arc::clone(state),
		tasks.clone(),
		move |e, _idx, _vp, val| {
			with_joint(e, n, |_, _, _, k| match k {
				JointKind::Spring { damping, .. } | JointKind::Distance { damping, .. } => *damping = val.max(0.0),
				_ => {}
			})
		},
	);
}
