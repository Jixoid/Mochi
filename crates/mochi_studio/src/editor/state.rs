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
use mochi::ecs::Component;
use mochi::physics::{BodyKind, BoxCollider, RigidBody};
use mochi::rendering::{Camera, DirectionalLight, MeshSource, Model, FogVolume, ParticleEmitter, PointLight, SpotLight, Sprite, SpriteAnimator, SubViewport, Tilemap, VoxelGiVolume};
use mochi_editor::scene_doc::{component, new_entity};
use mochi_files::document::EntityDocument;
use mochi_server::ClientScene;

use super::session::HostSession;
use nimbus::core::{ObjectID, UiTree, WindowHandle};
use nimbus::math::Color;
use nimbus::theme::{DColor, MonetRole, Theme};

use crate::projects::{LaunchOptions, SceneEntry};
use crate::scene_overlays::ViewportOverlayOptions;
use crate::viewport_renderer::{CameraView, ViewportController};


#[derive(Clone, Copy)]
pub struct EditorIds {
	pub titlebar: ObjectID,
	pub dock_area: ObjectID,
	pub hierarchy_pane: ObjectID,
	pub vfs_pane: ObjectID,
	pub welcome_pane: ObjectID,
	pub welcome_page: ObjectID,
	pub console_pane: ObjectID,
	pub profiler_pane: ObjectID,
	pub inspector_pane: ObjectID,
	pub scene_title: ObjectID,
	pub btn_pie_play: ObjectID,
	pub btn_pause: ObjectID,
	pub btn_step: ObjectID,
	pub btn_free: ObjectID,
	pub btn_2d: ObjectID,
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


/// How far before the target the 2D view begins and behind it ends.
pub const FLAT_DEPTH: f32 = 500.0;

#[derive(Clone)]
pub struct OrbitCameraState {
	pub yaw_deg: f32,
	pub pitch_deg: f32,
	pub distance: f32,
	pub target: [f32; 3],
	/// The 2D view: from the front, without perspective.
	pub flat: bool,
	pub drag_mode: CameraDragMode,
	pub fly_speed: f32,
	pub pointer: [f32; 2],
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
			flat: false,
			drag_mode: CameraDragMode::None,
			fly_speed: 6.0,
			pointer: [0.0; 2],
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
	pub fn view(&self) -> CameraView {
		CameraView {
			yaw_deg: self.yaw_deg,
			pitch_deg: self.pitch_deg,
			distance: self.distance,
			target: self.target,
			flat: self.flat,
		}
	}

	pub fn set_flat(&mut self, flat: bool) {
		self.flat = flat;
		(self.yaw_deg, self.pitch_deg) = if flat { (0.0, 0.0) } else { (25.0, 20.0) };
	}

	/// Where something dropped along the ray lands: on the ground, or on the XY plane in the 2D view.
	pub fn drop_point(&self, origin: Vec3<f32>, dir: Vec3<f32>) -> Vec3<f32> {
		let (from, along) = if self.flat { (origin.z, dir.z) } else { (origin.y, dir.y) };
		let t = -from / along;
		if t.is_finite() && (0.0..1000.0).contains(&t) {
			let round = |v: f32| (v * 100.0).round() / 100.0;
			let p = origin + dir * t;
			return Vec3::new(round(p.x), if self.flat { round(p.y) } else { 0.0 }, if self.flat { 0.0 } else { round(p.z) });
		}
		let [x, y, z] = self.target;
		Vec3::new(x, y, z)
	}

	/// Zooms so that what is under the pointer stays there (in the 2D view).
	pub fn zoom_at(&mut self, scroll_y: f32, x: f32, y: f32, width: f32, height: f32) {
		let before = self.flat.then(|| self.screen_ray(x, y, width, height)).flatten();
		self.zoom(scroll_y);
		if let (Some((before, _)), Some((after, _))) = (before, self.screen_ray(x, y, width, height)) {
			self.target[0] += before.x - after.x;
			self.target[1] += before.y - after.y;
		}
	}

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
		if self.flat {
			let half = self.distance * tan_half_fov;
			let origin = self.eye_position() + right * (ndc_x * aspect * half) + up * (ndc_y * half) - forward * FLAT_DEPTH;
			return Some((origin, forward));
		}
		let dir = (forward + right * (ndc_x * aspect * tan_half_fov) + up * (ndc_y * tan_half_fov)).normalize();
		Some((self.eye_position(), dir))
	}
}


#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntityPreset {
	Empty,
	DirectionalLight,
	PointLight,
	SpotLight,
	Camera,
	SubViewport,
	PhysicsCube,
	ParticleEmitter,
	FogVolume,
	VoxelGiVolume,
	Cube,
	Sphere,
	Plane,
	Sprite,
	AnimatedSprite,
	Tilemap,
	Camera2d,
	Character,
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
			Self::SubViewport => new_entity(
				format!("SubViewport_{index:02}"),
				Vec3::new(0.0, 2.0, 6.0),
				vec![component(Camera::default()), component(SubViewport::new(format!("view_{index:02}"), 512, 512))],
			),
			Self::ParticleEmitter => new_entity(
				format!("ParticleEmitter_{index:02}"),
				Vec3::new(0.0, 0.5, 0.0),
				vec![component(ParticleEmitter::default())],
			),
			Self::FogVolume => new_entity(format!("FogVolume_{index:02}"), Vec3::new(0.0, 2.0, 0.0), vec![component(FogVolume::default())]),
			Self::VoxelGiVolume => new_entity(format!("VoxelGiVolume_{index:02}"), Vec3::new(0.0, 3.0, 0.0), vec![component(VoxelGiVolume::default())]),
			Self::Cube => new_entity(format!("Cube_{index:02}"), Vec3::new(0.0, 0.5, 0.0), vec![component(Model::new(MeshSource::cube(1.0)))]),
			Self::Sphere => {
				let ball = MeshSource::Sphere { radius: 0.5, segments: 48, rings: 24 };
				new_entity(format!("Sphere_{index:02}"), Vec3::new(0.0, 0.5, 0.0), vec![component(Model::new(ball))])
			}
			Self::Plane => {
				let plane = MeshSource::Plane { size: mochi::math::Vec2::new(10.0, 10.0), double_sided: false, segments: 1 };
				new_entity(format!("Plane_{index:02}"), Vec3::ZERO, vec![component(Model::new(plane))])
			}
			Self::Sprite => new_entity(format!("Sprite_{index:02}"), Vec3::ZERO, vec![component(Sprite { size: [1.0, 1.0], ..Default::default() })]),
			Self::AnimatedSprite => new_entity(
				format!("AnimatedSprite_{index:02}"),
				Vec3::ZERO,
				vec![component(Sprite { size: [0.0, 2.0], pivot: [0.5, 0.0], ..Default::default() }), component(SpriteAnimator::default())],
			),
			Self::Tilemap => new_entity(
				format!("Tilemap_{index:02}"),
				Vec3::ZERO,
				vec![component(Sprite { size: [1.0, 1.0], ..Default::default() }), component(Tilemap::default())],
			),
			Self::Camera2d => new_entity(
				format!("Camera2D_{index:02}"),
				Vec3::new(0.0, 0.0, 20.0),
				vec![component(Camera { is_active: false, ..Camera::orthographic(12.0, 0.1, 100.0) })],
			),
			Self::Character => new_entity(
				format!("Character_{index:02}"),
				Vec3::new(0.0, 1.0, 0.0),
				vec![component(mochi::physics::CharacterController::default())],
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
	/// `None` for the active tab, whose scene is [`EditorState::scene`].
	pub scene: Option<ClientScene>,
	pub selected_index: Option<usize>,
	pub camera: OrbitCameraState,
	pub dock_pane_id: Option<ObjectID>,
}

pub type RunCommand = Arc<dyn Fn(&str) + Send + Sync>;

pub struct EditorState {
	pub ids: Option<EditorIds>,
	pub entry: SceneEntry,
	pub project_config: ProjectConfig,
	/// The host the scenes live on.
	/// What `entry` is while no scene is open.
	pub project: SceneEntry,
	pub session: HostSession,
	pub scene: ClientScene,
	pub selected_index: Option<usize>,
	/// Hierarchy positions of a selected entity below the scene entity `.0`; ignored once `selected_index` moves on.
	pub selected_child: Option<(usize, Vec<usize>)>,
	/// Every selected hierarchy position when there are several, see [`EditorState::selected_paths`].
	pub multi_selection: Vec<Vec<usize>>,
	pub entity_clipboard: super::selection::EntityClipboard,
	/// Runs a command of `actions::COMMANDS`.
	pub run_command: Option<RunCommand>,
	pub is_playing: bool,
	pub is_paused: bool,
	/// The project compiles before its game starts.
	pub is_preparing: bool,
	/// Play is seen through the editor's camera, which then has the keyboard and mouse.
	pub free_view: bool,
	pub viewport_size: (u32, u32),
	pub camera: OrbitCameraState,
	pub theme: Theme,
	pub launch_options: Arc<Mutex<LaunchOptions>>,
	pub vp_ctrl: ViewportController,
	pub add_component_choice: usize,
	pub overlays: ViewportOverlayOptions,
	pub settings_window: Option<WindowHandle>,
	pub open_scenes: Vec<OpenSceneTab>,
	pub active_scene_tab: usize,
	pub qw_server: super::code_qw::QwServer,
	pub code_tabs: Vec<super::code_tab::CodeTab>,
	pub asset_tabs: Vec<super::asset_tab::AssetTab>,
	/// The pane of the asset tab in front; `None` while a scene is.
	pub active_asset: Option<ObjectID>,
	/// The timeline that the viewport shows the scene with.
	pub posing: Option<super::posing::Posing>,
	pub profiler: super::profiler::FrameProfiler,
	pub previews: crate::preview::Previews,
	pub console: super::console::ConsoleBuffer,
	/// Where the last click in the viewport was, and what lay under it.
	pub last_pick: Option<([f32; 2], Vec<usize>)>,
	pub component_clipboard: Vec<(String, mochi::reflect::Value)>,
	pub shader_builder: super::shader_builder::ShaderBuilderState,
	pub last_saved_dock_layout: String,
	/// Project path of the file or folder last picked in the asset browser.
	pub vfs_selection: Option<String>,
}

impl EditorState {
	/// Whether the scene has sprites or tilemaps but no models: it opens in the 2D view.
	pub fn shows_only_2d(&mut self) -> bool {
		let (mut flat, mut solid) = (false, false);
		mochi_editor::visit(&self.view(), &mut |node, _, _| {
			flat |= node.entity.has(Sprite::NAME);
			solid |= node.entity.has(Model::NAME);
		});
		flat && !solid
	}

	pub fn backend_summary(&self) -> String {
		let rhi = mochi::core::select_rhi_builder(self.project_config.rhi.as_deref());
		let phi = mochi::core::select_phi_builder(self.project_config.phi.as_deref());
		let ahi = mochi::core::select_ahi_builder(self.project_config.ahi.as_deref());
		format!("RHI: {}, PHI: {}, AHI: {}", rhi.id, phi.id, ahi.id)
	}

	pub fn reload_viewport_scene(&self) {
		self
			.vp_ctrl
			.load_scene(self.scene.document().clone(), self.entry.project_dir.clone(), Some(self.navmesh_path()));
	}

	/// Whether the open tab is a prefab, which may not hold an Environment entity or scene settings.
	pub fn editing_prefab(&self) -> bool {
		self.entry.scene_path.to_string_lossy().ends_with(".mprefab.ron")
	}

	/// Changes the scene setting `T` (a component of the Environment entity, added when the scene has none).
	pub fn edit_environment<T: Component>(&mut self, label: &str, edit: impl FnOnce(&mut T)) -> Result<(), String> {
		if self.editing_prefab() {
			return Err("Prefabs have no scene settings; open a scene to change them".into());
		}
		self.edit(label, None, |tx| tx.edit_environment(edit))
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

	pub fn has_scene(&self) -> bool {
		!self.scene.key().path.is_empty()
	}

	pub fn sync_active_tab_from_live(&mut self) {
		if let Some(tab) = self.open_scenes.get_mut(self.active_scene_tab) {
			tab.entry = self.entry.clone();
			tab.selected_index = self.selected_index;
			tab.camera = self.camera.clone();
		}
	}

	pub fn switch_to_scene_tab(&mut self, target_idx: usize) -> bool {
		let has_scene = self.has_scene();
		if target_idx >= self.open_scenes.len() || (has_scene && target_idx == self.active_scene_tab) {
			return false;
		}
		let Some(next_scene) = self.open_scenes[target_idx].scene.take() else {
			return false;
		};
		if has_scene {
			self.sync_active_tab_from_live();
		}
		let previous = std::mem::replace(&mut self.scene, next_scene);
		if has_scene && let Some(cur) = self.open_scenes.get_mut(self.active_scene_tab) {
			cur.scene = Some(previous);
		}
		self.active_scene_tab = target_idx;
		let next = &self.open_scenes[target_idx];
		self.entry = next.entry.clone();
		self.selected_index = next.selected_index;
		self.selected_child = None;
		self.multi_selection.clear();
		self.camera = next.camera.clone();
		self.session.focus(self.scene.key());
		self.vp_ctrl.set_selection(self.selected_index);
		self
			.vp_ctrl
			.update_camera(self.camera.view());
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

		let display_path = scene_path
			.strip_prefix(&self.entry.project_dir)
			.map_err(|_| "Only scenes of this project can be opened".to_string())?
			.to_string_lossy()
			.replace('\\', "/");
		let scene = self.session.open_scene(&display_path)?;
		let title = scene_title(&scene_path);
		let new_entry = SceneEntry {
			title: title.clone(),
			project_dir: self.entry.project_dir.clone(),
			scene_path,
			display_path,
		};
		let sel = (!scene.entities.is_empty()).then_some(0);
		self.open_scenes.push(OpenSceneTab {
			entry: new_entry,
			scene: Some(scene),
			selected_index: sel,
			camera: OrbitCameraState::default(),
			dock_pane_id: None,
		});
		let new_idx = self.open_scenes.len() - 1;
		self.switch_to_scene_tab(new_idx);
		if self.shows_only_2d() {
			self.camera.set_flat(true);
			self.vp_ctrl.update_camera(self.camera.view());
		}
		Ok(format!("Opened scene in new tab: {title}"))
	}

	pub fn close_scene_tab(&mut self, idx: usize) -> bool {
		if idx >= self.open_scenes.len() || (self.is_playing && idx == self.active_scene_tab) {
			return false;
		}
		if self.open_scenes.len() == 1 {
			let Ok(none) = self.session.no_scene() else { return false };
			let closed = std::mem::replace(&mut self.scene, none);
			self.session.close_scene(closed.key());
			self.open_scenes.clear();
			self.active_scene_tab = 0;
			self.entry = self.project.clone();
			(self.selected_index, self.selected_child) = (None, None);
			self.multi_selection.clear();
			self.vp_ctrl.set_selection(None);
			self.reload_viewport_scene();
			return true;
		}
		if idx == self.active_scene_tab {
			let fallback = if idx > 0 { idx - 1 } else { 1 };
			self.switch_to_scene_tab(fallback);
		}
		let closed = self.open_scenes.remove(idx);
		if let Some(scene) = &closed.scene {
			self.session.close_scene(scene.key());
		}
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
	} else if entity.has(SubViewport::NAME) {
		("View", DColor::from(Color::new(0.73, 0.53, 0.98, 1.0)))
	} else if entity.has(Camera::NAME) {
		("Cam", DColor::from(Color::new(0.73, 0.53, 0.98, 1.0)))
	} else if [DirectionalLight::NAME, PointLight::NAME, SpotLight::NAME].iter().any(|n| entity.has(n)) {
		("Light", DColor::from(Color::new(0.95, 0.79, 0.30, 1.0)))
	} else if [ParticleEmitter::NAME, FogVolume::NAME, VoxelGiVolume::NAME].iter().any(|n| entity.has(n)) {
		("FX", DColor::from(Color::new(0.98, 0.56, 0.24, 1.0)))
	} else if entity.has(Tilemap::NAME) {
		("Tiles", DColor::from(Color::new(0.93, 0.48, 0.67, 1.0)))
	} else if entity.has(Sprite::NAME) {
		("Sprite", DColor::from(Color::new(0.93, 0.48, 0.67, 1.0)))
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
	fn the_2d_view_zooms_at_the_pointer() {
		let mut cam = OrbitCameraState::default();
		cam.set_flat(true);
		let at = |cam: &OrbitCameraState| cam.screen_ray(700.0, 100.0, 800.0, 600.0).unwrap().0;
		let before = at(&cam);
		cam.zoom_at(96.0, 700.0, 100.0, 800.0, 600.0);
		let after = at(&cam);
		assert!(cam.distance < 10.0 && cam.target[0] > 0.5);
		assert!((before.x - after.x).abs() < 1e-3 && (before.y - after.y).abs() < 1e-3);
	}
}
