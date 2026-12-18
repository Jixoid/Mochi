// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::sync::atomic::{AtomicU32, Ordering};

use mochi_ecs::Component;
use mochi_math::{Mat4x4, Vec3};
use mochi_reflect::{Reflect, ReflectError, TypeInfo, Value};


pub const MAX_PARTICLES_PER_EMITTER: u32 = 4096;

const GRAVITY_Y: f32 = -9.81;


#[derive(Reflect, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ParticleBlendMode {
	#[default]
	Additive,
	AlphaBlend,
}

#[derive(Reflect, Debug, Clone, PartialEq)]
pub struct ParticleEmitterSettings {
	pub autoplay: bool,
	pub looping: bool,
	pub duration: f32,
	pub max_particles: u32,
	pub spawn_rate: f32,
	pub burst_count: u32,
	pub lifetime: [f32; 2],
	pub speed: [f32; 2],
	pub spread_angle_deg: f32,
	pub emit_radius: f32,
	pub gravity_scale: f32,
	pub drag: f32,
	pub start_size: f32,
	pub end_size: f32,
	#[reflect(color)]
	pub start_color: [f32; 4],
	#[reflect(color)]
	pub end_color: [f32; 4],
	pub intensity: f32,
	pub blend_mode: ParticleBlendMode,
	pub soft_fade_distance: f32,
	#[reflect(asset = "texture")]
	pub texture: String,
	/// 0 picks a different seed for every emitter.
	pub seed: u32,
}

impl Default for ParticleEmitterSettings {
	fn default() -> Self {
		Self {
			autoplay: true,
			looping: true,
			duration: 5.0,
			max_particles: 512,
			spawn_rate: 20.0,
			burst_count: 0,
			lifetime: [1.0, 2.0],
			speed: [1.0, 2.0],
			spread_angle_deg: 25.0,
			emit_radius: 0.0,
			gravity_scale: 0.0,
			drag: 0.0,
			start_size: 0.2,
			end_size: 0.05,
			start_color: [1.0, 1.0, 1.0, 1.0],
			end_color: [1.0, 1.0, 1.0, 0.0],
			intensity: 1.0,
			blend_mode: ParticleBlendMode::Additive,
			soft_fade_distance: 0.25,
			texture: String::new(),
			seed: 0,
		}
	}
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Particle {
	pub position: Vec3<f32>,
	pub velocity: Vec3<f32>,
	pub age: f32,
	pub lifetime: f32,
}

impl Particle {
	/// Normalized age in `[0, 1]`.
	#[inline]
	pub fn t(&self) -> f32 {
		if self.lifetime > 0.0 {
			(self.age / self.lifetime).clamp(0.0, 1.0)
		} else {
			1.0
		}
	}
}


/// A particle system. It is saved and edited as its [`ParticleEmitterSettings`]; the live particles are runtime state.
#[derive(Debug, Clone)]
pub struct ParticleEmitter {
	pub settings: ParticleEmitterSettings,
	pub texture_id: Option<u32>,
	particles: Vec<Particle>,
	playing: bool,
	cycle_time: f32,
	cycle_burst_done: bool,
	spawn_accum: f32,
	pending_burst: u32,
	rng: u32,
	emitter_matrix: Mat4x4<f32>,
}

impl Default for ParticleEmitter {
	fn default() -> Self {
		Self::new(ParticleEmitterSettings::default())
	}
}

impl Reflect for ParticleEmitter {
	fn type_info() -> TypeInfo {
		ParticleEmitterSettings::type_info()
	}

	fn to_value(&self) -> Value {
		self.settings.to_value()
	}

	fn from_value(value: &Value) -> Result<Self, ReflectError> {
		ParticleEmitterSettings::from_value(value).map(Self::new)
	}

	fn apply(&mut self, value: &Value) -> Result<(), ReflectError> {
		let texture = self.settings.texture.clone();
		self.settings.apply(value)?;
		if self.settings.texture != texture {
			self.texture_id = None;
		}
		Ok(())
	}
}

impl Component for ParticleEmitter {
	const NAME: &'static str = "ParticleEmitter";
}

impl ParticleEmitter {
	pub fn new(settings: ParticleEmitterSettings) -> Self {
		static SEED_COUNTER: AtomicU32 = AtomicU32::new(0x9E37_79B9);
		let seed = if settings.seed != 0 {
			settings.seed
		} else {
			SEED_COUNTER.fetch_add(0x6D2B_79F5, Ordering::Relaxed)
		};
		let playing = settings.autoplay;
		Self {
			settings,
			texture_id: None,
			particles: Vec::new(),
			playing,
			cycle_time: 0.0,
			cycle_burst_done: false,
			spawn_accum: 0.0,
			pending_burst: 0,
			rng: seed.max(1),
			emitter_matrix: Mat4x4::IDENTITY,
		}
	}

	pub fn play(&mut self) {
		if !self.playing {
			self.playing = true;
			self.cycle_time = 0.0;
			self.cycle_burst_done = false;
			self.spawn_accum = 0.0;
		}
	}

	pub fn stop(&mut self, clear: bool) {
		self.playing = false;
		self.pending_burst = 0;
		if clear {
			self.particles.clear();
		}
	}

	pub fn restart(&mut self) {
		self.stop(true);
		self.play();
	}

	pub fn burst(&mut self, count: u32) {
		self.pending_burst = self.pending_burst.saturating_add(count);
	}

	pub fn is_playing(&self) -> bool {
		self.playing
	}

	pub fn is_alive(&self) -> bool {
		self.playing || !self.particles.is_empty() || self.pending_burst > 0
	}

	pub fn particles(&self) -> &[Particle] {
		&self.particles
	}

	pub fn emitter_matrix(&self) -> Mat4x4<f32> {
		self.emitter_matrix
	}

	/// Particles live in the emitter's local space, so they move with it.
	pub fn world_position(&self, p: &Particle) -> Vec3<f32> {
		self.emitter_matrix * p.position
	}

	pub fn particle_size(&self, p: &Particle) -> f32 {
		lerp(self.settings.start_size, self.settings.end_size, p.t())
	}

	pub fn particle_color(&self, p: &Particle) -> [f32; 4] {
		let t = p.t();
		let s = &self.settings;
		[
			lerp(s.start_color[0], s.end_color[0], t) * s.intensity,
			lerp(s.start_color[1], s.end_color[1], t) * s.intensity,
			lerp(s.start_color[2], s.end_color[2], t) * s.intensity,
			lerp(s.start_color[3], s.end_color[3], t),
		]
	}

	pub fn update(&mut self, dt: f32, emitter_matrix: Mat4x4<f32>) {
		self.emitter_matrix = emitter_matrix;
		if dt <= 0.0 {
			return;
		}

		self.integrate(dt);

		let mut to_emit = std::mem::take(&mut self.pending_burst);
		if self.playing {
			let duration = self.settings.duration.max(1e-3);
			if !self.cycle_burst_done {
				to_emit = to_emit.saturating_add(self.settings.burst_count);
				self.cycle_burst_done = true;
			}

			let emit_dt = dt.min((duration - self.cycle_time).max(0.0));
			self.spawn_accum += self.settings.spawn_rate.max(0.0) * emit_dt;
			let continuous = self.spawn_accum.floor();
			self.spawn_accum -= continuous;
			to_emit = to_emit.saturating_add(continuous as u32);

			self.cycle_time += dt;
			if self.cycle_time >= duration {
				if self.settings.looping {
					self.cycle_time %= duration;
					self.cycle_burst_done = false;
				} else {
					self.playing = false;
					self.spawn_accum = 0.0;
				}
			}
		}

		let cap = self.settings.max_particles.min(MAX_PARTICLES_PER_EMITTER) as usize;
		let free = cap.saturating_sub(self.particles.len());
		for _ in 0..(to_emit as usize).min(free) {
			let p = self.spawn_particle();
			self.particles.push(p);
		}
	}


	// Internal

	fn integrate(&mut self, dt: f32) {
		let s = &self.settings;
		// World gravity expressed in the emitter's (normalized) local basis.
		let (x, y, z) = basis(&self.emitter_matrix);
		let g = Vec3::new(0.0, GRAVITY_Y * s.gravity_scale, 0.0);
		let gravity = Vec3::new(g.dot(&x), g.dot(&y), g.dot(&z));
		let damping = 1.0 / (1.0 + s.drag.max(0.0) * dt);

		let mut i = 0;
		while i < self.particles.len() {
			let p = &mut self.particles[i];
			p.age += dt;
			if p.age >= p.lifetime {
				self.particles.swap_remove(i);
				continue;
			}
			p.velocity = (p.velocity + gravity * dt) * damping;
			p.position += p.velocity * dt;
			i += 1;
		}
	}

	fn spawn_particle(&mut self) -> Particle {
		let s = &self.settings;
		let (lifetime_lo, lifetime_hi) = ordered(s.lifetime);
		let (speed_lo, speed_hi) = ordered(s.speed);
		let spread = s.spread_angle_deg.clamp(0.0, 180.0).to_radians();
		let emit_radius = s.emit_radius.max(0.0);

		let lifetime = lerp(lifetime_lo, lifetime_hi, self.next_f32()).max(1e-3);
		let speed = lerp(speed_lo, speed_hi, self.next_f32());

		// Uniform direction inside a cone around +Y.
		let cos_theta = lerp(1.0, spread.cos(), self.next_f32());
		let sin_theta = (1.0 - cos_theta * cos_theta).max(0.0).sqrt();
		let phi = self.next_f32() * std::f32::consts::TAU;
		let local_dir = Vec3::new(sin_theta * phi.cos(), cos_theta, sin_theta * phi.sin());

		// Uniform point on a disc in the local XZ plane.
		let r = emit_radius * self.next_f32().sqrt();
		let a = self.next_f32() * std::f32::consts::TAU;
		let local_pos = Vec3::new(r * a.cos(), 0.0, r * a.sin());

		Particle {
			position: local_pos,
			velocity: local_dir * speed,
			age: 0.0,
			lifetime,
		}
	}

	/// xorshift32 in `[0, 1)`.
	fn next_f32(&mut self) -> f32 {
		let mut x = self.rng;
		x ^= x << 13;
		x ^= x >> 17;
		x ^= x << 5;
		self.rng = x;
		(x >> 8) as f32 / (1u32 << 24) as f32
	}
}


#[inline]
fn lerp(a: f32, b: f32, t: f32) -> f32 {
	a + (b - a) * t
}

#[inline]
fn ordered(range: [f32; 2]) -> (f32, f32) {
	(range[0].min(range[1]), range[0].max(range[1]))
}

fn basis(m: &Mat4x4<f32>) -> (Vec3<f32>, Vec3<f32>, Vec3<f32>) {
	let col = |j: usize| {
		let v = Vec3::new(m.rows[0][j], m.rows[1][j], m.rows[2][j]);
		if v.length() > 1e-6 { v.normalize() } else { Vec3::ZERO }
	};
	(col(0), col(1), col(2))
}


/// Advances every [`ParticleEmitter`] with its entity's world matrix.
pub fn update_particles(world: &mut mochi_ecs::World, dt: f32) {
	for (_entity, (emitter, world_tf, local)) in world.query_mut::<(
		&mut ParticleEmitter,
		Option<&mochi_ecs::WorldTransform>,
		Option<&mochi_ecs::LocalTransform>,
	)>() {
		let matrix = world_tf
			.map(mochi_ecs::WorldTransform::matrix)
			.or_else(|| local.map(mochi_ecs::LocalTransform::matrix))
			.unwrap_or(Mat4x4::IDENTITY);
		emitter.update(dt, matrix);
	}
}


#[cfg(test)]
mod tests {
	use super::*;

	fn settings() -> ParticleEmitterSettings {
		ParticleEmitterSettings {
			seed: 42,
			..Default::default()
		}
	}

	#[test]
	fn continuous_rate_emits_expected_count() {
		let mut e = ParticleEmitter::new(ParticleEmitterSettings {
			spawn_rate: 10.0,
			lifetime: [100.0, 100.0],
			..settings()
		});
		for _ in 0..100 {
			e.update(0.01, Mat4x4::IDENTITY);
		}
		assert!((9..=11).contains(&e.particles().len()), "got {}", e.particles().len());
	}

	#[test]
	fn particles_die_after_lifetime() {
		let mut e = ParticleEmitter::new(ParticleEmitterSettings {
			spawn_rate: 0.0,
			lifetime: [0.5, 0.5],
			..settings()
		});
		e.burst(16);
		e.update(0.01, Mat4x4::IDENTITY);
		assert_eq!(e.particles().len(), 16);
		for _ in 0..60 {
			e.update(0.01, Mat4x4::IDENTITY);
		}
		assert!(e.particles().is_empty());
	}

	#[test]
	fn max_particles_caps_emission() {
		let mut e = ParticleEmitter::new(ParticleEmitterSettings {
			max_particles: 8,
			spawn_rate: 0.0,
			..settings()
		});
		e.burst(100);
		e.update(0.01, Mat4x4::IDENTITY);
		assert_eq!(e.particles().len(), 8);
	}

	#[test]
	fn non_looping_emitter_stops_after_duration() {
		let mut e = ParticleEmitter::new(ParticleEmitterSettings {
			looping: false,
			duration: 0.5,
			burst_count: 4,
			spawn_rate: 0.0,
			lifetime: [10.0, 10.0],
			..settings()
		});
		for _ in 0..100 {
			e.update(0.01, Mat4x4::IDENTITY);
		}
		assert!(!e.is_playing());
		assert_eq!(e.particles().len(), 4, "burst fires once per cycle");
	}

	#[test]
	fn looping_emitter_bursts_every_cycle() {
		let mut e = ParticleEmitter::new(ParticleEmitterSettings {
			duration: 0.5,
			burst_count: 3,
			spawn_rate: 0.0,
			lifetime: [10.0, 10.0],
			..settings()
		});
		// ~1.2 s: cycle starts at 0.0, 0.5 and 1.0
		for _ in 0..120 {
			e.update(0.01, Mat4x4::IDENTITY);
		}
		assert_eq!(e.particles().len(), 9);
	}

	#[test]
	fn stop_and_play_control_emission() {
		let mut e = ParticleEmitter::new(ParticleEmitterSettings {
			autoplay: false,
			spawn_rate: 100.0,
			..settings()
		});
		e.update(0.1, Mat4x4::IDENTITY);
		assert!(e.particles().is_empty());
		e.play();
		e.update(0.1, Mat4x4::IDENTITY);
		assert!(!e.particles().is_empty());
		e.stop(true);
		assert!(e.particles().is_empty() && !e.is_playing());
	}

	#[test]
	fn zero_spread_emits_along_local_up_and_gravity_pulls_down() {
		let mut e = ParticleEmitter::new(ParticleEmitterSettings {
			spawn_rate: 0.0,
			spread_angle_deg: 0.0,
			speed: [5.0, 5.0],
			gravity_scale: 1.0,
			..settings()
		});
		e.burst(1);
		e.update(0.01, Mat4x4::IDENTITY);
		let v0 = e.particles()[0].velocity;
		assert!(v0.x.abs() < 1e-4 && v0.z.abs() < 1e-4 && (v0.y - 5.0).abs() < 1e-4);
		e.update(0.1, Mat4x4::IDENTITY);
		assert!(e.particles()[0].velocity.y < 5.0);
	}

	#[test]
	fn size_and_color_interpolate_over_lifetime() {
		let e = ParticleEmitter::new(ParticleEmitterSettings {
			start_size: 1.0,
			end_size: 0.0,
			start_color: [2.0, 0.0, 0.0, 1.0],
			end_color: [0.0, 0.0, 2.0, 0.0],
			intensity: 2.0,
			..settings()
		});
		let p = Particle {
			position: Vec3::ZERO,
			velocity: Vec3::ZERO,
			age: 0.5,
			lifetime: 1.0,
		};
		assert!((e.particle_size(&p) - 0.5).abs() < 1e-6);
		assert_eq!(e.particle_color(&p), [2.0, 0.0, 2.0, 0.5]);
	}
}
