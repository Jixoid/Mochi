// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::sync::{Arc, Mutex};

use mochi::project::ProjectConfig;
use mochi::math::{Quat, Rad, Vec3};
use mochi::asset::read_component;
use mochi::ecs::Component;
use mochi::physics::{BodyKind, BoxCollider, CapsuleCollider, CylinderCollider, RigidBody, SphereCollider};
use mochi::rendering::{Camera, DirectionalLight, MeshSource, Model, ParticleEmitter, PointLight, SpotLight};
use mochi_files::document::{Document, EntityDocument};

use super::scene_doc::{component, new_entity, transform};
use nimbus::core::{ObjectID, UiTree, WindowHandle};
use nimbus::math::Color;
use nimbus::theme::{DColor, MonetRole, Theme};

use crate::projects::{LaunchOptions, SceneEntry};
use crate::scene_overlays::ViewportOverlayOptions;
use crate::viewport_renderer::ViewportController;


const MAX_HISTORY_LEN: usize = 64;


#[derive(Clone, Debug)]
pub struct OpenMaterialTab {
	pub path: std::path::PathBuf,
	pub title: String,
	pub pane_id: ObjectID,
}

#[derive(Clone, Copy)]
pub struct EditorIds {
	pub titlebar: ObjectID,
	pub dock_area: ObjectID,
	pub hierarchy_pane: ObjectID,
	pub vfs_pane: ObjectID,
	pub initial_scene_pane: ObjectID,
	pub console_pane: ObjectID,
	pub profiler_pane: ObjectID,
	pub inspector_pane: ObjectID,
	pub scene_title: ObjectID,
	pub btn_pie_play: ObjectID,
	pub hierarchy_tree: ObjectID,
	pub vfs_tree: ObjectID,
	pub inspector_content: ObjectID,
	pub profiler_panel: ObjectID,
	pub console_log_list: ObjectID,
	pub main_viewport: ObjectID,
	pub transform_gizmo: ObjectID,
	pub orientation_gizmo: ObjectID,
	pub viewport_loading: ObjectID,
	pub viewport_hud: ObjectID,
	pub viewport_camera_hud: ObjectID,
	pub status_text: ObjectID,
	pub backend_info_text: ObjectID,
	pub viewport_size_text: ObjectID,
}


#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum CameraDragMode {
	#[default]
	None,
	Orbit,
	Pan,
	Freelook,
}


#[derive(Clone)]
pub struct OrbitCameraState {
	pub yaw_deg: f32,
	pub pitch_deg: f32,
	pub distance: f32,
	pub target: [f32; 3],
	pub drag_mode: CameraDragMode,
	pub fly_speed: f32,
	pub last_x: f32,
	pub last_y: f32,
	pub press_x: f32,
	pub press_y: f32,
	pub press_button: i64,
	pub key_w: bool,
	pub key_a: bool,
	pub key_s: bool,
	pub key_d: bool,
	pub key_q: bool,
	pub key_e: bool,
	pub key_shift: bool,
	pub key_alt: bool,
	pub key_ctrl: bool,
}

impl Default for OrbitCameraState {
	fn default() -> Self {
		Self {
			yaw_deg: 25.0,
			pitch_deg: 20.0,
			distance: 10.0,
			target: [0.0, 0.0, 0.0],
			drag_mode: CameraDragMode::None,
			fly_speed: 6.0,
			last_x: 0.0,
			last_y: 0.0,
			press_x: 0.0,
			press_y: 0.0,
			press_button: -1,
			key_w: false,
			key_a: false,
			key_s: false,
			key_d: false,
			key_q: false,
			key_e: false,
			key_shift: false,
			key_alt: false,
			key_ctrl: false,
		}
	}
}

impl OrbitCameraState {
	pub fn rotation(&self) -> Quat<f32> {
		let yaw = Rad {
			rad: self.yaw_deg.to_radians(),
		};
		let pitch = Rad {
			rad: -self.pitch_deg.to_radians(),
		};
		Quat::from_axis_angle(Vec3::new(0.0, 1.0, 0.0), yaw) * Quat::from_axis_angle(Vec3::new(1.0, 0.0, 0.0), pitch)
	}

	pub fn basis(&self) -> (Vec3<f32>, Vec3<f32>, Vec3<f32>) {
		let rot = self.rotation();
		let right = rot * Vec3::new(1.0, 0.0, 0.0);
		let up = rot * Vec3::new(0.0, 1.0, 0.0);
		let forward = rot * Vec3::new(0.0, 0.0, -1.0);
		(right, up, forward)
	}

	pub fn eye_position(&self) -> Vec3<f32> {
		let t = Vec3::new(self.target[0], self.target[1], self.target[2]);
		t + self.rotation() * Vec3::new(0.0, 0.0, self.distance.max(0.5))
	}

	pub fn orbit(&mut self, dx: f32, dy: f32) {
		self.yaw_deg = (self.yaw_deg - dx * 0.35).rem_euclid(360.0);
		self.pitch_deg = (self.pitch_deg + dy * 0.35).clamp(-89.0, 89.0);
	}

	pub fn pan(&mut self, dx: f32, dy: f32) {
		let (right, up, _) = self.basis();
		let scale = self.distance.max(0.5) * 0.0022;
		let delta = (-right * dx + up * dy) * scale;
		self.target[0] += delta.x;
		self.target[1] += delta.y;
		self.target[2] += delta.z;
	}

	pub fn freelook(&mut self, dx: f32, dy: f32) {
		let eye = self.eye_position();
		self.yaw_deg = (self.yaw_deg - dx * 0.25).rem_euclid(360.0);
		self.pitch_deg = (self.pitch_deg + dy * 0.25).clamp(-89.0, 89.0);
		let new_target = eye - self.rotation() * Vec3::new(0.0, 0.0, self.distance.max(0.5));
		self.target = [new_target.x, new_target.y, new_target.z];
	}

	pub fn zoom(&mut self, scroll_y: f32) {
		if self.drag_mode == CameraDragMode::Freelook {
			self.fly_speed = (self.fly_speed * 1.15_f32.powf(scroll_y / 32.0)).clamp(0.5, 100.0);
		} else {
			self.distance = (self.distance * 0.9_f32.powf(scroll_y / 32.0)).clamp(0.5, 250.0);
		}
	}

	pub fn step_fly(&mut self, dt: f32) -> bool {
		if self.drag_mode != CameraDragMode::Freelook || dt <= 0.0 {
			return false;
		}
		let (right, _, forward) = self.basis();
		let mut move_dir = Vec3::ZERO;
		if self.key_w {
			move_dir += forward;
		}
		if self.key_s {
			move_dir -= forward;
		}
		if self.key_d {
			move_dir += right;
		}
		if self.key_a {
			move_dir -= right;
		}
		if self.key_e {
			move_dir.y += 1.0;
		}
		if self.key_q {
			move_dir.y -= 1.0;
		}
		let len_sq = move_dir.dot(&move_dir);
		if len_sq < 1e-6 {
			return false;
		}
		let mult = if self.key_shift {
			2.5
		} else if self.key_alt {
			0.35
		} else {
			1.0
		};
		let delta = move_dir.normalize() * (self.fly_speed * mult * dt);
		self.target[0] += delta.x;
		self.target[1] += delta.y;
		self.target[2] += delta.z;
		true
	}

	pub fn clear_inputs(&mut self) {
		self.drag_mode = CameraDragMode::None;
		self.press_button = -1;
		self.key_w = false;
		self.key_a = false;
		self.key_s = false;
		self.key_d = false;
		self.key_q = false;
		self.key_e = false;
		self.key_shift = false;
		self.key_alt = false;
		self.key_ctrl = false;
	}

	pub fn screen_ray(&self, x: f32, y: f32, width: f32, height: f32) -> Option<(Vec3<f32>, Vec3<f32>)> {
		if width < 1.0 || height < 1.0 {
			return None;
		}
		let ndc_x = (2.0 * x / width) - 1.0;
		let ndc_y = 1.0 - (2.0 * y / height);
		let aspect = width / height;
		let tan_half_fov = (60.0_f32.to_radians() * 0.5).tan();

		let (right, up, forward) = self.basis();
		let dir = (forward + right * (ndc_x * aspect * tan_half_fov) + up * (ndc_y * tan_half_fov)).normalize();
		Some((self.eye_position(), dir))
	}
}


pub fn pick_entity_from_scene(scene: &Document, origin: Vec3<f32>, dir: Vec3<f32>) -> Option<usize> {
	let mut best: Option<(usize, f32)> = None;

	for (idx, entity) in scene.entities.iter().enumerate() {
		let base_half = collider_half_extents(entity).unwrap_or(if entity.has(Model::NAME) { [0.75; 3] } else { [0.45; 3] });

		let t = transform(entity);
		let hx = (base_half[0] * t.scale.x.abs()).max(0.2);
		let hy = (base_half[1] * t.scale.y.abs()).max(0.2);
		let hz = (base_half[2] * t.scale.z.abs()).max(0.2);
		let center = t.translation;
		let min = [center.x - hx, center.y - hy, center.z - hz];
		let max = [center.x + hx, center.y + hy, center.z + hz];

		if let Some(t) = ray_aabb_intersect([origin.x, origin.y, origin.z], [dir.x, dir.y, dir.z], min, max)
			&& best.is_none_or(|(_, best_t)| t < best_t)
		{
			best = Some((idx, t));
		}
	}

	best.map(|(idx, _)| idx)
}

fn collider_half_extents(entity: &EntityDocument) -> Option<[f32; 3]> {
	if let Some(c) = read_component::<BoxCollider>(entity) {
		return Some([c.half_extents.x, c.half_extents.y, c.half_extents.z]);
	}
	if let Some(c) = read_component::<SphereCollider>(entity) {
		return Some([c.radius; 3]);
	}
	if let Some(c) = read_component::<CapsuleCollider>(entity) {
		return Some([c.radius, c.height * 0.5 + c.radius, c.radius]);
	}
	read_component::<CylinderCollider>(entity).map(|c| [c.radius, c.height * 0.5, c.radius])
}


fn ray_aabb_intersect(origin: [f32; 3], dir: [f32; 3], min: [f32; 3], max: [f32; 3]) -> Option<f32> {
	let mut t_min = 0.0_f32;
	let mut t_max = f32::INFINITY;

	for axis in 0..3 {
		if dir[axis].abs() < 1e-7 {
			if origin[axis] < min[axis] || origin[axis] > max[axis] {
				return None;
			}
		} else {
			let inv_d = 1.0 / dir[axis];
			let mut t0 = (min[axis] - origin[axis]) * inv_d;
			let mut t1 = (max[axis] - origin[axis]) * inv_d;
			if t0 > t1 {
				std::mem::swap(&mut t0, &mut t1);
			}
			t_min = t_min.max(t0);
			t_max = t_max.min(t1);
			if t_max < t_min {
				return None;
			}
		}
	}

	Some(t_min)
}


const MERGE_WINDOW_MS: u64 = 600;

#[derive(Clone)]
pub struct HistorySnapshot {
	pub scene: Document,
	pub selected_index: Option<usize>,
	pub label: String,
}

#[derive(Default)]
pub struct HistoryStack {
	pub undo: Vec<HistorySnapshot>,
	pub redo: Vec<HistorySnapshot>,
	active_transaction: Option<HistorySnapshot>,
	last_merge: Option<(String, std::time::Instant)>,
}

impl HistoryStack {
	pub fn push_snapshot(&mut self, scene: &Document, selected_index: Option<usize>, label: impl Into<String>) {
		self.last_merge = None;
		if self.active_transaction.is_some() {
			return;
		}
		if self.undo.len() >= MAX_HISTORY_LEN {
			self.undo.remove(0);
		}
		self.undo.push(HistorySnapshot {
			scene: scene.clone(),
			selected_index,
			label: label.into(),
		});
		self.redo.clear();
	}

	pub fn push_merged_snapshot(
		&mut self,
		scene: &Document,
		selected_index: Option<usize>,
		merge_key: impl Into<String>,
		label: impl Into<String>,
	) {
		if self.active_transaction.is_some() {
			return;
		}
		let key = merge_key.into();
		let now = std::time::Instant::now();
		if let Some((last_key, last_time)) = &mut self.last_merge
			&& *last_key == key
			&& now.duration_since(*last_time) <= std::time::Duration::from_millis(MERGE_WINDOW_MS)
		{
			*last_time = now;
			return;
		}
		if self.undo.len() >= MAX_HISTORY_LEN {
			self.undo.remove(0);
		}
		self.undo.push(HistorySnapshot {
			scene: scene.clone(),
			selected_index,
			label: label.into(),
		});
		self.redo.clear();
		self.last_merge = Some((key, now));
	}

	pub fn begin_transaction(&mut self, scene: &Document, selected_index: Option<usize>, label: impl Into<String>) {
		if self.active_transaction.is_none() {
			self.active_transaction = Some(HistorySnapshot {
				scene: scene.clone(),
				selected_index,
				label: label.into(),
			});
		}
	}

	pub fn commit_transaction(&mut self) {
		if let Some(snap) = self.active_transaction.take() {
			if self.undo.len() >= MAX_HISTORY_LEN {
				self.undo.remove(0);
			}
			self.undo.push(snap);
			self.redo.clear();
			self.last_merge = None;
		}
	}

	pub fn cancel_transaction(&mut self) -> Option<HistorySnapshot> {
		self.last_merge = None;
		self.active_transaction.take()
	}

	pub fn reset_merge_window(&mut self) {
		self.last_merge = None;
	}
}


#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntityPreset {
	Empty,
	DirectionalLight,
	PointLight,
	SpotLight,
	Camera,
	PhysicsCube,
	ParticleEmitter,
}

impl EntityPreset {
	pub fn build_entity(self, index: usize) -> EntityDocument {
		match self {
			Self::Empty => new_entity(format!("Entity_{index:02}"), Vec3::ZERO, Vec::new()),
			Self::DirectionalLight => new_entity(
				format!("DirectionalLight_{index:02}"),
				Vec3::new(0.0, 6.0, 0.0),
				vec![component(DirectionalLight {
					color: Vec3::new(1.0, 0.96, 0.90),
					intensity: 2.5,
					direction: Vec3::new(0.4, -1.0, 0.3),
					..Default::default()
				})],
			),
			Self::PointLight => new_entity(
				format!("PointLight_{index:02}"),
				Vec3::new(0.0, 3.0, 0.0),
				vec![component(PointLight {
					color: Vec3::new(1.0, 0.85, 0.65),
					intensity: 4.0,
					radius: 12.0,
					..Default::default()
				})],
			),
			Self::SpotLight => new_entity(
				format!("SpotLight_{index:02}"),
				Vec3::new(0.0, 4.0, 2.0),
				vec![component(SpotLight {
					intensity: 6.0,
					radius: 18.0,
					..Default::default()
				})],
			),
			Self::Camera => new_entity(
				format!("Camera_{index:02}"),
				Vec3::new(0.0, 2.0, 6.0),
				vec![component(Camera {
					is_active: false,
					..Default::default()
				})],
			),
			Self::ParticleEmitter => new_entity(
				format!("ParticleEmitter_{index:02}"),
				Vec3::new(0.0, 0.5, 0.0),
				vec![component(ParticleEmitter::default())],
			),
			Self::PhysicsCube => new_entity(
				format!("PhysicsCube_{index:02}"),
				Vec3::new(0.0, 3.0, 0.0),
				vec![
					component(Model::new(MeshSource::cube(1.0))),
					component(RigidBody {
						kind: BodyKind::Dynamic,
						..Default::default()
					}),
					component(BoxCollider::default()),
				],
			),
		}
	}
}


pub struct OpenSceneTab {
	pub entry: SceneEntry,
	pub scene: Document,
	pub selected_index: Option<usize>,
	pub dirty: bool,
	pub history: HistoryStack,
	pub camera: OrbitCameraState,
	pub dock_pane_id: Option<ObjectID>,
}

pub struct EditorState {
	pub ids: Option<EditorIds>,
	pub entry: SceneEntry,
	pub project_config: ProjectConfig,
	pub scene: Document,
	pub selected_index: Option<usize>,
	/// Hierarchy positions of a selected entity below the scene entity `.0`; ignored once `selected_index` moves on.
	pub selected_child: Option<(usize, Vec<usize>)>,
	pub prefabs: super::prefabs::PrefabCache,
	pub dirty: bool,
	pub is_playing: bool,
	pub viewport_size: (u32, u32),
	pub camera: OrbitCameraState,
	pub theme: Theme,
	pub launch_options: Arc<Mutex<LaunchOptions>>,
	pub vp_ctrl: ViewportController,
	pub history: HistoryStack,
	pub add_component_choice: usize,
	pub overlays: ViewportOverlayOptions,
	pub settings_window: Option<WindowHandle>,
	pub open_scenes: Vec<OpenSceneTab>,
	pub active_scene_tab: usize,
	pub open_material_tabs: Vec<OpenMaterialTab>,
	pub profiler: super::profiler::FrameProfiler,
	pub component_clipboard: Vec<(String, mochi::reflect::Value)>,
	pub shader_builder: super::shader_builder::ShaderBuilderState,
	pub last_saved_dock_layout: String,
	/// Project path of the file or folder last picked in the asset browser.
	pub vfs_selection: Option<String>,
}

impl EditorState {
	pub fn backend_summary(&self) -> String {
		let rhi = mochi::core::select_rhi_builder(self.project_config.rhi.as_deref());
		let phi = mochi::core::select_phi_builder(self.project_config.phi.as_deref());
		let ahi = mochi::core::select_ahi_builder(self.project_config.ahi.as_deref());
		format!("RHI: {}, PHI: {}, AHI: {}", rhi.id, phi.id, ahi.id)
	}

	pub fn record_undo(&mut self, label: impl Into<String>) {
		self.history.push_snapshot(&self.scene, self.selected_index, label);
	}

	pub fn record_undo_merged(&mut self, merge_key: impl Into<String>, label: impl Into<String>) {
		self
			.history
			.push_merged_snapshot(&self.scene, self.selected_index, merge_key, label);
	}

	pub fn begin_transaction(&mut self, label: impl Into<String>) {
		self.history.begin_transaction(&self.scene, self.selected_index, label);
	}

	pub fn commit_transaction(&mut self) {
		self.history.commit_transaction();
	}

	pub fn cancel_transaction(&mut self) -> bool {
		if let Some(snap) = self.history.cancel_transaction() {
			self.scene = snap.scene;
			self.selected_index = snap.selected_index;
			true
		} else {
			false
		}
	}

	pub fn reload_viewport_scene(&self) {
		self
			.vp_ctrl
			.load_scene(self.scene.clone(), self.entry.project_dir.clone(), Some(self.navmesh_path()));
	}

	/// Whether the open tab is a prefab, which may not hold an Environment entity or scene settings.
	pub fn editing_prefab(&self) -> bool {
		self.entry.scene_path.to_string_lossy().ends_with(".mprefab.ron")
	}

	/// Index of the scene's Environment entity; one is added when the scene has none.
	pub fn environment_index(&mut self) -> Result<usize, String> {
		if self.editing_prefab() {
			return Err("Prefabs have no scene settings; open a scene to change them".into());
		}
		if let Some(i) = self.scene.entities.iter().position(|e| e.has(mochi::ecs::Environment::NAME)) {
			return Ok(i);
		}
		let entity = new_entity("Environment", Vec3::ZERO, vec![component(mochi::ecs::Environment)]);
		self.scene.entities.push(entity.clone());
		self.vp_ctrl.add_entity(entity);
		Ok(self.scene.entities.len() - 1)
	}

	/// Changes the scene setting `T` (a component of the Environment entity) and shows it in the viewport.
	pub fn edit_environment<T: Component>(&mut self, edit: impl FnOnce(&mut T)) -> Result<(), String> {
		let index = self.environment_index()?;
		let entity = &mut self.scene.entities[index];
		let mut settings: T = read_component(entity).unwrap_or_default();
		edit(&mut settings);
		mochi::asset::write_component(entity, &settings);
		self.dirty = true;
		self.vp_ctrl.set_component(index, T::NAME, settings.to_value());
		Ok(())
	}

	/// Whether the top-level entity at `index` is the scene's Environment, which is never deleted, duplicated or
	/// turned into a prefab.
	pub fn is_environment(&self, index: usize) -> bool {
		self.scene.entities.get(index).is_some_and(|e| e.has(mochi::ecs::Environment::NAME))
	}

	/// Where `mochi compile` (and the editor's bake) writes this scene's navmesh.
	pub fn navmesh_path(&self) -> std::path::PathBuf {
		let rel = self
			.entry
			.scene_path
			.strip_prefix(&self.entry.project_dir)
			.unwrap_or(&self.entry.scene_path)
			.to_string_lossy()
			.replace('\\', "/");
		self.entry.project_dir.join("target").join(mochi_files::asset_path::navmesh_path_for_scene(&rel))
	}

	pub fn sync_active_tab_from_live(&mut self) {
		if let Some(tab) = self.open_scenes.get_mut(self.active_scene_tab) {
			tab.entry = self.entry.clone();
			tab.scene = self.scene.clone();
			tab.selected_index = self.selected_index;
			tab.dirty = self.dirty;
			tab.camera = self.camera.clone();
		}
	}

	pub fn switch_to_scene_tab(&mut self, target_idx: usize) -> bool {
		if target_idx >= self.open_scenes.len() || target_idx == self.active_scene_tab {
			return false;
		}
		if let Some(cur) = self.open_scenes.get_mut(self.active_scene_tab) {
			cur.entry = self.entry.clone();
			cur.scene = self.scene.clone();
			cur.selected_index = self.selected_index;
			cur.dirty = self.dirty;
			cur.camera = self.camera.clone();
			std::mem::swap(&mut cur.history, &mut self.history);
		}
		self.active_scene_tab = target_idx;
		if let Some(next) = self.open_scenes.get_mut(target_idx) {
			self.entry = next.entry.clone();
			self.scene = next.scene.clone();
			self.selected_index = next.selected_index;
			self.dirty = next.dirty;
			self.camera = next.camera.clone();
			std::mem::swap(&mut next.history, &mut self.history);
		}
		self.vp_ctrl.set_selection(self.selected_index);
		self
			.vp_ctrl
			.update_camera(self.camera.yaw_deg, self.camera.pitch_deg, self.camera.distance, self.camera.target);
		self.reload_viewport_scene();
		true
	}

	pub fn open_or_focus_scene(&mut self, scene_path: std::path::PathBuf) -> Result<String, String> {
		let canon_target = std::fs::canonicalize(&scene_path).unwrap_or_else(|_| scene_path.clone());
		if let Some(existing_idx) = self
			.open_scenes
			.iter()
			.position(|t| std::fs::canonicalize(&t.entry.scene_path).unwrap_or_else(|_| t.entry.scene_path.clone()) == canon_target)
		{
			let title = self.open_scenes[existing_idx].entry.title.clone();
			self.switch_to_scene_tab(existing_idx);
			return Ok(format!("Switched to scene tab: {title}"));
		}

		let raw_txt = std::fs::read_to_string(&scene_path).map_err(|e| format!("Failed to read scene: {e}"))?;
		let parsed = Document::from_text(&raw_txt).map_err(|e| format!("Invalid .mscene.ron: {e}"))?;
		let title = scene_title(&scene_path);
		let display_path = scene_path
			.strip_prefix(&self.entry.project_dir)
			.unwrap_or(&scene_path)
			.to_string_lossy()
			.replace('\\', "/");
		let new_entry = SceneEntry {
			title: title.clone(),
			project_dir: self.entry.project_dir.clone(),
			scene_path,
			display_path,
		};
		let sel = (!parsed.entities.is_empty()).then_some(0);
		self.open_scenes.push(OpenSceneTab {
			entry: new_entry,
			scene: parsed,
			selected_index: sel,
			dirty: false,
			history: HistoryStack::default(),
			camera: OrbitCameraState::default(),
			dock_pane_id: None,
		});
		let new_idx = self.open_scenes.len() - 1;
		self.switch_to_scene_tab(new_idx);
		Ok(format!("Opened scene in new tab: {title}"))
	}

	pub fn close_scene_tab(&mut self, idx: usize) -> bool {
		if self.open_scenes.len() <= 1 || idx >= self.open_scenes.len() {
			return false;
		}
		if idx == self.active_scene_tab {
			let fallback = if idx > 0 { idx - 1 } else { 1 };
			self.switch_to_scene_tab(fallback);
		}
		self.open_scenes.remove(idx);
		if self.active_scene_tab > idx {
			self.active_scene_tab -= 1;
		}
		true
	}
}


pub fn clear_children(tree: &mut UiTree, parent_id: ObjectID) {
	let children = tree.nodes.get(parent_id).map(|n| n.children.clone()).unwrap_or_default();
	for child_id in children {
		tree.remove(child_id);
	}
}


/// A scene's title: its file name without the extensions.
pub fn scene_title(path: &std::path::Path) -> String {
	let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("Scene");
	name.split('.').next().unwrap_or(name).to_string()
}


pub fn entity_display_name(entity: &EntityDocument, index: usize) -> String {
	match entity.name() {
		Some(name) if !name.trim().is_empty() => name.to_string(),
		_ => format!("Entity #{index}"),
	}
}


pub fn entity_badge_and_color(entity: &EntityDocument) -> (&'static str, DColor) {
	if entity.prefab.is_some() {
		("Prefab", DColor::from(Color::new(0.45, 0.80, 0.85, 1.0)))
	} else if entity.has(Camera::NAME) {
		("Cam", DColor::from(Color::new(0.73, 0.53, 0.98, 1.0)))
	} else if [DirectionalLight::NAME, PointLight::NAME, SpotLight::NAME].iter().any(|n| entity.has(n)) {
		("Light", DColor::from(Color::new(0.95, 0.79, 0.30, 1.0)))
	} else if entity.has(ParticleEmitter::NAME) {
		("FX", DColor::from(Color::new(0.98, 0.56, 0.24, 1.0)))
	} else if entity.has(RigidBody::NAME) {
		("Phys", DColor::from(Color::new(0.32, 0.72, 0.41, 1.0)))
	} else if entity.has(Model::NAME) {
		("Mesh", DColor::from(Color::new(0.39, 0.66, 0.94, 1.0)))
	} else if entity.has(mochi::script::ScriptComponent::NAME) {
		("Script", DColor::from(Color::new(0.94, 0.56, 0.32, 1.0)))
	} else {
		("Node", DColor::from(MonetRole::OnSurfaceVariant))
	}
}


#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn test_freelook_preserves_eye_position() {
		let mut cam = OrbitCameraState::default();
		let eye_before = cam.eye_position();
		cam.freelook(40.0, -25.0);
		let eye_after = cam.eye_position();
		assert!((eye_before.x - eye_after.x).abs() < 1e-4);
		assert!((eye_before.y - eye_after.y).abs() < 1e-4);
		assert!((eye_before.z - eye_after.z).abs() < 1e-4);
	}

	#[test]
	fn test_pan_moves_target_perpendicular_to_view() {
		let mut cam = OrbitCameraState::default();
		let (_, _, forward) = cam.basis();
		let target_before = Vec3::new(cam.target[0], cam.target[1], cam.target[2]);
		cam.pan(30.0, -20.0);
		let target_after = Vec3::new(cam.target[0], cam.target[1], cam.target[2]);
		let delta = target_after - target_before;
		assert!(delta.dot(&delta) > 1e-6);
		assert!(delta.dot(&forward).abs() < 1e-4);
	}

	#[test]
	fn test_zoom_adjusts_distance_in_orbit_and_speed_in_freelook() {
		let mut cam = OrbitCameraState::default();
		let dist0 = cam.distance;
		let speed0 = cam.fly_speed;
		cam.zoom(32.0);
		assert!(cam.distance < dist0);
		assert!((cam.fly_speed - speed0).abs() < 1e-6);

		cam.drag_mode = CameraDragMode::Freelook;
		let dist1 = cam.distance;
		cam.zoom(32.0);
		assert!((cam.distance - dist1).abs() < 1e-6);
		assert!(cam.fly_speed > speed0);
	}

	#[test]
	fn test_step_fly_moves_only_in_freelook() {
		let mut cam = OrbitCameraState {
			key_w: true,
			..Default::default()
		};
		assert!(!cam.step_fly(0.016));

		cam.drag_mode = CameraDragMode::Freelook;
		let (_, _, forward) = cam.basis();
		let t0 = Vec3::new(cam.target[0], cam.target[1], cam.target[2]);
		assert!(cam.step_fly(0.1));
		let t1 = Vec3::new(cam.target[0], cam.target[1], cam.target[2]);
		let moved = (t1 - t0).normalize();
		assert!((moved.dot(&forward) - 1.0).abs() < 1e-4);
	}

	#[test]
	fn test_screen_ray_picks_closest_entity() {
		let cam = OrbitCameraState {
			yaw_deg: 0.0,
			pitch_deg: 0.0,
			distance: 10.0,
			target: [0.0, 0.0, 0.0],
			..Default::default()
		};
		let scene = Document {
			entities: vec![
				new_entity("Far", Vec3::new(0.0, 0.0, -4.0), Vec::new()),
				new_entity("Near", Vec3::new(0.0, 0.0, 2.0), Vec::new()),
			],
		};

		let (origin, dir) = cam.screen_ray(400.0, 300.0, 800.0, 600.0).unwrap();
		assert_eq!(pick_entity_from_scene(&scene, origin, dir), Some(1));

		// Clicking far corner misses all entities
		let (origin_miss, dir_miss) = cam.screen_ray(5.0, 5.0, 800.0, 600.0).unwrap();
		assert_eq!(pick_entity_from_scene(&scene, origin_miss, dir_miss), None);
	}

	#[test]
	fn history_stack_merges_continuous_edits_and_supports_transactions() {
		let mut stack = HistoryStack::default();
		let named = |name: &str| Document {
			entities: vec![new_entity(name, Vec3::ZERO, Vec::new())],
		};
		let mut scene = named("Initial");

		// Three rapid slider updates with the same key must coalesce into a single undo entry
		stack.push_merged_snapshot(&scene, Some(0), "vec3:0:Pos", "Pos");
		scene = named("Drag1");
		stack.push_merged_snapshot(&scene, Some(0), "vec3:0:Pos", "Pos");
		scene = named("Drag2");
		stack.push_merged_snapshot(&scene, Some(0), "vec3:0:Pos", "Pos");
		assert_eq!(stack.undo.len(), 1);
		assert_eq!(stack.undo[0].scene.entities[0].name(), Some("Initial"));

		// A different key starts a new undo entry
		stack.push_merged_snapshot(&scene, Some(0), "vec3:0:Rot", "Rot");
		assert_eq!(stack.undo.len(), 2);

		// Explicit transaction absorbs nested pushes until commit
		scene = named("BeforeTx");
		stack.begin_transaction(&scene, Some(0), "Gizmo Drag");
		scene = named("MidTx");
		stack.push_snapshot(&scene, Some(0), "Nested");
		stack.push_merged_snapshot(&scene, Some(0), "k", "NestedMerged");
		assert_eq!(stack.undo.len(), 2);
		stack.commit_transaction();
		assert_eq!(stack.undo.len(), 3);
		assert_eq!(stack.undo[2].scene.entities[0].name(), Some("BeforeTx"));
	}
}
