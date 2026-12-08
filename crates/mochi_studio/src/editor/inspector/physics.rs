// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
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


pub fn build_physics_sections(tree: &mut UiTree, parent: ObjectID, entity: &RawEntity, state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue) {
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
		let sec = insert_section(tree, parent, "RigidBody (Fizik)", true);

		let body_types = ["Dynamic", "Static", "Kinematic"];
		let selected_bt = match body_type {
			BodyType::Dynamic => 0,
			BodyType::Static => 1,
			BodyType::Kinematic => 2,
		};
		insert_combo_field(
			tree,
			sec,
			"Gövde Tipi",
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
			"Kütle",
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
			"Yerçekimi Çarpanı",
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
			"Sürekli Çarpışma (CCD)",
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
			"Şekil",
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
					"Yarıçap",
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
					"Yarıçap",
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
					"Yükseklik",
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
					"Yarı Boyutlar (Half Extents)",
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
			"Sürtünme",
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
			"Sekme (Restitution)",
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

	if let Some((target_entity, local_anchor_a, local_anchor_b, rest_length, stiffness, damping)) =
		entity.components.iter().find_map(|c| match c {
			RawComponent::Joint {
				target_entity,
				local_anchor_a,
				local_anchor_b,
				kind: JointKind::Spring {
					rest_length,
					stiffness,
					damping,
				},
			} => Some((
				target_entity.clone(),
				*local_anchor_a,
				*local_anchor_b,
				*rest_length,
				*stiffness,
				*damping,
			)),
			_ => None,
		}) {
		let sec = insert_section(tree, parent, "Spring Joint", true);

		insert_edit_field(
			tree,
			sec,
			"Hedef Entity",
			target_entity,
			Arc::clone(state),
			tasks.clone(),
			|e, _idx, _vp, val| {
				for c in &mut e.components {
					if let RawComponent::Joint {
						target_entity,
						kind: JointKind::Spring { .. },
						..
					} = c
					{
						*target_entity = val.clone();
					}
				}
			},
		);

		insert_vec3_field(
			tree,
			sec,
			"Local Anchor A",
			local_anchor_a,
			[0.0, 0.0, 0.0],
			0.05,
			None,
			None,
			"",
			Arc::clone(state),
			tasks.clone(),
			|e, _idx, _vp, val| {
				for c in &mut e.components {
					if let RawComponent::Joint {
						local_anchor_a,
						kind: JointKind::Spring { .. },
						..
					} = c
					{
						*local_anchor_a = val;
					}
				}
			},
		);

		insert_vec3_field(
			tree,
			sec,
			"Local Anchor B",
			local_anchor_b,
			[0.0, 0.0, 0.0],
			0.05,
			None,
			None,
			"",
			Arc::clone(state),
			tasks.clone(),
			|e, _idx, _vp, val| {
				for c in &mut e.components {
					if let RawComponent::Joint {
						local_anchor_b,
						kind: JointKind::Spring { .. },
						..
					} = c
					{
						*local_anchor_b = val;
					}
				}
			},
		);

		insert_float_field(
			tree,
			sec,
			"Dinlenme Uzunluğu",
			rest_length,
			0.0,
			1000.0,
			0.1,
			" m",
			Arc::clone(state),
			tasks.clone(),
			|e, _idx, _vp, val| {
				for c in &mut e.components {
					if let RawComponent::Joint {
						kind: JointKind::Spring { rest_length, .. },
						..
					} = c
					{
						*rest_length = val.max(0.0);
					}
				}
			},
		);

		insert_float_field(
			tree,
			sec,
			"Sertlik (Stiffness)",
			stiffness,
			0.0,
			100_000.0,
			5.0,
			"",
			Arc::clone(state),
			tasks.clone(),
			|e, _idx, _vp, val| {
				for c in &mut e.components {
					if let RawComponent::Joint {
						kind: JointKind::Spring { stiffness, .. },
						..
					} = c
					{
						*stiffness = val.max(0.0);
					}
				}
			},
		);

		insert_float_field(
			tree,
			sec,
			"Sönümleme (Damping)",
			damping,
			0.0,
			10_000.0,
			0.5,
			"",
			Arc::clone(state),
			tasks.clone(),
			|e, _idx, _vp, val| {
				for c in &mut e.components {
					if let RawComponent::Joint {
						kind: JointKind::Spring { damping, .. },
						..
					} = c
					{
						*damping = val.max(0.0);
					}
				}
			},
		);

		insert_remove_component_button(tree, sec, "Spring Joint", false, Arc::clone(state), tasks.clone(), |e| {
			e.components.retain(|c| {
				!matches!(
					c,
					RawComponent::Joint {
						kind: JointKind::Spring { .. },
						..
					}
				)
			});
		});
	}
}
