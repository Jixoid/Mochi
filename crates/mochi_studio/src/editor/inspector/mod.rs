// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


mod animator;
mod audio;
mod camera;
mod character;
mod clipboard;
pub mod fields;
mod fog;
mod lights;
mod mesh;
mod nav_agent;
mod nav_shapes;
pub mod navigation;
mod particles;
mod physics;
mod post_process;
pub mod qw_reflect;
pub mod registry;
mod script;
mod transform;

use std::sync::{Arc, Mutex};

use mochi_files::mscene::{BodyType, ColliderShape, JointKind};
use mochi_files::mscene_raw::{RawComponent, RawEntity};
use nimbus::core::{Anchor, ObjectID, TaskQueue, UiTree};
use nimbus::theme::{DColor, MonetRole};
use nimbus::ui::{Button, ButtonVariant, ComboBox, Edit, Text};

use super::commands::duplicate_selected_entity;
use super::console::push_console_log;
use super::hierarchy::rebuild_hierarchy;
use super::state::{EditorState, clear_children, entity_display_name};
use super::viewport::{sync_gizmo_from_selection, update_header_and_status};
use fields::insert_section;


#[derive(Clone, Copy)]
enum AddableComponent {
	Camera,
	DirectionalLight,
	PointLight,
	SpotLight,
	MeshRenderer,
	Script,
	RigidBody,
	Collider,
	SpringJoint,
	ParticleEmitter,
	CharacterController,
	AudioSource,
	AudioListener,
	Animator,
	NavAgent,
	NavObstacle,
	NavLink,
}

impl AddableComponent {
	const ALL: [Self; 17] = [
		Self::MeshRenderer,
		Self::DirectionalLight,
		Self::PointLight,
		Self::SpotLight,
		Self::Camera,
		Self::RigidBody,
		Self::Collider,
		Self::SpringJoint,
		Self::ParticleEmitter,
		Self::CharacterController,
		Self::AudioSource,
		Self::AudioListener,
		Self::Animator,
		Self::NavAgent,
		Self::NavObstacle,
		Self::NavLink,
		Self::Script,
	];

	fn label(self) -> &'static str {
		match self {
			Self::Camera => "Kamera",
			Self::DirectionalLight => "Directional Light",
			Self::PointLight => "Point Light",
			Self::SpotLight => "Spot Light",
			Self::MeshRenderer => "Mesh Renderer",
			Self::Script => "Script",
			Self::RigidBody => "RigidBody",
			Self::Collider => "Collider",
			Self::SpringJoint => "Spring Joint",
			Self::ParticleEmitter => "Particle Emitter",
			Self::CharacterController => "Character Controller",
			Self::AudioSource => "Ses Kaynağı",
			Self::AudioListener => "Ses Dinleyici",
			Self::Animator => "Animator",
			Self::NavAgent => "NavMesh Ajanı",
			Self::NavObstacle => "NavMesh Engeli",
			Self::NavLink => "NavMesh Bağlantısı",
		}
	}

	fn is_present(self, e: &RawEntity) -> bool {
		e.components.iter().any(|c| match self {
			Self::Camera => matches!(c, RawComponent::Camera { .. }),
			Self::DirectionalLight => matches!(c, RawComponent::DirectionalLight { .. }),
			Self::PointLight => matches!(c, RawComponent::PointLight { .. }),
			Self::SpotLight => matches!(c, RawComponent::SpotLight { .. }),
			Self::MeshRenderer => matches!(c, RawComponent::Mesh { .. }),
			Self::Script => false,
			Self::RigidBody => matches!(c, RawComponent::RigidBody { .. }),
			Self::Collider => matches!(c, RawComponent::Collider { .. }),
			Self::ParticleEmitter => matches!(c, RawComponent::ParticleEmitter { .. }),
			Self::CharacterController => matches!(c, RawComponent::CharacterController { .. }),
			Self::AudioSource => matches!(c, RawComponent::AudioSource { .. }),
			Self::AudioListener => matches!(c, RawComponent::AudioListener { .. }),
			Self::Animator => matches!(c, RawComponent::Animator { .. }),
			Self::NavAgent => matches!(c, RawComponent::NavAgent { .. }),
			Self::NavObstacle => matches!(c, RawComponent::NavObstacle { .. }),
			Self::NavLink => matches!(c, RawComponent::NavLink { .. }),
			Self::SpringJoint => matches!(
				c,
				RawComponent::Joint {
					kind: JointKind::Spring { .. },
					..
				}
			),
		})
	}

	fn needs_viewport_reload(self) -> bool {
		matches!(
			self,
			Self::MeshRenderer
				| Self::DirectionalLight
				| Self::PointLight
				| Self::SpotLight
				| Self::RigidBody
				| Self::Collider
				| Self::SpringJoint
				| Self::ParticleEmitter
				| Self::CharacterController
				| Self::NavAgent
				| Self::NavObstacle
				| Self::NavLink
		)
	}

	fn attach_default(self, e: &mut RawEntity) {
		let comp = match self {
			Self::Camera => RawComponent::Camera {
				fov_deg: 60.0,
				near: 0.1,
				far: 1000.0,
				is_active: true,
				clear_color: [0.04, 0.05, 0.08, 1.0],
			},
			Self::DirectionalLight => RawComponent::DirectionalLight {
				color: [1.0, 0.96, 0.90],
				intensity: 2.0,
				direction: [0.4, -1.0, 0.3],
				cast_shadows: true,
			},
			Self::PointLight => RawComponent::PointLight {
				color: [1.0, 0.9, 0.75],
				intensity: 3.0,
				radius: 10.0,
				cast_shadows: false,
			},
			Self::SpotLight => RawComponent::SpotLight {
				color: [1.0, 0.95, 0.85],
				intensity: 5.0,
				radius: 15.0,
				inner_cone_angle_deg: 20.0,
				outer_cone_angle_deg: 35.0,
				cast_shadows: true,
			},
			Self::MeshRenderer => RawComponent::Mesh {
				asset: "models/cube.masset.ron".to_string(),
				is_visible: true,
				cast_shadows: true,
				material_override: None,
			},
			Self::Script => RawComponent::Script {
				path: "scripts/main.qw".to_string(),
				is_active: true,
			},
			Self::RigidBody => RawComponent::RigidBody {
				body_type: BodyType::Dynamic,
				mass: 1.0,
				linear_damping: 0.05,
				angular_damping: 0.1,
				gravity_scale: 1.0,
				use_ccd: false,
			},
			Self::Collider => RawComponent::Collider {
				shape: ColliderShape::Box {
					half_extents: [0.5, 0.5, 0.5],
				},
				friction: 0.4,
				restitution: 0.0,
				is_trigger: false,
			},
			Self::SpringJoint => RawComponent::Joint {
				target_entity: String::new(),
				local_anchor_a: [0.0, 0.0, 0.0],
				local_anchor_b: [0.0, 0.0, 0.0],
				kind: JointKind::Spring {
					rest_length: 1.0,
					stiffness: 100.0,
					damping: 5.0,
				},
			},
			Self::ParticleEmitter => RawComponent::default_particle_emitter(),
			Self::CharacterController => RawComponent::from_character_controller_desc(&Default::default()),
			Self::AudioSource => RawComponent::from_audio_source_desc(&Default::default()),
			Self::AudioListener => RawComponent::from_audio_listener_desc(&Default::default()),
			Self::Animator => RawComponent::Animator { graph: String::new() },
			Self::NavAgent => RawComponent::from_nav_agent_desc(&Default::default()),
			Self::NavObstacle => RawComponent::NavObstacle { shape: Default::default() },
			Self::NavLink => {
				let d = mochi_files::mscene::NavLinkDesc::default();
				RawComponent::NavLink {
					end: d.end,
					radius: d.radius,
					bidirectional: d.bidirectional,
				}
			}
		};
		e.components.push(comp);
	}
}


pub fn rebuild_inspector(tree: &mut UiTree, state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue) {
	let (ids, selected_opt) = {
		let guard = state.lock().unwrap();
		let Some(ids) = guard.ids else { return };
		let selected_opt = guard
			.selected_index
			.and_then(|i| guard.scene.entities.get(i).cloned().map(|e| (i, e)));
		(ids, selected_opt)
	};

	clear_children(tree, ids.inspector_content);

	let Some((idx, entity)) = selected_opt else {
		tree.insert_child(
			ids.inspector_content,
			Text::builder()
				.text("Nesne incelemek için Hiyerarşi'den seçim yapın. Aşağıdan sahne HDR ayarlarını düzenleyebilirsiniz.")
				.font_size(12.0)
				.color(DColor::from(MonetRole::OnSurfaceVariant))
				.build(),
		);
		post_process::build_scene_sky_section(tree, ids.inspector_content, state, tasks);
		fog::build_scene_fog_section(tree, ids.inspector_content, state, tasks);
		navigation::build_scene_navigation_section(tree, ids.inspector_content, state, tasks);
		post_process::build_scene_post_process_section(tree, ids.inspector_content, state, tasks);
		tree.needs_layout = true;
		tree.needs_redraw = true;
		return;
	};

	// General (Name + Duplicate)
	let gen_sec = insert_section(tree, ids.inspector_content, "Genel", true);
	{
		let state_clone = Arc::clone(state);
		let tasks_clone = tasks.clone();
		let edit_id = tree.insert_child(
			gen_sec,
			Edit::builder()
				.title("İsim")
				.text(entity_display_name(&entity, idx))
				.on_changed(move |new_name: String| {
					{
						let mut guard = state_clone.lock().unwrap();
						if let Some(e) = guard.scene.entities.get_mut(idx) {
							e.name = new_name;
							guard.dirty = true;
						}
					}
					let state_inner = Arc::clone(&state_clone);
					tasks_clone.push_tree(move |tree| {
						update_header_and_status(tree, &state_inner, None);
						rebuild_hierarchy(tree, &state_inner);
					});
				})
				.build(),
		);
		tree.set_anchor(edit_id, Some(Anchor::TopFill));

		let state_dup = Arc::clone(state);
		let tasks_dup = tasks.clone();
		let dup_id = tree.insert_child(
			gen_sec,
			Button::builder()
				.text("Nesneyi Kopyala")
				.font_size(12.0)
				.variant(ButtonVariant::Outlined)
				.on_click(move || {
					duplicate_selected_entity(&state_dup, &tasks_dup);
				})
				.build(),
		);
		tree.set_anchor(dup_id, Some(Anchor::TopFill));

		let state_prefab = Arc::clone(state);
		let tasks_prefab = tasks.clone();
		let prefab_btn = tree.insert_child(
			gen_sec,
			Button::builder()
				.text("Prefab Olarak Kaydet (.mprefab.ron)")
				.font_size(12.0)
				.variant(ButtonVariant::Outlined)
				.on_click(move || {
					let res: Result<String, String> = {
						let guard = state_prefab.lock().unwrap();
						let Some(ent) = guard.scene.entities.get(idx).cloned() else {
							return;
						};
						let raw_name = if ent.name.trim().is_empty() {
							format!("entity_{idx}")
						} else {
							ent.name.clone()
						};
						let safe_stem: String = raw_name
							.chars()
							.map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' })
							.collect();
						let prefab = mochi_files::mprefab_raw::RawPrefab {
							name: raw_name,
							root: ent,
						};
						let prefabs_dir = guard.entry.project_dir.join("prefabs");
						let out_path = prefabs_dir.join(format!("{safe_stem}.mprefab.ron"));
						std::fs::create_dir_all(&prefabs_dir)
							.map_err(|e| format!("prefabs/ klasörü oluşturulamadı: {e}"))
							.and_then(|()| {
								ron::ser::to_string_pretty(&prefab, ron::ser::PrettyConfig::default())
									.map_err(|e| format!("Prefab serileştirilemedi: {e}"))
							})
							.and_then(|txt| std::fs::write(&out_path, txt).map_err(|e| format!("Prefab yazılamadı: {e}")))
							.map(|()| format!("prefabs/{safe_stem}.mprefab.ron"))
					};
					let st = Arc::clone(&state_prefab);
					tasks_prefab.push_tree(move |tree| match res {
						Ok(rel) => {
							super::asset_browser::populate_asset_browser(tree, &st);
							push_console_log(tree, &st, "INFO", &format!("Prefab kaydedildi: {rel}"));
							update_header_and_status(tree, &st, Some(format!("Prefab kaydedildi: {rel}")));
						}
						Err(err) => {
							push_console_log(tree, &st, "ERROR", &err);
						}
					});
				})
				.build(),
		);
		tree.set_anchor(prefab_btn, Some(Anchor::TopFill));
		clipboard::build_clipboard_row(tree, gen_sec, idx, state, tasks);
	}

	// Modular Component Sections
	transform::build_transform_section(tree, ids.inspector_content, &entity, state, tasks);
	camera::build_camera_section(tree, ids.inspector_content, &entity, state, tasks);
	lights::build_lights_sections(tree, ids.inspector_content, &entity, state, tasks);
	mesh::build_mesh_section(tree, ids.inspector_content, &entity, state, tasks);
	script::build_script_section(tree, ids.inspector_content, &entity, state, tasks);
	physics::build_physics_sections(tree, ids.inspector_content, &entity, state, tasks);
	particles::build_particle_emitter_section(tree, ids.inspector_content, &entity, state, tasks);
	character::build_character_controller_section(tree, ids.inspector_content, &entity, state, tasks);
	audio::build_audio_sections(tree, ids.inspector_content, &entity, state, tasks);
	animator::build_animator_section(tree, ids.inspector_content, &entity, state, tasks);
	nav_agent::build_nav_agent_section(tree, ids.inspector_content, &entity, state, tasks);
	nav_shapes::build_nav_shape_sections(tree, ids.inspector_content, &entity, state, tasks);

	// "+ Bileşen Ekle" section for missing components
	build_add_component_section(tree, ids.inspector_content, &entity, state, tasks);

	tree.needs_layout = true;
	tree.needs_redraw = true;
}


fn build_add_component_section(
	tree: &mut UiTree,
	parent: ObjectID,
	entity: &RawEntity,
	state: &Arc<Mutex<EditorState>>,
	tasks: &TaskQueue,
) {
	let missing: Vec<AddableComponent> = AddableComponent::ALL.into_iter().filter(|c| !c.is_present(entity)).collect();

	if missing.is_empty() {
		return;
	}

	let labels: Vec<&str> = missing.iter().map(|c| c.label()).collect();
	let selected = {
		let mut guard = state.lock().unwrap();
		if guard.add_component_choice >= missing.len() {
			guard.add_component_choice = 0;
		}
		guard.add_component_choice
	};

	let sec = insert_section(tree, parent, "+ Bileşen Ekle", false);

	let state_sel = Arc::clone(state);
	let cb_id = tree.insert_child(
		sec,
		ComboBox::builder()
			.title("Bileşen Türü")
			.items(labels)
			.selected(selected)
			.on_changed(move |sel: usize, _label: String| {
				state_sel.lock().unwrap().add_component_choice = sel;
			})
			.build(),
	);
	tree.set_anchor(cb_id, Some(Anchor::TopFill));

	let state_add = Arc::clone(state);
	let tasks_add = tasks.clone();
	let add_btn = tree.insert_child(
		sec,
		Button::builder()
			.text("+ Seçili Bileşeni Ekle")
			.variant(ButtonVariant::Tonal)
			.on_click(move || {
				let added_label = {
					let mut guard = state_add.lock().unwrap();
					let Some(idx) = guard.selected_index else {
						return;
					};
					let choice = guard.add_component_choice.min(missing.len() - 1);
					let comp = missing[choice];
					guard.record_undo(format!("{} Ekle", comp.label()));
					if let Some(e) = guard.scene.entities.get_mut(idx) {
						comp.attach_default(e);
						guard.dirty = true;
					}
					if comp.needs_viewport_reload() {
						guard.reload_viewport_scene();
					}
					comp.label()
				};

				let state_inner = Arc::clone(&state_add);
				let tasks_inner = tasks_add.clone();
				tasks_add.push_tree(move |tree| {
					let msg = format!("{added_label} bileşeni eklendi");
					push_console_log(tree, &state_inner, "ECS", &msg);
					update_header_and_status(tree, &state_inner, Some(msg));
					rebuild_hierarchy(tree, &state_inner);
					rebuild_inspector(tree, &state_inner, &tasks_inner);
					sync_gizmo_from_selection(tree, &state_inner);
				});
			})
			.build(),
	);
	tree.set_anchor(add_btn, Some(Anchor::TopFill));
}
