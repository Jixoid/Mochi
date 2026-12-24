// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::collections::HashSet;
use mochi_ecs::{Entity, LocalTransform, World};
use mochi_math::{Ease, Quat, Vec3, Vec4};
use mochi_material::MaterialInstance;
use mochi_rendering::{Camera, DirectionalLight, MeshRenderer, PointLight, SpotLight, Sprite};
use crate::ScriptVars;


pub type TweenId = u64;


/// What a tween animates. Material properties give the entity a material of its own.
#[derive(Clone, Debug, PartialEq)]
pub enum TweenProperty {
	Position,
	/// Value is a quaternion `(x, y, z, w)`; interpolated with slerp.
	Rotation,
	Scale,
	/// Point, spot or directional light color (RGB).
	LightColor,
	LightIntensity,
	/// Point or spot light radius.
	LightRadius,
	/// Where a directional light shines to.
	LightDirection,
	CameraFov,
	/// World units from the bottom to the top of an orthographic camera's view.
	CameraOrthoHeight,
	/// RGBA.
	SpriteColor,
	/// Width and height in world units.
	SpriteSize,
	/// x, y, width and height in pixels of the shown part of the image.
	SpriteRegion,
	/// RGBA.
	MaterialBaseColor,
	/// RGB + intensity.
	MaterialEmissive,
	MaterialRoughness,
	MaterialMetallic,
	/// A parameter of the material (`params` in its `.mmaterial.ron`).
	MaterialParam(String),
	/// A numeric script variable (`ScriptVars`).
	ScriptVar(String),
}

impl TweenProperty {
	fn is_rotation(&self) -> bool {
		matches!(self, Self::Rotation)
	}
}


/// Up to four components; unused ones are ignored by the property.
pub type TweenValue = [f32; 4];

pub fn vec3_value(v: Vec3<f32>) -> TweenValue {
	[v.x, v.y, v.z, 0.0]
}

pub fn quat_value(q: Quat<f32>) -> TweenValue {
	[q.x, q.y, q.z, q.w]
}

fn value_quat(v: TweenValue) -> Quat<f32> {
	Quat {
		x: v[0],
		y: v[1],
		z: v[2],
		w: v[3],
	}
}


#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum TweenLoop {
	#[default]
	Once,
	/// Restarts from the start value; `0` repeats forever.
	Restart(u32),
	/// Plays forward then backward; each direction counts as one cycle. `0` repeats forever.
	PingPong(u32),
}


#[derive(Clone, Debug, PartialEq)]
pub struct Tween {
	pub target: Entity,
	pub property: TweenProperty,
	/// `None` = the property's value when the tween starts (after its delay).
	pub from: Option<TweenValue>,
	pub to: TweenValue,
	pub duration: f32,
	pub delay: f32,
	pub ease: Ease,
	pub looping: TweenLoop,
	/// `to` is an offset from the start value (added; composed for rotations).
	pub relative: bool,
}

impl Tween {
	pub fn new(target: Entity, property: TweenProperty, to: TweenValue, duration: f32) -> Self {
		Self {
			target,
			property,
			from: None,
			to,
			duration: duration.max(0.0),
			delay: 0.0,
			ease: Ease::Linear,
			looping: TweenLoop::Once,
			relative: false,
		}
	}

	pub fn ease(mut self, ease: Ease) -> Self {
		self.ease = ease;
		self
	}

	pub fn delay(mut self, delay: f32) -> Self {
		self.delay = delay.max(0.0);
		self
	}

	pub fn from(mut self, from: TweenValue) -> Self {
		self.from = Some(from);
		self
	}

	pub fn relative(mut self) -> Self {
		self.relative = true;
		self
	}

	pub fn looping(mut self, looping: TweenLoop) -> Self {
		self.looping = looping;
		self
	}
}


struct Active {
	id: TweenId,
	tween: Tween,
	elapsed: f32,
	/// Resolved once the delay has passed.
	endpoints: Option<(TweenValue, TweenValue)>,
	cycle: u32,
	reverse: bool,
}

struct Pending {
	after: TweenId,
	id: TweenId,
	tween: Tween,
}


/// Drives property tweens on scene entities. Tweens whose target or component disappears end silently.
#[derive(Default)]
pub struct TweenSystem {
	active: Vec<Active>,
	pending: Vec<Pending>,
	paused: HashSet<TweenId>,
	next_id: TweenId,
}

impl TweenSystem {
	fn allocate_id(&mut self) -> TweenId {
		self.next_id += 1;
		self.next_id
	}

	pub fn add(&mut self, tween: Tween) -> TweenId {
		let id = self.allocate_id();
		self.start(id, tween);
		id
	}

	/// Starts `tween` when `after` finishes (or immediately if `after` is already done). Killing `after` cancels it.
	pub fn then(&mut self, after: TweenId, tween: Tween) -> TweenId {
		let id = self.allocate_id();
		if self.is_running(after) {
			self.pending.push(Pending { after, id, tween });
		} else {
			self.start(id, tween);
		}
		id
	}

	fn start(&mut self, id: TweenId, tween: Tween) {
		self.active.push(Active {
			id,
			tween,
			elapsed: 0.0,
			endpoints: None,
			cycle: 0,
			reverse: false,
		});
	}

	/// True while the tween is playing, waiting on its delay, or queued behind another tween.
	pub fn is_running(&self, id: TweenId) -> bool {
		self.active.iter().any(|a| a.id == id) || self.pending.iter().any(|p| p.id == id)
	}

	pub fn len(&self) -> usize {
		self.active.len() + self.pending.len()
	}

	pub fn is_empty(&self) -> bool {
		self.len() == 0
	}

	pub fn set_paused(&mut self, id: TweenId, paused: bool) {
		if paused {
			self.paused.insert(id);
		} else {
			self.paused.remove(&id);
		}
	}

	/// Stops a tween where it is; tweens chained after it are cancelled too.
	pub fn kill(&mut self, id: TweenId) {
		let mut doomed = vec![id];
		while let Some(d) = doomed.pop() {
			self.active.retain(|a| a.id != d);
			self.paused.remove(&d);
			let (cancel, keep): (Vec<Pending>, Vec<Pending>) =
				std::mem::take(&mut self.pending).into_iter().partition(|p| p.after == d || p.id == d);
			self.pending = keep;
			doomed.extend(cancel.into_iter().filter(|p| p.id != d).map(|p| p.id));
		}
	}

	/// Kills every tween targeting `entity`.
	pub fn kill_entity(&mut self, entity: Entity) {
		let ids: Vec<TweenId> = self
			.active
			.iter()
			.filter(|a| a.tween.target == entity)
			.map(|a| a.id)
			.chain(self.pending.iter().filter(|p| p.tween.target == entity).map(|p| p.id))
			.collect();
		for id in ids {
			self.kill(id);
		}
	}

	pub fn clear(&mut self) {
		self.active.clear();
		self.pending.clear();
		self.paused.clear();
	}

	pub fn update(&mut self, world: &mut World, dt: f32) {
		let mut finished = Vec::new();
		for a in &mut self.active {
			if self.paused.contains(&a.id) {
				continue;
			}
			if !step(a, world, dt) {
				finished.push(a.id);
			}
		}
		if finished.is_empty() {
			return;
		}
		self.active.retain(|a| !finished.contains(&a.id));
		for id in finished {
			self.paused.remove(&id);
			let (ready, waiting): (Vec<Pending>, Vec<Pending>) = std::mem::take(&mut self.pending).into_iter().partition(|p| p.after == id);
			self.pending = waiting;
			for p in ready {
				self.start(p.id, p.tween);
			}
		}
	}
}

/// Advances one tween. Returns false once it is finished (or its target is gone).
fn step(a: &mut Active, world: &mut World, dt: f32) -> bool {
	a.elapsed += dt;
	let t = &a.tween;
	if a.elapsed < t.delay {
		return world.contains(t.target);
	}

	let (start, end) = match a.endpoints {
		Some(e) => e,
		None => {
			let Some(current) = read(world, t.target, &t.property) else {
				return false;
			};
			let start = t.from.unwrap_or(current);
			let end = if t.relative { offset(&t.property, start, t.to) } else { t.to };
			a.endpoints = Some((start, end));
			(start, end)
		}
	};

	let duration = t.duration.max(1e-6);
	let mut local = a.elapsed - t.delay;
	let mut done = false;
	while local >= duration {
		let limit = match t.looping {
			TweenLoop::Once => 1,
			TweenLoop::Restart(n) | TweenLoop::PingPong(n) => n,
		};
		if limit != 0 && a.cycle + 1 >= limit {
			local = duration;
			done = true;
			break;
		}
		a.cycle += 1;
		local -= duration;
		a.elapsed -= duration;
		if matches!(t.looping, TweenLoop::PingPong(_)) {
			a.reverse = !a.reverse;
		}
	}

	let mut progress = local / duration;
	if a.reverse {
		progress = 1.0 - progress;
	}
	let k = t.ease.apply(progress);
	let value = interpolate(&t.property, start, end, k);
	write(world, t.target, &t.property, value) && !done
}

fn offset(property: &TweenProperty, start: TweenValue, delta: TweenValue) -> TweenValue {
	if property.is_rotation() {
		return quat_value(value_quat(start) * value_quat(delta));
	}
	[start[0] + delta[0], start[1] + delta[1], start[2] + delta[2], start[3] + delta[3]]
}

fn interpolate(property: &TweenProperty, a: TweenValue, b: TweenValue, k: f32) -> TweenValue {
	if property.is_rotation() {
		// Slerp is only defined on [0, 1]; overshooting curves extrapolate by nlerp-ing past the ends.
		let q = if (0.0..=1.0).contains(&k) {
			value_quat(a).slerp(value_quat(b), k)
		} else {
			value_quat(a).nlerp(value_quat(b), k)
		};
		return quat_value(q);
	}
	std::array::from_fn(|i| a[i] + (b[i] - a[i]) * k)
}

pub(crate) fn read(world: &World, e: Entity, property: &TweenProperty) -> Option<TweenValue> {
	let material = || world.get::<&MeshRenderer>(e).ok().map(|m| m.material.properties());
	Some(match property {
		TweenProperty::Position => vec3_value(world.get::<&LocalTransform>(e).ok()?.translation),
		TweenProperty::Rotation => quat_value(world.get::<&LocalTransform>(e).ok()?.rotation),
		TweenProperty::Scale => vec3_value(world.get::<&LocalTransform>(e).ok()?.scale),
		TweenProperty::LightColor => vec3_value(light_color(world, e)?),
		TweenProperty::LightIntensity => [light_intensity(world, e)?, 0.0, 0.0, 0.0],
		TweenProperty::LightRadius => {
			let r = world
				.get::<&PointLight>(e)
				.map(|l| l.radius)
				.or_else(|_| world.get::<&SpotLight>(e).map(|l| l.radius))
				.ok()?;
			[r, 0.0, 0.0, 0.0]
		}
		TweenProperty::LightDirection => vec3_value(world.get::<&DirectionalLight>(e).ok()?.direction),
		TweenProperty::CameraFov => [world.get::<&Camera>(e).ok()?.fov_deg, 0.0, 0.0, 0.0],
		TweenProperty::CameraOrthoHeight => [world.get::<&Camera>(e).ok()?.ortho_height, 0.0, 0.0, 0.0],
		TweenProperty::SpriteColor => world.get::<&Sprite>(e).ok()?.color,
		TweenProperty::SpriteSize => {
			let [w, h] = world.get::<&Sprite>(e).ok()?.size;
			[w, h, 0.0, 0.0]
		}
		TweenProperty::SpriteRegion => world.get::<&Sprite>(e).ok()?.region,
		TweenProperty::MaterialBaseColor => {
			let c = material()?.base_color;
			[c.x, c.y, c.z, c.w]
		}
		TweenProperty::MaterialEmissive => {
			let p = material()?;
			[p.emissive.x, p.emissive.y, p.emissive.z, p.emissive_intensity]
		}
		TweenProperty::MaterialRoughness => [material()?.roughness, 0.0, 0.0, 0.0],
		TweenProperty::MaterialMetallic => [material()?.metallic, 0.0, 0.0, 0.0],
		TweenProperty::MaterialParam(name) => world.get::<&MeshRenderer>(e).ok()?.material.param(name)?,
		TweenProperty::ScriptVar(name) => [world.get::<&ScriptVars>(e).ok()?.get(name).unwrap_or(0.0), 0.0, 0.0, 0.0],
	})
}

fn light_color(world: &World, e: Entity) -> Option<Vec3<f32>> {
	world
		.get::<&PointLight>(e)
		.map(|l| l.color)
		.or_else(|_| world.get::<&SpotLight>(e).map(|l| l.color))
		.or_else(|_| world.get::<&DirectionalLight>(e).map(|l| l.color))
		.ok()
}

fn light_intensity(world: &World, e: Entity) -> Option<f32> {
	world
		.get::<&PointLight>(e)
		.map(|l| l.intensity)
		.or_else(|_| world.get::<&SpotLight>(e).map(|l| l.intensity))
		.or_else(|_| world.get::<&DirectionalLight>(e).map(|l| l.intensity))
		.ok()
}

/// Applies `v`; false if the entity or the component carrying the property is gone.
pub(crate) fn write(world: &mut World, e: Entity, property: &TweenProperty, v: TweenValue) -> bool {
	let v3 = Vec3::new(v[0], v[1], v[2]);
	match property {
		TweenProperty::Position | TweenProperty::Rotation | TweenProperty::Scale => {
			let Ok(mut tf) = world.get::<&mut LocalTransform>(e) else {
				return false;
			};
			match property {
				TweenProperty::Position => tf.translation = v3,
				TweenProperty::Rotation => tf.rotation = value_quat(v).normalize(),
				_ => tf.scale = v3,
			}
			true
		}
		TweenProperty::LightColor | TweenProperty::LightIntensity | TweenProperty::LightRadius => {
			let color = matches!(property, TweenProperty::LightColor);
			let radius = matches!(property, TweenProperty::LightRadius);
			let mut any = false;
			if let Ok(mut l) = world.get::<&mut PointLight>(e) {
				match (color, radius) {
					(true, _) => l.color = v3,
					(_, true) => l.radius = v[0].max(0.0),
					_ => l.intensity = v[0].max(0.0),
				}
				any = true;
			}
			if let Ok(mut l) = world.get::<&mut SpotLight>(e) {
				match (color, radius) {
					(true, _) => l.color = v3,
					(_, true) => l.radius = v[0].max(0.0),
					_ => l.intensity = v[0].max(0.0),
				}
				any = true;
			}
			if !radius && let Ok(mut l) = world.get::<&mut DirectionalLight>(e) {
				if color {
					l.color = v3;
				} else {
					l.intensity = v[0].max(0.0);
				}
				any = true;
			}
			any
		}
		TweenProperty::LightDirection => {
			let length = v3.length();
			length > 1e-6 && world.get::<&mut DirectionalLight>(e).map(|mut l| l.direction = v3 / length).is_ok()
		}
		TweenProperty::CameraFov => world
			.get::<&mut Camera>(e)
			.map(|mut c| c.fov_deg = v[0].clamp(1.0, 179.0))
			.is_ok(),
		TweenProperty::CameraOrthoHeight => world.get::<&mut Camera>(e).map(|mut c| c.ortho_height = v[0].max(1e-3)).is_ok(),
		TweenProperty::SpriteColor => world.get::<&mut Sprite>(e).map(|mut s| s.color = v).is_ok(),
		TweenProperty::SpriteSize => world.get::<&mut Sprite>(e).map(|mut s| s.size = [v[0], v[1]]).is_ok(),
		TweenProperty::SpriteRegion => world.get::<&mut Sprite>(e).map(|mut s| s.region = v).is_ok(),
		TweenProperty::MaterialBaseColor
		| TweenProperty::MaterialEmissive
		| TweenProperty::MaterialRoughness
		| TweenProperty::MaterialMetallic => world
			.get::<&mut MeshRenderer>(e)
			.is_ok_and(|mut m| write_material(m.own_material(), property, v)),
		TweenProperty::MaterialParam(name) => world
			.get::<&mut MeshRenderer>(e)
			.is_ok_and(|mut m| m.material.param(name).is_some() && write_material(m.own_material(), property, v)),
		TweenProperty::ScriptVar(name) => {
			if !world.contains(e) {
				return false;
			}
			if let Ok(mut vars) = world.get::<&mut ScriptVars>(e) {
				vars.set(name.clone(), v[0]);
				return true;
			}
			let mut vars = ScriptVars::new();
			vars.set(name.clone(), v[0]);
			world.insert_one(e, vars).is_ok()
		}
	}
}


/// Applies `v` to the material of `e` for all that share it; false if `property` is not one of a material.
pub(crate) fn write_shared(world: &World, e: Entity, property: &TweenProperty, v: TweenValue) -> bool {
	world.get::<&MeshRenderer>(e).is_ok_and(|m| write_material(&m.material, property, v))
}

fn write_material(material: &MaterialInstance, property: &TweenProperty, v: TweenValue) -> bool {
	match property {
		TweenProperty::MaterialBaseColor => material.set_base_color(Vec4::new_with(v[0], v[1], v[2], v[3])),
		TweenProperty::MaterialEmissive => material.set_emissive(Vec3::new(v[0], v[1], v[2]), v[3].max(0.0)),
		TweenProperty::MaterialRoughness => material.set_roughness(v[0].clamp(0.0, 1.0)),
		TweenProperty::MaterialMetallic => material.set_metallic(v[0].clamp(0.0, 1.0)),
		TweenProperty::MaterialParam(name) => return material.set_param(name, v),
		_ => return false,
	}
	true
}


/// Advances the scene's tweens, if it has any.
pub fn update_tweens(scene: &mut mochi_ecs::Scene, dt: f32) {
	let (world, resources) = scene.split_mut();
	if let Some(tweens) = resources.get_mut::<TweenSystem>() {
		tweens.update(world, dt);
	}
}


#[cfg(test)]
mod tests {
	use super::*;

	fn spawn(world: &mut World) -> Entity {
		world.spawn((LocalTransform::default(),))
	}

	fn pos(world: &World, e: Entity) -> Vec3<f32> {
		world.get::<&LocalTransform>(e).unwrap().translation
	}

	fn run(sys: &mut TweenSystem, world: &mut World, seconds: f32) {
		let steps = (seconds / 0.01).round() as usize;
		for _ in 0..steps {
			sys.update(world, 0.01);
		}
	}

	#[test]
	fn position_tween_reaches_target_with_easing() {
		let mut world = World::new();
		let e = spawn(&mut world);
		let mut sys = TweenSystem::default();
		let id = sys.add(Tween::new(e, TweenProperty::Position, [10.0, 0.0, 0.0, 0.0], 1.0).ease(Ease::OutCubic));

		run(&mut sys, &mut world, 0.5);
		assert!((pos(&world, e).x - 8.75).abs() < 0.05, "OutCubic(0.5) = 0.875, got {:?}", pos(&world, e));
		assert!(sys.is_running(id));

		run(&mut sys, &mut world, 0.6);
		assert_eq!(pos(&world, e), Vec3::new(10.0, 0.0, 0.0));
		assert!(!sys.is_running(id));
	}

	#[test]
	fn delay_relative_and_explicit_from() {
		let mut world = World::new();
		let e = spawn(&mut world);
		world.get::<&mut LocalTransform>(e).unwrap().translation = Vec3::new(1.0, 2.0, 3.0);
		let mut sys = TweenSystem::default();
		sys.add(Tween::new(e, TweenProperty::Position, [0.0, 5.0, 0.0, 0.0], 0.5).delay(0.5).relative());

		run(&mut sys, &mut world, 0.4);
		assert_eq!(pos(&world, e), Vec3::new(1.0, 2.0, 3.0), "nothing moves during the delay");
		run(&mut sys, &mut world, 0.7);
		assert_eq!(pos(&world, e), Vec3::new(1.0, 7.0, 3.0));

		sys.add(Tween::new(e, TweenProperty::Scale, [2.0, 2.0, 2.0, 0.0], 0.1).from([0.0, 0.0, 0.0, 0.0]));
		sys.update(&mut world, 0.05);
		let s = world.get::<&LocalTransform>(e).unwrap().scale;
		assert!((s.x - 1.0).abs() < 1e-4);
	}

	#[test]
	fn ping_pong_returns_and_restart_repeats() {
		let mut world = World::new();
		let e = spawn(&mut world);
		let mut sys = TweenSystem::default();
		let id = sys.add(Tween::new(e, TweenProperty::Position, [4.0, 0.0, 0.0, 0.0], 1.0).looping(TweenLoop::PingPong(2)));
		run(&mut sys, &mut world, 1.5);
		assert!((pos(&world, e).x - 2.0).abs() < 0.05, "half way back");
		run(&mut sys, &mut world, 0.6);
		assert!(pos(&world, e).x.abs() < 1e-4);
		assert!(!sys.is_running(id));

		let id = sys.add(Tween::new(e, TweenProperty::Position, [1.0, 0.0, 0.0, 0.0], 0.5).looping(TweenLoop::Restart(0)));
		run(&mut sys, &mut world, 10.25);
		assert!(sys.is_running(id), "infinite loops never finish");
		assert!((pos(&world, e).x - 0.5).abs() < 0.05);
		sys.kill(id);
		assert!(sys.is_empty());
	}

	#[test]
	fn chained_tweens_run_in_order_and_kill_cancels_the_chain() {
		let mut world = World::new();
		let e = spawn(&mut world);
		let mut sys = TweenSystem::default();
		let a = sys.add(Tween::new(e, TweenProperty::Position, [1.0, 0.0, 0.0, 0.0], 0.5));
		let b = sys.then(a, Tween::new(e, TweenProperty::Position, [1.0, 1.0, 0.0, 0.0], 0.5));
		let c = sys.then(b, Tween::new(e, TweenProperty::Position, [0.0, 1.0, 0.0, 0.0], 0.5));
		run(&mut sys, &mut world, 0.75);
		let p = pos(&world, e);
		assert!((p.x - 1.0).abs() < 1e-4 && (p.y - 0.5).abs() < 0.05, "second leg halfway, got {p:?}");
		assert!(!sys.is_running(a) && sys.is_running(b) && sys.is_running(c));

		sys.kill(b);
		assert!(!sys.is_running(c), "killing a link cancels what follows");
		assert!(sys.is_empty());
	}

	#[test]
	fn rotation_slerps_and_lights_and_vars_animate() {
		let mut world = World::new();
		let e = world.spawn((
			LocalTransform::default(),
			PointLight::default(),
			ScriptVars::new(),
		));
		let mut sys = TweenSystem::default();
		let quarter_turn = Quat::from_axis_angle(Vec3::UP, mochi_math::Rad::new(std::f32::consts::FRAC_PI_2));
		sys.add(Tween::new(e, TweenProperty::Rotation, quat_value(quarter_turn), 1.0));
		sys.add(Tween::new(e, TweenProperty::LightIntensity, [5.0, 0.0, 0.0, 0.0], 1.0));
		sys.add(Tween::new(e, TweenProperty::ScriptVar("hp".into()), [100.0, 0.0, 0.0, 0.0], 1.0).from([0.0; 4]));
		run(&mut sys, &mut world, 0.5);

		let r = world.get::<&LocalTransform>(e).unwrap().rotation;
		let eighth = Quat::from_axis_angle(Vec3::UP, mochi_math::Rad::new(std::f32::consts::FRAC_PI_4));
		assert!(r.dot(eighth).abs() > 0.999, "slerp midpoint of a quarter turn is 45 degrees, got {r:?}");
		assert!((world.get::<&PointLight>(e).unwrap().intensity - 3.0).abs() < 0.05);
		assert!((world.get::<&ScriptVars>(e).unwrap().get("hp").unwrap() - 50.0).abs() < 0.6);
	}

	#[test]
	fn missing_targets_and_components_end_the_tween() {
		let mut world = World::new();
		let e = spawn(&mut world);
		let mut sys = TweenSystem::default();
		let no_light = sys.add(Tween::new(e, TweenProperty::LightIntensity, [1.0; 4], 1.0));
		let gone = sys.add(Tween::new(e, TweenProperty::Position, [1.0; 4], 1.0).delay(0.5));
		sys.update(&mut world, 0.01);
		assert!(!sys.is_running(no_light));
		world.despawn(e).unwrap();
		sys.update(&mut world, 0.01);
		assert!(!sys.is_running(gone));

		let e2 = spawn(&mut world);
		let paused = sys.add(Tween::new(e2, TweenProperty::Position, [1.0, 0.0, 0.0, 0.0], 1.0));
		sys.set_paused(paused, true);
		run(&mut sys, &mut world, 0.5);
		assert_eq!(pos(&world, e2), Vec3::ZERO);
		sys.kill_entity(e2);
		assert!(sys.is_empty());
	}
}
