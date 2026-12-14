// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use std::sync::{Arc, Mutex};

use mochi_files::mscene_raw::{RawComponent, RawEntity};
use nimbus::core::{ObjectID, TaskQueue, UiTree};

use super::super::state::EditorState;
use super::fields::{insert_float_field, insert_remove_component_button, insert_section, insert_switch_field, insert_vec3_field};


pub fn build_lights_sections(tree: &mut UiTree, parent: ObjectID, entity: &RawEntity, state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue) {
	if let Some((color, intensity, direction, cast_shadows)) = entity.components.iter().find_map(|c| match *c {
		RawComponent::DirectionalLight {
			color,
			intensity,
			direction,
			cast_shadows,
		} => Some((color, intensity, direction, cast_shadows)),
		_ => None,
	}) {
		let sec = insert_section(tree, parent, "Directional Light", true);

		insert_vec3_field(
			tree,
			sec,
			"Renk (RGB)",
			color,
			[1.0, 1.0, 1.0],
			0.02,
			Some(0.0),
			Some(1.0),
			"",
			Arc::clone(state),
			tasks.clone(),
			|e, idx, vp, val| {
				for c in &mut e.components {
					if let RawComponent::DirectionalLight {
						color,
						intensity,
						direction,
						cast_shadows,
					} = c
					{
						*color = val;
						vp.update_directional_light(idx, *color, *intensity, *direction, *cast_shadows);
					}
				}
			},
		);

		insert_float_field(
			tree,
			sec,
			"Yoğunluk",
			intensity,
			0.0,
			100.0,
			0.2,
			"",
			Arc::clone(state),
			tasks.clone(),
			|e, idx, vp, val| {
				for c in &mut e.components {
					if let RawComponent::DirectionalLight {
						color,
						intensity,
						direction,
						cast_shadows,
					} = c
					{
						*intensity = val.max(0.0);
						vp.update_directional_light(idx, *color, *intensity, *direction, *cast_shadows);
					}
				}
			},
		);

		insert_vec3_field(
			tree,
			sec,
			"Yön (Direction)",
			direction,
			[0.5, -1.0, 0.5],
			0.05,
			Some(-1.0),
			Some(1.0),
			"",
			Arc::clone(state),
			tasks.clone(),
			|e, idx, vp, val| {
				for c in &mut e.components {
					if let RawComponent::DirectionalLight {
						color,
						intensity,
						direction,
						cast_shadows,
					} = c
					{
						*direction = val;
						vp.update_directional_light(idx, *color, *intensity, *direction, *cast_shadows);
					}
				}
			},
		);

		insert_switch_field(
			tree,
			sec,
			"Gölge Düşür",
			cast_shadows,
			Arc::clone(state),
			tasks.clone(),
			|e, idx, vp, checked| {
				for c in &mut e.components {
					if let RawComponent::DirectionalLight {
						color,
						intensity,
						direction,
						cast_shadows,
					} = c
					{
						*cast_shadows = checked;
						vp.update_directional_light(idx, *color, *intensity, *direction, *cast_shadows);
					}
				}
			},
		);

		insert_remove_component_button(tree, sec, "Directional Light", true, Arc::clone(state), tasks.clone(), |e| {
			e.components.retain(|c| !matches!(c, RawComponent::DirectionalLight { .. }));
		});
	}

	if let Some((color, intensity, radius, cast_shadows)) = entity.components.iter().find_map(|c| match *c {
		RawComponent::PointLight {
			color,
			intensity,
			radius,
			cast_shadows,
		} => Some((color, intensity, radius, cast_shadows)),
		_ => None,
	}) {
		let sec = insert_section(tree, parent, "Point Light", true);

		insert_vec3_field(
			tree,
			sec,
			"Renk (RGB)",
			color,
			[1.0, 1.0, 1.0],
			0.02,
			Some(0.0),
			Some(1.0),
			"",
			Arc::clone(state),
			tasks.clone(),
			|e, idx, vp, val| {
				for c in &mut e.components {
					if let RawComponent::PointLight {
						color,
						intensity,
						radius,
						cast_shadows,
					} = c
					{
						*color = val;
						vp.update_point_light(idx, *color, *intensity, *radius, *cast_shadows);
					}
				}
			},
		);

		insert_float_field(
			tree,
			sec,
			"Yoğunluk",
			intensity,
			0.0,
			500.0,
			0.2,
			"",
			Arc::clone(state),
			tasks.clone(),
			|e, idx, vp, val| {
				for c in &mut e.components {
					if let RawComponent::PointLight {
						color,
						intensity,
						radius,
						cast_shadows,
					} = c
					{
						*intensity = val.max(0.0);
						vp.update_point_light(idx, *color, *intensity, *radius, *cast_shadows);
					}
				}
			},
		);

		insert_float_field(
			tree,
			sec,
			"Yarıçap",
			radius,
			0.1,
			500.0,
			0.5,
			" m",
			Arc::clone(state),
			tasks.clone(),
			|e, idx, vp, val| {
				for c in &mut e.components {
					if let RawComponent::PointLight {
						color,
						intensity,
						radius,
						cast_shadows,
					} = c
					{
						*radius = val.max(0.1);
						vp.update_point_light(idx, *color, *intensity, *radius, *cast_shadows);
					}
				}
			},
		);

		insert_switch_field(
			tree,
			sec,
			"Gölge Düşür",
			cast_shadows,
			Arc::clone(state),
			tasks.clone(),
			|e, idx, vp, checked| {
				for c in &mut e.components {
					if let RawComponent::PointLight {
						color,
						intensity,
						radius,
						cast_shadows,
					} = c
					{
						*cast_shadows = checked;
						vp.update_point_light(idx, *color, *intensity, *radius, *cast_shadows);
					}
				}
			},
		);

		insert_remove_component_button(tree, sec, "Point Light", true, Arc::clone(state), tasks.clone(), |e| {
			e.components.retain(|c| !matches!(c, RawComponent::PointLight { .. }));
		});
	}

	if let Some((color, intensity, radius, inner_cone_angle_deg, outer_cone_angle_deg, cast_shadows)) =
		entity.components.iter().find_map(|c| match *c {
			RawComponent::SpotLight {
				color,
				intensity,
				radius,
				inner_cone_angle_deg,
				outer_cone_angle_deg,
				cast_shadows,
			} => Some((color, intensity, radius, inner_cone_angle_deg, outer_cone_angle_deg, cast_shadows)),
			_ => None,
		}) {
		let sec = insert_section(tree, parent, "Spot Light", true);

		insert_vec3_field(
			tree,
			sec,
			"Renk (RGB)",
			color,
			[1.0, 1.0, 1.0],
			0.02,
			Some(0.0),
			Some(1.0),
			"",
			Arc::clone(state),
			tasks.clone(),
			|e, idx, vp, val| {
				for c in &mut e.components {
					if let RawComponent::SpotLight {
						color,
						intensity,
						radius,
						inner_cone_angle_deg,
						outer_cone_angle_deg,
						cast_shadows,
					} = c
					{
						*color = val;
						vp.update_spot_light(
							idx,
							*color,
							*intensity,
							*radius,
							*inner_cone_angle_deg,
							*outer_cone_angle_deg,
							*cast_shadows,
						);
					}
				}
			},
		);

		insert_float_field(
			tree,
			sec,
			"Yoğunluk",
			intensity,
			0.0,
			500.0,
			0.2,
			"",
			Arc::clone(state),
			tasks.clone(),
			|e, idx, vp, val| {
				for c in &mut e.components {
					if let RawComponent::SpotLight {
						color,
						intensity,
						radius,
						inner_cone_angle_deg,
						outer_cone_angle_deg,
						cast_shadows,
					} = c
					{
						*intensity = val.max(0.0);
						vp.update_spot_light(
							idx,
							*color,
							*intensity,
							*radius,
							*inner_cone_angle_deg,
							*outer_cone_angle_deg,
							*cast_shadows,
						);
					}
				}
			},
		);

		insert_float_field(
			tree,
			sec,
			"Menzil",
			radius,
			0.1,
			500.0,
			0.5,
			" m",
			Arc::clone(state),
			tasks.clone(),
			|e, idx, vp, val| {
				for c in &mut e.components {
					if let RawComponent::SpotLight {
						color,
						intensity,
						radius,
						inner_cone_angle_deg,
						outer_cone_angle_deg,
						cast_shadows,
					} = c
					{
						*radius = val.max(0.1);
						vp.update_spot_light(
							idx,
							*color,
							*intensity,
							*radius,
							*inner_cone_angle_deg,
							*outer_cone_angle_deg,
							*cast_shadows,
						);
					}
				}
			},
		);

		insert_float_field(
			tree,
			sec,
			"İç Koni Açısı",
			inner_cone_angle_deg,
			1.0,
			89.0,
			1.0,
			"°",
			Arc::clone(state),
			tasks.clone(),
			|e, idx, vp, val| {
				for c in &mut e.components {
					if let RawComponent::SpotLight {
						color,
						intensity,
						radius,
						inner_cone_angle_deg,
						outer_cone_angle_deg,
						cast_shadows,
					} = c
					{
						*inner_cone_angle_deg = val.clamp(1.0, 89.0);
						if *outer_cone_angle_deg < *inner_cone_angle_deg {
							*outer_cone_angle_deg = *inner_cone_angle_deg;
						}
						vp.update_spot_light(
							idx,
							*color,
							*intensity,
							*radius,
							*inner_cone_angle_deg,
							*outer_cone_angle_deg,
							*cast_shadows,
						);
					}
				}
			},
		);

		insert_float_field(
			tree,
			sec,
			"Dış Koni Açısı",
			outer_cone_angle_deg,
			1.0,
			89.0,
			1.0,
			"°",
			Arc::clone(state),
			tasks.clone(),
			|e, idx, vp, val| {
				for c in &mut e.components {
					if let RawComponent::SpotLight {
						color,
						intensity,
						radius,
						inner_cone_angle_deg,
						outer_cone_angle_deg,
						cast_shadows,
					} = c
					{
						*outer_cone_angle_deg = val.clamp(*inner_cone_angle_deg, 89.0);
						vp.update_spot_light(
							idx,
							*color,
							*intensity,
							*radius,
							*inner_cone_angle_deg,
							*outer_cone_angle_deg,
							*cast_shadows,
						);
					}
				}
			},
		);

		insert_switch_field(
			tree,
			sec,
			"Gölge Düşür",
			cast_shadows,
			Arc::clone(state),
			tasks.clone(),
			|e, idx, vp, checked| {
				for c in &mut e.components {
					if let RawComponent::SpotLight {
						color,
						intensity,
						radius,
						inner_cone_angle_deg,
						outer_cone_angle_deg,
						cast_shadows,
					} = c
					{
						*cast_shadows = checked;
						vp.update_spot_light(
							idx,
							*color,
							*intensity,
							*radius,
							*inner_cone_angle_deg,
							*outer_cone_angle_deg,
							*cast_shadows,
						);
					}
				}
			},
		);

		insert_remove_component_button(tree, sec, "Spot Light", true, Arc::clone(state), tasks.clone(), |e| {
			e.components.retain(|c| !matches!(c, RawComponent::SpotLight { .. }));
		});
	}
}
