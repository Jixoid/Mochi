// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use mochi_ecs::hecs::Entity;
use mochi_ecs::{InactiveInHierarchy, Parent, Scene};
use mochi_except::*;
use mochi_math::Mat4x4;
use mochi_rhi::{
	self as rhi, AccessFlags, AllocationCreate, AllocationLocation, BufferBuilder, BufferUsage, MemoryBarrier, PipelineGraphics,
	PipelineGraphicsBuilder, PipelineLayout, PipelineStage, ShaderStage, TransferTime, UploadBufferBuilder,
};
use crate::compute::{Stage, layout};
use crate::graph::GraphTexture;
use crate::scene::{ParticleSpawn, ParticleStep};
use crate::shaders::{
	PARTICLE_BEGIN_COMP, PARTICLE_CLOSE_COMP, PARTICLE_FRAG, PARTICLE_LIST_COMP, PARTICLE_OPEN_COMP, PARTICLE_SIMULATE_COMP,
	PARTICLE_SORT_FAR_COMP, PARTICLE_SORT_NEAR_COMP, PARTICLE_SPAWN_COMP, PARTICLE_VERT,
};
use crate::{HDR_COLOR_FORMAT, ParticleBlendMode, ParticleCollision, ParticleEmitter, ParticleTrigger};


/// List entries have 12 bits for the emitter.
const MAX_EMITTERS: usize = 1 << 12;
/// The most events of a kind that an emitter has in a step.
const MAX_EVENTS: u32 = 1 << 16;
/// Frames after which the GPU is done with a buffer.
const KEEP_FRAMES: u64 = 8;
/// Entries that one group sorts by itself.
const SORT_GROUP: u32 = 512;

const NO_TEXTURE: u32 = u32::MAX;
const GRAVITY_Y: f32 = -9.81;

const PARTICLE_SIZE: u64 = 32;
const POINT_SIZE: u64 = 12;
const EVENT_SIZE: u64 = 40;
const STATE_SIZE: u64 = 16;
const ENTRY_SIZE: u64 = 8;

// `lib::particles`
const ADDITIVE: u32 = 1;
const WORLD_SPACE: u32 = 2;
const CLEAR: u32 = 4;
const TRIGGERED: u32 = 8;
const BOUNCE: u32 = 16;
const DIE: u32 = 32;


/// `lib::particles::Emitter`
#[repr(C)]
#[derive(Copy, Clone, Debug, Default)]
struct GpuEmitter {
	particles: u64,
	trails: u64,
	state: u64,
	deaths: u64,
	hits: u64,
	source_events: u64,
	source_count: u64,
	list: u64,
	list_count: u64,
	has: [u32; 2],
	matrix: [f32; 16],
	last_matrix: [f32; 16],
	moved: [f32; 16],
	start_color: [f32; 4],
	end_color: [f32; 4],
	lifetime: [f32; 2],
	speed: [f32; 2],
	start_size: f32,
	end_size: f32,
	cos_spread: f32,
	emit_radius: f32,
	inherit_velocity: f32,
	gravity: f32,
	drag: f32,
	turbulence: f32,
	turbulence_scale: f32,
	bounciness: f32,
	friction: f32,
	soft_fade: f32,
	dt: f32,
	time: f32,
	trail_width: f32,
	trail_part: f32,
	trail_points: u32,
	trail_tick: u32,
	trail_new: u32,
	texture_id: u32,
	options: u32,
	burst: u32,
	capacity: u32,
	event_capacity: u32,
	source_capacity: u32,
	seed: u32,
	index: u32,
	_pad: u32,
}

const _: () = {
	assert!(std::mem::size_of::<GpuEmitter>() == 432);
	assert!(std::mem::size_of::<ParticleSpawn>() == 20);
};

#[repr(C)]
#[derive(Copy, Clone, Debug)]
struct SimPushConstants {
	scene: u64,
	emitter: u64,
	spawns: u64,
	count: u32,
	depth_id: u32,
}

unsafe impl rhi::NoUninit for SimPushConstants {}

#[repr(C)]
#[derive(Copy, Clone, Debug)]
struct BeginPushConstants {
	counts: u64,
	sorted: u64,
	count: u32,
	_pad: u32,
}

unsafe impl rhi::NoUninit for BeginPushConstants {}

#[repr(C)]
#[derive(Copy, Clone, Debug)]
struct SortPushConstants {
	entries: u64,
	size: u32,
	merge: u32,
}

unsafe impl rhi::NoUninit for SortPushConstants {}

#[repr(C)]
#[derive(Copy, Clone, Debug)]
struct ParticlePushConstants {
	scene: u64,
	emitters: u64,
	entries: u64,
	count: u64,
	depth_id: u32,
	options: u32,
	inv_screen_size: [f32; 2],
}

unsafe impl rhi::NoUninit for ParticlePushConstants {}


/// What the buffer of an emitter has room for.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
struct Room {
	capacity: u32,
	trail_points: u32,
	deaths: bool,
	hits: bool,
}

impl Room {
	fn fits(&self, e: &ParticleEmitter) -> bool {
		self.capacity == e.capacity() && self.trail_points == e.trail_points()
	}

	fn events(&self) -> u32 {
		self.capacity.min(MAX_EVENTS)
	}

	/// The offsets of the trails, the state, the events of deaths and of hits, and the end.
	fn layout(&self) -> [u64; 5] {
		let events = |has: bool| if has { u64::from(self.events()) * EVENT_SIZE } else { 0 };
		let trails = u64::from(self.capacity) * PARTICLE_SIZE;
		let state = (trails + u64::from(self.capacity) * u64::from(self.trail_points) * POINT_SIZE).next_multiple_of(16);
		let deaths = state + STATE_SIZE;
		let hits = deaths + events(self.deaths);
		[trails, state, deaths, hits, hits + events(self.hits)]
	}
}

/// An emitter's particles on the GPU.
struct Pool {
	buffer: Box<dyn rhi::Buffer>,
	room: Room,
	generation: u32,
	clear: bool,
	/// The last step that was done.
	step: u64,
	trail_tick: u32,
	seen: u64,
}

/// What to do for one emitter in one step.
struct Task {
	emitter: u64,
	count: u32,
	spawns: u64,
	spawn_count: u32,
	events: bool,
	triggered: bool,
	level: u32,
}

/// The particles to draw with one blend mode.
#[derive(Copy, Clone, Default)]
struct DrawList {
	entries: u64,
	count: u64,
	/// No more than this many.
	most: u32,
}

/// The work of a frame.
#[derive(Default)]
struct Plan {
	/// By step.
	tasks: Vec<Vec<Task>>,
	/// The emitters and how many places they use.
	lists: Vec<(u64, u32)>,
	emitters: u64,
	additive: DrawList,
	alpha: DrawList,
}


/// Moves the particles of all [`ParticleEmitter`]s on the GPU and draws them.
pub(crate) struct ParticleRenderer {
	begin: Stage,
	open: Stage,
	simulate: Stage,
	spawn: Stage,
	close: Stage,
	list: Stage,
	sort_far: Stage,
	sort_near: Stage,
	_layout: Arc<dyn PipelineLayout>,
	additive_pipeline: Arc<dyn PipelineGraphics>,
	alpha_pipeline: Arc<dyn PipelineGraphics>,
	pools: HashMap<u64, Pool>,
	entries: Option<Box<dyn rhi::Buffer>>,
	uploads: Vec<Option<Box<dyn rhi::Buffer>>>,
	retired: Vec<(u64, Box<dyn rhi::Buffer>)>,
	frame: u64,
	plan: Plan,
	warned: bool,
}

impl ParticleRenderer {
	pub(crate) fn new(pipemng: &dyn rhi::PipelineManager) -> Self {
		let stages = ShaderStage::Vertex | ShaderStage::Pixel;
		let layout = layout::<ParticlePushConstants>(pipemng, stages);
		let vert = PARTICLE_VERT.build(pipemng).expect("Failed to create particle vert shader");
		let frag = PARTICLE_FRAG.build(pipemng).expect("Failed to create particle frag shader");
		let build = |blend: rhi::BlendState| {
			PipelineGraphicsBuilder::new(layout.as_ref(), vec![vert.as_ref(), frag.as_ref()])
				.topology(rhi::PrimitiveTopology::TriangleList)
				.color_targets(&[rhi::ColorTargetState::new(HDR_COLOR_FORMAT, blend)])
				.build(pipemng)
				.expect("Failed to create particle pipeline")
		};
		Self {
			begin: Stage::new::<BeginPushConstants>(pipemng, PARTICLE_BEGIN_COMP),
			open: Stage::new::<SimPushConstants>(pipemng, PARTICLE_OPEN_COMP),
			simulate: Stage::new::<SimPushConstants>(pipemng, PARTICLE_SIMULATE_COMP),
			spawn: Stage::new::<SimPushConstants>(pipemng, PARTICLE_SPAWN_COMP),
			close: Stage::new::<SimPushConstants>(pipemng, PARTICLE_CLOSE_COMP),
			list: Stage::new::<SimPushConstants>(pipemng, PARTICLE_LIST_COMP),
			sort_far: Stage::new::<SortPushConstants>(pipemng, PARTICLE_SORT_FAR_COMP),
			sort_near: Stage::new::<SortPushConstants>(pipemng, PARTICLE_SORT_NEAR_COMP),
			additive_pipeline: build(rhi::BlendState::ADDITIVE),
			alpha_pipeline: build(rhi::BlendState::ALPHA_BLEND),
			_layout: layout,
			pools: HashMap::new(),
			entries: None,
			uploads: Vec::new(),
			retired: Vec::new(),
			frame: 0,
			plan: Plan::default(),
			warned: false,
		}
	}

	/// Plans the steps that the emitters have made since the last frame. Without `moves` the particles stay as they are, for
	/// another view of the scene.
	pub(crate) fn prepare(&mut self, alloc: &dyn rhi::Allocator, uploader: &dyn rhi::Uploader, slot: usize, scene: &Scene, moves: bool) {
		self.plan = Plan::default();
		if moves {
			self.frame += 1;
			let frame = self.frame;
			self.retired.retain(|(at, _)| frame - at < KEEP_FRAMES);
			self.pools.retain(|_, pool| frame - pool.seen < KEEP_FRAMES);
		}

		let world = scene.world();
		let mut query = world.query::<&ParticleEmitter>().without::<&InactiveInHierarchy>();
		let mut emitters: Vec<(Entity, &ParticleEmitter)> = query.iter().collect();
		if !moves {
			let is_there = |e: &ParticleEmitter| self.pools.get(&e.id()).is_some_and(|p| p.generation == e.generation() && p.room.fits(e));
			emitters.retain(|(_, e)| is_there(e));
		}
		if emitters.is_empty() {
			return;
		}
		if emitters.len() > MAX_EMITTERS {
			if !std::mem::replace(&mut self.warned, true) {
				mochi_warn!("Only {MAX_EMITTERS} of {} particle emitters are drawn", emitters.len());
			}
			emitters.truncate(MAX_EMITTERS);
		}

		let by_entity: HashMap<Entity, usize> = emitters.iter().enumerate().map(|(i, (entity, _))| (*entity, i)).collect();
		let sources: Vec<Option<usize>> = emitters
			.iter()
			.map(|(entity, e)| {
				let parent = e.is_triggered().then(|| world.get::<&Parent>(*entity).ok().map(|p| p.get()))??;
				by_entity.get(&parent).copied()
			})
			.collect();
		let waits_for = |kind: ParticleTrigger| -> HashSet<usize> {
			emitters.iter().zip(&sources).filter(|((_, e), _)| e.settings.emit_on == kind).filter_map(|(_, source)| *source).collect()
		};
		let (deaths, hits) = (waits_for(ParticleTrigger::ParentDeath), waits_for(ParticleTrigger::ParentCollision));

		for (i, (_, e)) in emitters.iter().enumerate().filter(|_| moves) {
			let room = Room {
				capacity: e.capacity(),
				trail_points: e.trail_points(),
				deaths: deaths.contains(&i),
				hits: hits.contains(&i),
			};
			self.place(alloc, e, room);
		}

		let mut most = [0u64; 2];
		for (_, e) in &emitters {
			let live = if e.is_triggered() { e.capacity() } else { e.count() };
			most[usize::from(e.settings.blend_mode == ParticleBlendMode::AlphaBlend)] += u64::from(live) * u64::from(e.trail_points().max(1));
		}
		// Six vertices for each have to fit into 32 bits.
		let most = most.map(|n| n.min(1 << 26) as u32);
		let sorted = if most[1] == 0 { 0 } else { most[1].next_power_of_two().max(SORT_GROUP) };
		let entries = self.entries(alloc, 16 + (u64::from(most[0]) + u64::from(sorted)) * ENTRY_SIZE);
		self.plan.additive = DrawList { entries: entries + 16, count: entries, most: most[0] };
		self.plan.alpha = DrawList { entries: entries + 16 + u64::from(most[0]) * ENTRY_SIZE, count: entries + 4, most: most[1] };

		// The emitters as they are now come first, then those of the steps before.
		let mut gpu: Vec<GpuEmitter> = Vec::with_capacity(emitters.len());
		let mut spawns: Vec<ParticleSpawn> = Vec::new();
		let mut tasks: Vec<(usize, usize, Task)> = Vec::new();
		let mut earlier: Vec<GpuEmitter> = Vec::new();
		for (i, (_, e)) in emitters.iter().enumerate() {
			let mut base = self.describe(e, i);
			if let Some(source) = sources[i] {
				let parent = &self.pools[&emitters[source].1.id()];
				let [_, state, deaths, hits, _] = parent.room.layout();
				let (events, count) = if e.settings.emit_on == ParticleTrigger::ParentDeath { (deaths, 4) } else { (hits, 8) };
				base.source_events = parent.buffer.address() + events;
				base.source_count = parent.buffer.address() + state + count;
				base.source_capacity = parent.room.events();
			}
			let mut level = 0;
			let mut at = i;
			while let Some(source) = sources[at] {
				level += 1;
				at = source;
			}

			let pool = self.pools.get_mut(&e.id()).expect("the emitter's pool");
			let mut steps: Vec<&ParticleStep> = e.steps().filter(|step| moves && step.index > pool.step).collect();
			let paused = ParticleStep {
				index: pool.step,
				dt: 0.0,
				time: e.time(),
				matrix: Mat4x4::IDENTITY,
				last_matrix: Mat4x4::IDENTITY,
				used: 0,
				playing: false,
				spawns: Vec::new(),
			};
			if steps.is_empty() && pool.clear && moves {
				steps.push(&paused);
			}
			let interval = e.settings.trail_time / e.trail_points().saturating_sub(2).max(1) as f32;
			let mut now = base;
			for (k, step) in steps.iter().enumerate() {
				now = base;
				now.dt = step.dt;
				now.time = step.time;
				now.matrix = step.matrix.to_array();
				now.last_matrix = step.last_matrix.to_array();
				now.moved = movement(&step.last_matrix, &step.matrix).to_array();
				now.seed = (step.index as u32).wrapping_mul(0x9E37_79B9) ^ e.id() as u32;
				if std::mem::take(&mut pool.clear) {
					now.options |= CLEAR;
				}
				let triggered = sources[i].is_some() && step.playing && e.settings.burst_count > 0;
				if triggered {
					now.options |= TRIGGERED;
				}
				if now.trail_points > 0 {
					let tick = (step.time / interval) as u32;
					now.trail_new = tick.wrapping_sub(pool.trail_tick).min(now.trail_points);
					// Never below the number of points, so that the shader can go back from it.
					now.trail_tick = tick + now.trail_points;
					pool.trail_tick = tick;
				}
				pool.step = step.index;

				let all = e.is_triggered() || now.options & CLEAR != 0;
				let task = Task {
					emitter: 0,
					count: if all { now.capacity } else { step.used },
					spawns: spawns.len() as u64,
					spawn_count: step.spawns.len() as u32,
					events: now.has != [0; 2] || (e.is_triggered() && now.options & CLEAR != 0),
					triggered,
					level,
				};
				spawns.extend(&step.spawns);
				let last = k + 1 == steps.len();
				let at = if last { i } else { emitters.len() + earlier.len() };
				if !last {
					earlier.push(now);
				}
				tasks.push((steps.len() - 1 - k, at, task));
			}
			now.time = e.time();
			if now.trail_points > 0 {
				now.trail_tick = pool.trail_tick + now.trail_points;
				now.trail_part = (e.time() / interval - pool.trail_tick as f32).clamp(0.0, 1.0);
			}
			gpu.push(now);
		}
		gpu.extend(earlier);

		let emitters_size = std::mem::size_of_val(gpu.as_slice());
		let mut data = bytes_of(&gpu).to_vec();
		data.extend_from_slice(bytes_of(&spawns));
		let address = self.upload(alloc, uploader, slot, &data);
		let at = |i: usize| address + (i * std::mem::size_of::<GpuEmitter>()) as u64;

		let rounds = tasks.iter().map(|(back, ..)| back + 1).max().unwrap_or(0);
		self.plan.tasks.resize_with(rounds, Vec::new);
		for (back, index, mut task) in tasks {
			task.emitter = at(index);
			task.spawns = address + emitters_size as u64 + task.spawns * std::mem::size_of::<ParticleSpawn>() as u64;
			self.plan.tasks[rounds - 1 - back].push(task);
		}
		for tasks in &mut self.plan.tasks {
			tasks.sort_by_key(|t| t.level);
		}
		self.plan.emitters = address;
		self.plan.lists = emitters
			.iter()
			.enumerate()
			.map(|(i, (_, e))| (at(i), if e.is_triggered() { e.capacity() } else { e.used() }))
			.filter(|(_, count)| *count > 0)
			.collect();
	}

	/// Moves the particles, starts new ones and lists those to draw.
	pub(crate) fn simulate(&self, cmd: &mut dyn rhi::Command, depth_id: u32, scene: u64) {
		let plan = &self.plan;
		if plan.lists.is_empty() && plan.tasks.is_empty() {
			return;
		}
		let run = |cmd: &mut dyn rhi::Command, stage: &Stage, emitter: u64, spawns: u64, count: u32, per_group: u32| {
			let pc = SimPushConstants { scene, emitter, spawns, count, depth_id };
			stage.dispatch(cmd, &pc, [count.div_ceil(per_group), 1, 1]);
		};

		barrier(cmd, true);
		for tasks in &plan.tasks {
			if tasks.iter().any(|t| t.events) {
				for t in tasks.iter().filter(|t| t.events) {
					run(cmd, &self.open, t.emitter, 0, 1, 1);
				}
				barrier(cmd, false);
			}
			for tasks in tasks.chunk_by(|a, b| a.level == b.level) {
				for t in tasks.iter().filter(|t| t.count > 0) {
					run(cmd, &self.simulate, t.emitter, 0, t.count, 64);
				}
				barrier(cmd, false);
				for t in tasks.iter().filter(|t| t.spawn_count > 0) {
					run(cmd, &self.spawn, t.emitter, t.spawns, t.spawn_count, 64);
				}
				for t in tasks.iter().filter(|t| t.triggered) {
					run(cmd, &self.close, t.emitter, 0, 1, 1);
				}
				barrier(cmd, false);
			}
		}

		if plan.additive.most + plan.alpha.most > 0 {
			let sorted = if plan.alpha.most == 0 { 0 } else { plan.alpha.most.next_power_of_two().max(SORT_GROUP) };
			let pc = BeginPushConstants { counts: plan.additive.count, sorted: plan.alpha.entries, count: sorted, _pad: 0 };
			self.begin.dispatch(cmd, &pc, [sorted.max(2).div_ceil(64), 1, 1]);
			barrier(cmd, false);
			for &(emitter, count) in &plan.lists {
				run(cmd, &self.list, emitter, 0, count, 64);
			}
			barrier(cmd, false);
			for (size, merge, near) in sort_passes(sorted) {
				let pc = SortPushConstants { entries: plan.alpha.entries, size, merge: u32::from(merge) };
				let stage = if near { &self.sort_near } else { &self.sort_far };
				stage.dispatch(cmd, &pc, [sorted / SORT_GROUP, 1, 1]);
				barrier(cmd, false);
			}
		}
		barrier(cmd, true);
	}

	pub(crate) fn record(&self, cmd: &mut dyn rhi::Command, device: &dyn rhi::Device, color: &GraphTexture, depth_id: u32, scene: u64) {
		let (width, height) = (color.desc.width, color.desc.height);
		let plan = &self.plan;
		if plan.additive.most + plan.alpha.most == 0 || width == 0 || height == 0 {
			return;
		}
		let target = color.render_target(device, None);
		let stages = ShaderStage::Vertex | ShaderStage::Pixel;
		cmd.record_graphics(target.as_ref(), |pass| {
			pass.set_viewport_and_scissor(width, height);
			for (list, pipeline, options) in [(plan.additive, &self.additive_pipeline, ADDITIVE), (plan.alpha, &self.alpha_pipeline, 0)] {
				if list.most == 0 {
					continue;
				}
				let pc = ParticlePushConstants {
					scene,
					emitters: plan.emitters,
					entries: list.entries,
					count: list.count,
					depth_id,
					options,
					inv_screen_size: [1.0 / width as f32, 1.0 / height as f32],
				};
				pass.bind_pipeline(pipeline.as_ref());
				pass.push_constant(stages, 0, &pc);
				pass.draw(list.most * 6, 1, 0, 0);
			}
		});
	}


	// Internal

	/// Makes sure that `e` has a pool with `room`.
	fn place(&mut self, alloc: &dyn rhi::Allocator, e: &ParticleEmitter, room: Room) {
		if let Some(pool) = self.pools.get_mut(&e.id()) {
			pool.seen = self.frame;
			if pool.room == room {
				if pool.generation != e.generation() {
					(pool.generation, pool.clear) = (e.generation(), true);
				}
				return;
			}
		}
		let pool = Pool {
			buffer: gpu_buffer(alloc, room.layout()[4]),
			room,
			generation: e.generation(),
			clear: true,
			step: 0,
			trail_tick: 0,
			seen: self.frame,
		};
		if let Some(old) = self.pools.insert(e.id(), pool) {
			self.retired.push((self.frame, old.buffer));
		}
	}

	/// The address of a buffer for the lists.
	fn entries(&mut self, alloc: &dyn rhi::Allocator, size: u64) -> u64 {
		if self.entries.as_ref().is_none_or(|b| b.size() < size) {
			let new = gpu_buffer(alloc, size.next_power_of_two().max(16384));
			if let Some(old) = self.entries.replace(new) {
				self.retired.push((self.frame, old));
			}
		}
		self.entries.as_ref().map_or(0, |b| b.address())
	}

	fn upload(&mut self, alloc: &dyn rhi::Allocator, uploader: &dyn rhi::Uploader, slot: usize, data: &[u8]) -> u64 {
		if self.uploads.len() <= slot {
			self.uploads.resize_with(slot + 1, || None);
		}
		let buffer = &mut self.uploads[slot];
		if buffer.as_ref().is_none_or(|b| b.size() < data.len() as u64) {
			*buffer = Some(
				BufferBuilder::new((data.len() as u64).next_power_of_two().max(16384))
					.usage(BufferUsage::StorageBuffer | BufferUsage::DeviceAddress)
					.create(AllocationCreate::Mapped)
					.location(AllocationLocation::Auto)
					.build(alloc),
			);
		}
		let Some(buffer) = buffer else { return 0 };
		UploadBufferBuilder::new(buffer.as_mut(), data).time(TransferTime::Now).upload(uploader);
		buffer.address()
	}

	/// The part of an emitter that is the same in all steps.
	fn describe(&self, e: &ParticleEmitter, index: usize) -> GpuEmitter {
		let s = &e.settings;
		let pool = &self.pools[&e.id()];
		let [trails, state, deaths, hits, _] = pool.room.layout();
		let address = pool.buffer.address();
		let list = if s.blend_mode == ParticleBlendMode::Additive { self.plan.additive } else { self.plan.alpha };
		let color = |c: [f32; 4]| [c[0] * s.intensity, c[1] * s.intensity, c[2] * s.intensity, c[3]];
		let range = |[a, b]: [f32; 2]| [a.min(b), a.max(b)];
		let [shortest, longest] = range(s.lifetime);
		let mut options = match s.collision {
			ParticleCollision::Off => 0,
			ParticleCollision::Bounce => BOUNCE,
			ParticleCollision::Die => DIE,
		};
		if s.world_space {
			options |= WORLD_SPACE;
		}
		GpuEmitter {
			particles: address,
			trails: address + trails,
			state: address + state,
			deaths: address + deaths,
			hits: address + hits,
			list: list.entries,
			list_count: list.count,
			has: [u32::from(pool.room.deaths), u32::from(pool.room.hits)],
			start_color: color(s.start_color),
			end_color: color(s.end_color),
			lifetime: [shortest.max(1e-3), longest.max(1e-3)],
			speed: range(s.speed),
			start_size: s.start_size,
			end_size: s.end_size,
			cos_spread: s.spread_angle_deg.clamp(0.0, 180.0).to_radians().cos(),
			emit_radius: s.emit_radius.max(0.0),
			inherit_velocity: s.inherit_velocity,
			gravity: GRAVITY_Y * s.gravity_scale,
			drag: s.drag.max(0.0),
			turbulence: s.turbulence,
			turbulence_scale: 1.0 / s.turbulence_size.max(0.01),
			bounciness: s.bounciness.clamp(0.0, 1.0),
			friction: s.friction.clamp(0.0, 1.0),
			soft_fade: s.soft_fade_distance.max(0.0),
			time: e.time(),
			trail_width: s.trail_width.max(0.0),
			trail_points: pool.room.trail_points,
			texture_id: e.texture_id.unwrap_or(NO_TEXTURE),
			options,
			burst: s.burst_count.clamp(1, pool.room.capacity),
			capacity: pool.room.capacity,
			event_capacity: pool.room.events(),
			index: index as u32,
			..Default::default()
		}
	}
}


fn gpu_buffer(alloc: &dyn rhi::Allocator, size: u64) -> Box<dyn rhi::Buffer> {
	BufferBuilder::new(size)
		.usage(BufferUsage::StorageBuffer | BufferUsage::DeviceAddress)
		.create(AllocationCreate::Dedicated)
		.location(AllocationLocation::PreferDevice)
		.build(alloc)
}

/// Between two passes that use the same buffers, with those that draw or without.
fn barrier(cmd: &mut dyn rhi::Command, drawing: bool) {
	let stages = if drawing { PipelineStage::ComputeShader | PipelineStage::VertexShader } else { PipelineStage::ComputeShader };
	let barrier = MemoryBarrier {
		src_stage: stages,
		src_access: AccessFlags::ShaderWrite,
		dst_stage: stages,
		dst_access: AccessFlags::ShaderRead | AccessFlags::ShaderWrite,
	};
	cmd.pipeline_barrier(&[barrier], &[]);
}

/// Takes points along when an emitter moves from `from` to `to`.
fn movement(from: &Mat4x4<f32>, to: &Mat4x4<f32>) -> Mat4x4<f32> {
	if from == to {
		return Mat4x4::IDENTITY;
	}
	let moved = *to * from.inverse();
	// An emitter with a scale of 0 has no inverse.
	let gets_there = (moved * *from).to_array().iter().zip(to.to_array()).all(|(a, b)| (a - b).abs() <= 1e-3 * (1.0 + b.abs()));
	if gets_there { moved } else { Mat4x4::IDENTITY }
}

/// The passes of a bitonic sort of `count` entries, a power of two: the size of the groups, whether it merges two sorted
/// halves, and whether `sort_near` does it.
fn sort_passes(count: u32) -> Vec<(u32, bool, bool)> {
	let mut passes = Vec::new();
	if count == 0 {
		return passes;
	}
	passes.push((SORT_GROUP, true, true));
	let mut size = SORT_GROUP * 2;
	while size <= count {
		passes.push((size, true, false));
		let mut part = size / 2;
		while part > SORT_GROUP {
			passes.push((part, false, false));
			part /= 2;
		}
		passes.push((SORT_GROUP, false, true));
		size *= 2;
	}
	passes
}

fn bytes_of<T: Copy>(items: &[T]) -> &[u8] {
	unsafe { std::slice::from_raw_parts(items.as_ptr() as *const u8, std::mem::size_of_val(items)) }
}


#[cfg(test)]
mod tests {
	use super::*;

	/// `sort_pair` of `particle_sim.qw`.
	fn pair(i: u32, size: u32, merge: bool) -> (usize, usize) {
		let half = size / 2;
		let (first, at) = (i / half * size, i % half);
		((first + at) as usize, (if merge { first + size - 1 - at } else { first + at + half }) as usize)
	}

	#[test]
	fn sort_passes_put_entries_in_order() {
		for count in [512u32, 1024, 8192] {
			let mut entries: Vec<u32> = (0..count).map(|i| i.wrapping_mul(0x9E37_79B9) >> 7).collect();
			let mut run = |size: u32, merge: bool| {
				for i in 0..count / 2 {
					let (a, b) = pair(i, size, merge);
					if entries[a] < entries[b] {
						entries.swap(a, b);
					}
				}
			};
			for (size, merge, near) in sort_passes(count) {
				if !near {
					run(size, merge);
					continue;
				}
				let mut group = if merge { 2 } else { SORT_GROUP };
				while group <= SORT_GROUP {
					let mut part = group;
					while part >= 2 {
						run(part, part == group && merge);
						part /= 2;
					}
					group *= 2;
				}
			}
			assert!(entries.is_sorted_by(|a, b| a >= b), "{count} entries");
		}
	}

	#[test]
	fn an_emitter_without_size_leaves_its_particles() {
		let flat = Mat4x4::from_array([0.0; 16]);
		assert_eq!(movement(&flat, &Mat4x4::IDENTITY), Mat4x4::IDENTITY);
	}
}
