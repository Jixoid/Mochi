// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::cmp::Reverse;
use std::collections::{BinaryHeap, VecDeque};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use mochi_ecs::Component;
use mochi_math::Mat4x4;
use mochi_reflect::{Reflect, ReflectError, TypeInfo, Value};


pub const MAX_PARTICLES_PER_EMITTER: u32 = 1 << 20;

/// The most particles of an emitter with trails, as they need room for each point of theirs.
pub const MAX_PARTICLES_WITH_TRAILS: u32 = 1 << 16;

/// Steps kept for the renderer. More than one is there only if the game steps more often than it draws.
const MAX_STEPS: usize = 4;


#[derive(Reflect, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ParticleBlendMode {
	#[default]
	Additive,
	AlphaBlend,
}

/// What a particle does when it meets a surface.
#[derive(Reflect, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ParticleCollision {
	/// Goes through it.
	#[default]
	Off,
	Bounce,
	Die,
}

/// When an emitter emits.
#[derive(Reflect, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ParticleTrigger {
	/// By its `spawn_rate` and `burst_count`.
	#[default]
	Time,
	/// `burst_count` particles where a particle of the parent entity's emitter dies.
	ParentDeath,
	/// `burst_count` particles where a particle of the parent entity's emitter meets a surface, away from the surface.
	ParentCollision,
}

#[derive(Reflect, Debug, Clone, PartialEq)]
pub struct ParticleEmitterSettings {
	pub autoplay: bool,
	pub looping: bool,
	pub duration: f32,
	/// Up to a million, or 65536 with trails.
	pub max_particles: u32,
	pub emit_on: ParticleTrigger,
	pub spawn_rate: f32,
	pub burst_count: u32,
	pub lifetime: [f32; 2],
	pub speed: [f32; 2],
	pub spread_angle_deg: f32,
	pub emit_radius: f32,
	/// The part of the parent particle's velocity that a triggered particle starts with.
	pub inherit_velocity: f32,
	/// Particles stay where they are when the emitter moves.
	pub world_space: bool,
	pub gravity_scale: f32,
	pub drag: f32,
	/// How strongly swirls in the air speed particles up, in meters per second squared.
	pub turbulence: f32,
	/// The size of the swirls, in meters.
	pub turbulence_size: f32,
	/// Particles meet the surfaces on the screen and, with global illumination in mode `Sdf` or `Voxel`, all others.
	pub collision: ParticleCollision,
	/// The part of the speed towards a surface that is left after a bounce.
	#[reflect(range(0.0, 1.0))]
	pub bounciness: f32,
	/// The part of the speed along a surface that a bounce takes.
	#[reflect(range(0.0, 1.0))]
	pub friction: f32,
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
	/// How many seconds of its way a particle shows behind it; 0 for no trail.
	pub trail_time: f32,
	/// How finely a trail bends.
	#[reflect(range(3, 64))]
	pub trail_points: u32,
	/// The width of a trail next to the size of its particle.
	pub trail_width: f32,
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
			emit_on: ParticleTrigger::Time,
			spawn_rate: 20.0,
			burst_count: 0,
			lifetime: [1.0, 2.0],
			speed: [1.0, 2.0],
			spread_angle_deg: 25.0,
			emit_radius: 0.0,
			inherit_velocity: 0.0,
			world_space: false,
			gravity_scale: 0.0,
			drag: 0.0,
			turbulence: 0.0,
			turbulence_size: 1.0,
			collision: ParticleCollision::Off,
			bounciness: 0.4,
			friction: 0.2,
			start_size: 0.2,
			end_size: 0.05,
			start_color: [1.0, 1.0, 1.0, 1.0],
			end_color: [1.0, 1.0, 1.0, 0.0],
			intensity: 1.0,
			blend_mode: ParticleBlendMode::Additive,
			soft_fade_distance: 0.25,
			texture: String::new(),
			trail_time: 0.0,
			trail_points: 12,
			trail_width: 0.5,
			seed: 0,
		}
	}
}

/// A particle that starts, as the GPU reads it.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ParticleSpawn {
	pub slot: u32,
	/// When it dies, in the emitter's time.
	pub death: f32,
	pub lifetime: f32,
	pub seed: u32,
	/// The part of the step after which it starts.
	pub part: f32,
}

/// One update of an emitter, for the GPU to do.
#[derive(Debug, Clone)]
pub(crate) struct ParticleStep {
	pub index: u64,
	pub dt: f32,
	/// The emitter's time after the step.
	pub time: f32,
	pub matrix: Mat4x4<f32>,
	pub last_matrix: Mat4x4<f32>,
	/// How many places had a particle so far.
	pub used: u32,
	/// Whether a triggered emitter reacts to its parent.
	pub playing: bool,
	pub spawns: Vec<ParticleSpawn>,
}

/// Orders positive floats.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Time(f32);

impl Eq for Time {}

impl Ord for Time {
	fn cmp(&self, other: &Self) -> std::cmp::Ordering {
		self.0.total_cmp(&other.0)
	}
}

impl PartialOrd for Time {
	fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
		Some(self.cmp(other))
	}
}


/// A particle system. It is saved and edited as its [`ParticleEmitterSettings`]. The particles are on the GPU; the emitter
/// decides when each one starts and dies, so it knows how many there are and which places are free.
#[derive(Debug)]
pub struct ParticleEmitter {
	pub settings: ParticleEmitterSettings,
	pub texture_id: Option<u32>,
	id: u64,
	/// The places of the live particles by the time they die.
	live: BinaryHeap<Reverse<(Time, u32)>>,
	free: Vec<u32>,
	/// Places from here on were never used.
	unused: u32,
	capacity: u32,
	time: f32,
	/// Goes up when all particles are removed.
	generation: u32,
	steps: VecDeque<ParticleStep>,
	step_index: u64,
	playing: bool,
	cycle_time: f32,
	cycle_burst_done: bool,
	spawn_accum: f32,
	pending_burst: u32,
	rng: u32,
	emitter_matrix: Option<Mat4x4<f32>>,
}

impl Default for ParticleEmitter {
	fn default() -> Self {
		Self::new(ParticleEmitterSettings::default())
	}
}

/// A clone starts without particles.
impl Clone for ParticleEmitter {
	fn clone(&self) -> Self {
		Self { texture_id: self.texture_id, ..Self::new(self.settings.clone()) }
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
	const CATEGORY: &'static str = "Rendering";
	const ABOUT: &'static str = "Emits particles: smoke, fire, sparks, rain.";
}

impl ParticleEmitter {
	pub fn new(settings: ParticleEmitterSettings) -> Self {
		static SEED_COUNTER: AtomicU32 = AtomicU32::new(0x9E37_79B9);
		static NEXT_ID: AtomicU64 = AtomicU64::new(1);
		let seed = if settings.seed != 0 {
			settings.seed
		} else {
			SEED_COUNTER.fetch_add(0x6D2B_79F5, Ordering::Relaxed)
		};
		let playing = settings.autoplay;
		Self {
			settings,
			texture_id: None,
			id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
			live: BinaryHeap::new(),
			free: Vec::new(),
			unused: 0,
			capacity: 0,
			time: 0.0,
			generation: 0,
			steps: VecDeque::new(),
			step_index: 0,
			playing,
			cycle_time: 0.0,
			cycle_burst_done: false,
			spawn_accum: 0.0,
			pending_burst: 0,
			rng: seed.max(1),
			emitter_matrix: None,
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
			self.remove_all();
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

	/// Whether it has particles or will have some. A triggered emitter lives as long as its parent.
	pub fn is_alive(&self) -> bool {
		!self.is_triggered() && (self.playing || !self.live.is_empty() || self.pending_burst > 0)
	}

	/// The number of live particles. Those of a triggered emitter are known to the GPU only and count as 0.
	pub fn count(&self) -> u32 {
		self.live.len() as u32
	}

	pub fn is_triggered(&self) -> bool {
		self.settings.emit_on != ParticleTrigger::Time
	}

	/// Tells the emitters apart that the renderer has particles of.
	pub(crate) fn id(&self) -> u64 {
		self.id
	}

	pub(crate) fn capacity(&self) -> u32 {
		let most = if self.trail_points() > 0 { MAX_PARTICLES_WITH_TRAILS } else { MAX_PARTICLES_PER_EMITTER };
		self.settings.max_particles.clamp(1, most)
	}

	/// Places from here on have no particles.
	pub(crate) fn used(&self) -> u32 {
		self.unused
	}

	/// 0 without trails.
	pub(crate) fn trail_points(&self) -> u32 {
		if self.settings.trail_time > 0.0 { self.settings.trail_points.clamp(3, 64) } else { 0 }
	}

	pub(crate) fn generation(&self) -> u32 {
		self.generation
	}

	pub(crate) fn time(&self) -> f32 {
		self.time
	}

	/// The last few steps, oldest first.
	pub(crate) fn steps(&self) -> impl Iterator<Item = &ParticleStep> {
		self.steps.iter()
	}

	pub fn update(&mut self, dt: f32, emitter_matrix: Mat4x4<f32>) {
		if self.capacity != self.capacity() {
			self.remove_all();
			self.capacity = self.capacity();
		}
		if dt <= 0.0 {
			return;
		}

		self.time += dt;
		while let Some(&Reverse((death, slot))) = self.live.peek()
			&& death.0 <= self.time
		{
			self.live.pop();
			self.free.push(slot);
		}
		// The GPU still has to see the last ones die.
		let used = self.unused;
		if self.live.is_empty() {
			self.free.clear();
			self.unused = 0;
		}

		let burst = std::mem::take(&mut self.pending_burst);
		let mut spawns = Vec::new();
		if !self.is_triggered() {
			let (cycle_burst, stream) = self.schedule(dt);
			for _ in 0..burst.saturating_add(cycle_burst).min(self.capacity) {
				let Some(spawn) = self.spawn(1.0) else { break };
				spawns.push(spawn);
			}
			for i in 0..stream.min(self.capacity) {
				let part = (i as f32 + self.next_f32()) / stream as f32;
				let Some(spawn) = self.spawn(part) else { break };
				spawns.push(spawn);
			}
		}

		if self.steps.len() == MAX_STEPS {
			self.steps.pop_front();
		}
		self.step_index += 1;
		self.steps.push_back(ParticleStep {
			index: self.step_index,
			dt,
			time: self.time,
			matrix: emitter_matrix,
			last_matrix: self.emitter_matrix.unwrap_or(emitter_matrix),
			used: used.max(self.unused),
			playing: self.playing,
			spawns,
		});
		self.emitter_matrix = Some(emitter_matrix);
	}


	// Internal

	/// How many particles of the cycle's burst and of the steady stream start in this step.
	fn schedule(&mut self, dt: f32) -> (u32, u32) {
		if !self.playing {
			return (0, 0);
		}
		let duration = self.settings.duration.max(1e-3);
		let burst = if self.cycle_burst_done { 0 } else { self.settings.burst_count };
		self.cycle_burst_done = true;

		let emit_dt = dt.min((duration - self.cycle_time).max(0.0));
		self.spawn_accum += self.settings.spawn_rate.max(0.0) * emit_dt;
		let stream = self.spawn_accum.floor();
		self.spawn_accum -= stream;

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
		(burst, stream as u32)
	}

	fn remove_all(&mut self) {
		self.live.clear();
		self.free.clear();
		self.unused = 0;
		self.time = 0.0;
		self.generation += 1;
		// The spawns in them are gone too.
		self.steps.clear();
	}

	/// A particle in a free place, if there is one.
	fn spawn(&mut self, part: f32) -> Option<ParticleSpawn> {
		let slot = self.free.pop().or_else(|| {
			let slot = self.unused;
			(slot < self.capacity).then(|| {
				self.unused += 1;
				slot
			})
		})?;
		let [a, b] = self.settings.lifetime;
		let lifetime = (a.min(b) + (a - b).abs() * self.next_f32()).max(1e-3);
		let death = self.time + lifetime;
		self.live.push(Reverse((Time(death), slot)));
		self.next_f32();
		Some(ParticleSpawn { slot, death, lifetime, seed: self.rng, part })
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
		assert!((9..=11).contains(&e.count()), "got {}", e.count());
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
		assert_eq!(e.count(), 16);
		for _ in 0..60 {
			e.update(0.01, Mat4x4::IDENTITY);
		}
		assert!(e.count() == 0);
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
		assert_eq!(e.count(), 8);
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
		assert_eq!(e.count(), 4, "burst fires once per cycle");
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
		assert_eq!(e.count(), 9);
	}

	#[test]
	fn stop_and_play_control_emission() {
		let mut e = ParticleEmitter::new(ParticleEmitterSettings {
			autoplay: false,
			spawn_rate: 100.0,
			..settings()
		});
		e.update(0.1, Mat4x4::IDENTITY);
		assert!(e.count() == 0);
		e.play();
		e.update(0.1, Mat4x4::IDENTITY);
		assert!(e.count() > 0);
		e.stop(true);
		assert!(e.count() == 0 && !e.is_playing());
	}

	#[test]
	fn places_of_dead_particles_are_used_again() {
		let mut e = ParticleEmitter::new(ParticleEmitterSettings {
			max_particles: 8,
			spawn_rate: 1000.0,
			lifetime: [0.05, 0.2],
			..settings()
		});
		let mut taken = [0.0f32; 8];
		for _ in 0..200 {
			e.update(0.013, Mat4x4::IDENTITY);
			for spawn in &e.steps().last().unwrap().spawns {
				let slot = spawn.slot as usize;
				assert!(taken[slot] <= e.time(), "the particle in place {slot} was still alive");
				taken[slot] = spawn.death;
			}
		}
		assert!(e.count() <= 8);
	}

	#[test]
	fn a_removed_particle_does_not_come_back_with_an_old_step() {
		let mut e = ParticleEmitter::new(settings());
		e.update(0.5, Mat4x4::IDENTITY);
		let generation = e.generation();
		e.stop(true);
		assert!(e.steps().next().is_none() && e.generation() != generation && e.count() == 0);
	}

	#[test]
	fn the_last_step_of_a_burst_still_covers_its_particles() {
		let mut e = ParticleEmitter::new(ParticleEmitterSettings { spawn_rate: 0.0, lifetime: [0.05, 0.05], ..settings() });
		e.burst(16);
		e.update(0.01, Mat4x4::IDENTITY);
		e.update(0.1, Mat4x4::IDENTITY);
		assert_eq!((e.count(), e.steps().last().unwrap().used), (0, 16));
		e.update(0.1, Mat4x4::IDENTITY);
		assert_eq!(e.steps().last().unwrap().used, 0);
	}
}
