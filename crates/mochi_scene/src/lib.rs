// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


pub mod animation;
pub mod audio;
pub mod character;
pub mod components;
pub mod ik;
pub mod mesh;
pub mod navigation;
pub mod particles;
pub mod tween;

pub use animation::*;
pub use audio::*;
pub use character::*;
pub use components::*;
pub use ik::*;
pub use mesh::*;
pub use navigation::{NavAgentComponent, NavAgentRequest, NavLinkComponent, NavObstacleComponent};
pub use particles::*;
pub use tween::*;
pub use hecs::Entity;


#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(i32)]
pub enum Tonemapper {
	#[default]
	Aces = 0,
	Agx = 1,
	Reinhard = 2,
	Neutral = 3,
	None = 4,
}

impl Tonemapper {
	pub fn from_i32(val: i32) -> Self {
		match val {
			1 => Self::Agx,
			2 => Self::Reinhard,
			3 => Self::Neutral,
			4 => Self::None,
			_ => Self::Aces,
		}
	}

	pub fn to_i32(self) -> i32 {
		self as i32
	}

	pub fn to_u32(self) -> u32 {
		self as u32
	}
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum PostProcessInjection {
	#[default]
	BeforeTonemap,
	AfterTonemap,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CustomPostProcessStage {
	pub name: String,
	pub shader_asset: String,
	pub injection: PostProcessInjection,
	pub enabled: bool,
	pub params: [f32; 8],
	pub spirv: Option<std::sync::Arc<Vec<u8>>>,
	pub dxil: Option<std::sync::Arc<Vec<u8>>>,
}

impl Default for CustomPostProcessStage {
	fn default() -> Self {
		Self {
			name: "Custom Stage".to_string(),
			shader_asset: String::new(),
			injection: PostProcessInjection::BeforeTonemap,
			enabled: true,
			params: [0.0; 8],
			spirv: None,
			dxil: None,
		}
	}
}

#[derive(Debug, Clone, PartialEq)]
pub struct PostProcessSettings {
	pub tonemapper: Tonemapper,
	pub exposure: f32,
	pub bloom_enabled: bool,
	pub bloom_threshold: f32,
	pub bloom_soft_knee: f32,
	pub bloom_intensity: f32,
	pub bloom_radius: f32,
	pub contrast: f32,
	pub saturation: f32,
	pub temperature: f32,
	pub tint: f32,
	pub vignette_intensity: f32,
	pub vignette_smoothness: f32,
	pub ssao_enabled: bool,
	pub ssao_radius: f32,
	pub ssao_bias: f32,
	pub ssao_intensity: f32,
	pub auto_exposure_enabled: bool,
	pub auto_exposure_min_ev: f32,
	pub auto_exposure_max_ev: f32,
	pub auto_exposure_speed_up: f32,
	pub auto_exposure_speed_down: f32,
	pub motion_blur_enabled: bool,
	pub motion_blur_intensity: f32,
	pub dof_enabled: bool,
	pub dof_focus_distance: f32,
	pub dof_aperture: f32,
	pub dof_max_blur: f32,
	pub custom_stages: Vec<CustomPostProcessStage>,
}

impl PostProcessSettings {
	pub fn add_custom_stage(&mut self, stage: CustomPostProcessStage) {
		self.custom_stages.push(stage);
	}

	pub fn remove_custom_stage(&mut self, index: usize) -> Option<CustomPostProcessStage> {
		if index < self.custom_stages.len() {
			Some(self.custom_stages.remove(index))
		} else {
			None
		}
	}

	pub fn has_active_custom_stages(&self, injection: PostProcessInjection) -> bool {
		self.custom_stages.iter().any(|s| {
			s.enabled
				&& s.injection == injection
				&& (s.spirv.as_ref().is_some_and(|b| !b.is_empty()) || s.dxil.as_ref().is_some_and(|b| !b.is_empty()))
		})
	}
}

impl Default for PostProcessSettings {
	fn default() -> Self {
		Self {
			tonemapper: Tonemapper::Aces,
			exposure: 1.0,
			bloom_enabled: true,
			bloom_threshold: 1.0,
			bloom_soft_knee: 0.5,
			bloom_intensity: 0.04,
			bloom_radius: 1.0,
			contrast: 1.0,
			saturation: 1.0,
			temperature: 0.0,
			tint: 0.0,
			vignette_intensity: 0.0,
			vignette_smoothness: 0.5,
			ssao_enabled: true,
			ssao_radius: 0.5,
			ssao_bias: 0.025,
			ssao_intensity: 1.2,
			auto_exposure_enabled: false,
			auto_exposure_min_ev: -4.0,
			auto_exposure_max_ev: 8.0,
			auto_exposure_speed_up: 3.0,
			auto_exposure_speed_down: 1.0,
			motion_blur_enabled: false,
			motion_blur_intensity: 0.5,
			dof_enabled: false,
			dof_focus_distance: 10.0,
			dof_aperture: 0.15,
			dof_max_blur: 8.0,
			custom_stages: Vec::new(),
		}
	}
}


#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(i32)]
pub enum SkyMode {
	SolidColor = 0,
	#[default]
	Procedural = 1,
	Hdri = 2,
}

impl SkyMode {
	pub fn from_i32(val: i32) -> Self {
		match val {
			0 => Self::SolidColor,
			2 => Self::Hdri,
			_ => Self::Procedural,
		}
	}

	pub fn to_i32(self) -> i32 {
		self as i32
	}
}

#[derive(Debug, Clone, PartialEq)]
pub struct SkySettings {
	pub mode: SkyMode,
	pub hdri_path: String,
	pub ibl_intensity: f32,
	pub sky_intensity: f32,
	pub rotation_deg: f32,
	pub sync_with_directional_light: bool,
	pub sun_elevation_deg: f32,
	pub sun_azimuth_deg: f32,
	pub sun_intensity: f32,
	pub sun_size_deg: f32,
	pub rayleigh_scale: f32,
	pub mie_scale: f32,
	pub ground_color: [f32; 3],
}

impl Default for SkySettings {
	fn default() -> Self {
		Self {
			mode: SkyMode::Procedural,
			hdri_path: String::new(),
			ibl_intensity: 1.0,
			sky_intensity: 1.0,
			rotation_deg: 0.0,
			sync_with_directional_light: true,
			sun_elevation_deg: 35.0,
			sun_azimuth_deg: 135.0,
			sun_intensity: 20.0,
			sun_size_deg: 1.5,
			rayleigh_scale: 1.0,
			mie_scale: 1.0,
			ground_color: [0.15, 0.14, 0.13],
		}
	}
}


#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FogSettings {
	pub enabled: bool,
	pub color: [f32; 3],
	pub density: f32,
	pub height_falloff: f32,
	pub base_height: f32,
	pub start_distance: f32,
	pub max_opacity: f32,
	pub use_sky_color: bool,
	pub sun_scattering: f32,
}

impl Default for FogSettings {
	fn default() -> Self {
		Self {
			enabled: false,
			color: [0.55, 0.62, 0.72],
			density: 0.02,
			height_falloff: 0.2,
			base_height: 0.0,
			start_distance: 0.0,
			max_opacity: 1.0,
			use_sky_color: false,
			sun_scattering: 0.5,
		}
	}
}


pub struct Scene {
	world: hecs::World,
	ambient_color: [f32; 4],
	post_process: PostProcessSettings,
	sky: SkySettings,
	fog: FogSettings,
	tweens: TweenSystem,
	navmesh: Option<mochi_nav::NavMesh>,
	nav_agents: navigation::NavAgents,
}

impl Scene {
	pub fn new() -> Self {
		Self {
			world: hecs::World::new(),
			ambient_color: [0.03, 0.03, 0.03, 1.0],
			post_process: PostProcessSettings::default(),
			sky: SkySettings::default(),
			fog: FogSettings::default(),
			tweens: TweenSystem::default(),
			navmesh: None,
			nav_agents: navigation::NavAgents::default(),
		}
	}

	pub fn navmesh(&self) -> Option<&mochi_nav::NavMesh> {
		self.navmesh.as_ref()
	}

	pub fn navmesh_mut(&mut self) -> Option<&mut mochi_nav::NavMesh> {
		self.navmesh.as_mut()
	}

	/// Replaces the navmesh; agents re-join the new one on the next navigation update.
	pub fn set_navmesh(&mut self, navmesh: Option<mochi_nav::NavMesh>) {
		self.nav_agents.reset(&mut self.world);
		self.navmesh = navmesh;
	}

	/// Steers every `NavAgentComponent` over the navmesh and moves its entity.
	pub fn update_navigation(&mut self, dt: f32, physics: Option<&mut mochi_phi::PhysicsWorld>) {
		self.nav_agents.update(&mut self.world, self.navmesh.as_mut(), physics, dt);
	}

	pub fn tweens(&self) -> &TweenSystem {
		&self.tweens
	}

	pub fn tweens_mut(&mut self) -> &mut TweenSystem {
		&mut self.tweens
	}

	/// Disjoint mutable parts, for code that edits entities while using tweens or navigation (scripts).
	pub fn parts_mut(&mut self) -> (&mut hecs::World, &mut TweenSystem, Option<&mut mochi_nav::NavMesh>) {
		(&mut self.world, &mut self.tweens, self.navmesh.as_mut())
	}

	pub fn update_tweens(&mut self, dt: f32) {
		self.tweens.update(&mut self.world, dt);
	}

	pub fn ambient_color(&self) -> [f32; 4] {
		self.ambient_color
	}

	pub fn set_ambient_color(&mut self, color: [f32; 4]) {
		self.ambient_color = color;
	}

	pub fn post_process(&self) -> &PostProcessSettings {
		&self.post_process
	}

	pub fn post_process_mut(&mut self) -> &mut PostProcessSettings {
		&mut self.post_process
	}

	pub fn set_post_process(&mut self, settings: PostProcessSettings) {
		self.post_process = settings;
	}

	pub fn sky(&self) -> &SkySettings {
		&self.sky
	}

	pub fn sky_mut(&mut self) -> &mut SkySettings {
		&mut self.sky
	}

	pub fn set_sky(&mut self, settings: SkySettings) {
		self.sky = settings;
	}

	pub fn fog(&self) -> &FogSettings {
		&self.fog
	}

	pub fn fog_mut(&mut self) -> &mut FogSettings {
		&mut self.fog
	}

	pub fn set_fog(&mut self, settings: FogSettings) {
		self.fog = settings;
	}

	/// Evaluates all `AnimationPlayerComponent`s (and optional `IkComponent`s) and updates their `SkeletonComponent` joint matrices.
	pub fn update_animations(&mut self, dt: f32) {
		for (_entity, (animator, skeleton, ik)) in self
			.world
			.query_mut::<(&mut AnimatorComponent, &mut SkeletonComponent, Option<&IkComponent>)>()
		{
			animator.evaluate(dt, skeleton, ik);
		}
		for (_entity, (player, skeleton, ik)) in self
			.world
			.query_mut::<(&mut AnimationPlayerComponent, &mut SkeletonComponent, Option<&IkComponent>)>()
			.without::<&AnimatorComponent>()
		{
			player.evaluate_with_ik(dt, skeleton, ik);
		}
	}

	/// Advances all `ParticleEmitterComponent`s using their entity's world transform
	pub fn update_particles(&mut self, dt: f32) {
		for (_entity, (emitter, global, local)) in self.world.query_mut::<(
			&mut ParticleEmitterComponent,
			Option<&GlobalTransformComponent>,
			Option<&TransformComponent>,
		)>() {
			let matrix = global
				.map(GlobalTransformComponent::matrix)
				.or_else(|| local.map(TransformComponent::matrix))
				.unwrap_or(mochi_math::Mat4x4::IDENTITY);
			emitter.update(dt, matrix);
		}
	}

	pub fn world(&self) -> &hecs::World {
		&self.world
	}

	pub fn world_mut(&mut self) -> &mut hecs::World {
		&mut self.world
	}

	pub fn spawn(&mut self, components: impl hecs::DynamicBundle) -> Entity {
		self.world.spawn(components)
	}

	pub fn despawn(&mut self, entity: Entity) -> Result<(), hecs::NoSuchEntity> {
		self.remove_parent(entity);
		if let Ok(children) = self.world.get::<&Children>(entity).map(|c| c.0.clone()) {
			for child in children {
				if self.world.get::<&SubmeshPart>(child).is_ok() {
					let _ = self.world.despawn(child);
				} else {
					let _ = self.world.remove_one::<Parent>(child);
				}
			}
		}
		self.world.despawn(entity)
	}

	/// Reparents `child` under `parent`, maintaining both [`Parent`] and [`Children`] components.
	/// Returns `false` if `child == parent`, either entity does not exist, or reparenting would create a cycle.
	pub fn set_parent(&mut self, child: Entity, parent: Entity) -> bool {
		if child == parent || !self.world.contains(child) || !self.world.contains(parent) {
			return false;
		}

		// Prevent cycles: walk up from `parent` to verify `child` is not an ancestor.
		let mut cursor = Some(parent);
		while let Some(e) = cursor {
			if e == child {
				return false;
			}
			cursor = self.world.get::<&Parent>(e).ok().map(|p| p.0);
		}

		// Detach from previous parent if any.
		self.remove_parent(child);

		let _ = self.world.insert_one(child, Parent(parent));
		if let Ok(mut children) = self.world.get::<&mut Children>(parent) {
			if !children.0.contains(&child) {
				children.0.push(child);
			}
		} else {
			let _ = self.world.insert_one(parent, Children(vec![child]));
		}
		true
	}

	/// Detaches `child` from its current [`Parent`] (if any), making it a root entity.
	pub fn remove_parent(&mut self, child: Entity) {
		let old_parent = self.world.get::<&Parent>(child).ok().map(|p| p.0);
		if let Some(p) = old_parent {
			let _ = self.world.remove_one::<Parent>(child);
			if let Ok(mut children) = self.world.get::<&mut Children>(p) {
				children.0.retain(|&c| c != child);
			}
		}
	}

	/// Propagates local [`TransformComponent`]s down the [`Parent`]/[`Children`] hierarchy
	/// into [`GlobalTransformComponent`] for all entities with a [`TransformComponent`].
	pub fn propagate_transforms(&mut self) {
		use std::collections::HashSet;

		// Collect root entities (those with TransformComponent and no Parent, or whose Parent is missing).
		let mut roots: Vec<(Entity, mochi_math::Mat4x4<f32>)> = Vec::new();
		for (entity, (tf, parent)) in self.world.query::<(&TransformComponent, Option<&Parent>)>().iter() {
			let is_root = match parent {
				None => true,
				Some(p) => !self.world.contains(p.0),
			};
			if is_root {
				roots.push((entity, tf.matrix()));
			}
		}

		let mut updates: Vec<(Entity, GlobalTransformComponent)> = Vec::with_capacity(roots.len());
		let mut stack: Vec<(Entity, mochi_math::Mat4x4<f32>)> = roots;
		let mut visited: HashSet<Entity> = HashSet::new();

		while let Some((entity, global_mat)) = stack.pop() {
			if !visited.insert(entity) {
				continue;
			}
			updates.push((entity, GlobalTransformComponent(global_mat)));

			if let Ok(children) = self.world.get::<&Children>(entity) {
				for &child in &children.0 {
					let local_mat = self
						.world
						.get::<&TransformComponent>(child)
						.map(|t| t.matrix())
						.unwrap_or(mochi_math::Mat4x4::IDENTITY);
					stack.push((child, global_mat * local_mat));
				}
			}
		}

		for (entity, global_tf) in updates {
			if let Ok(mut existing) = self.world.get::<&mut GlobalTransformComponent>(entity) {
				*existing = global_tf;
			} else {
				let _ = self.world.insert_one(entity, global_tf);
			}
		}
	}

	pub fn active_camera(&self) -> Option<(Entity, TransformComponent, CameraComponent)> {
		for (entity, (transform, camera)) in self.world.query::<(&TransformComponent, &CameraComponent)>().iter() {
			if camera.is_active {
				return Some((entity, *transform, *camera));
			}
		}
		None
	}
}

impl Default for Scene {
	fn default() -> Self {
		Self::new()
	}
}

#[cfg(test)]
mod hierarchy_tests {
	use super::*;
	use mochi_math::{Quat, Rad, Transform, Vec3};

	#[test]
	fn propagate_transforms_computes_world_matrices_and_rejects_cycles() {
		let mut scene = Scene::new();
		let root = scene.spawn((TransformComponent(Transform::new(
			Vec3::new(10.0, 0.0, 0.0),
			Quat::from_axis_angle(Vec3::new(0.0, 1.0, 0.0), Rad::new(std::f32::consts::FRAC_PI_2)),
			Vec3::new(1.0, 1.0, 1.0),
		)),));
		let child = scene.spawn((TransformComponent::new(Vec3::new(0.0, 0.0, -5.0)),));
		let grandchild = scene.spawn((TransformComponent::new(Vec3::new(0.0, 2.0, 0.0)),));

		assert!(scene.set_parent(child, root));
		assert!(scene.set_parent(grandchild, child));
		// Self-parenting and cycle must be rejected
		assert!(!scene.set_parent(root, root));
		assert!(!scene.set_parent(root, grandchild));

		scene.propagate_transforms();

		// Rotating (0, 0, -5) by +90 deg around Y gives (-5, 0, 0), plus root (10, 0, 0) = (5, 0, 0)
		let child_pos = scene.world().get::<&GlobalTransformComponent>(child).unwrap().translation();
		assert!(
			(child_pos.x - 5.0).abs() < 1e-4 && child_pos.y.abs() < 1e-4 && child_pos.z.abs() < 1e-4,
			"got {child_pos:?}"
		);

		let grand_pos = scene.world().get::<&GlobalTransformComponent>(grandchild).unwrap().translation();
		assert!(
			(grand_pos.x - 5.0).abs() < 1e-4 && (grand_pos.y - 2.0).abs() < 1e-4 && grand_pos.z.abs() < 1e-4,
			"got {grand_pos:?}"
		);

		// Detaching child makes it a root again
		scene.remove_parent(child);
		scene.propagate_transforms();
		let detached_pos = scene.world().get::<&GlobalTransformComponent>(child).unwrap().translation();
		assert!((detached_pos.z - (-5.0)).abs() < 1e-4 && detached_pos.x.abs() < 1e-4);
	}
}
