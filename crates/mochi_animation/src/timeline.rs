// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::sync::Arc;

use mochi_ecs::{Component, ComponentRegistry, Entity, InactiveInHierarchy, LocalTransform, Name, Parent, World, hecs, set_active};
use mochi_except::mochi_warn;
use mochi_files::mtimeline::{ACTIVE, Timeline, TimelineSound, TimelineTrack, TimelineValue};
use mochi_math::{Quat, Rad};
use mochi_reflect::{Reflect, Value};


/// What a timeline does at its end.
#[derive(Reflect, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TimelineMode {
	/// Stops there.
	#[default]
	Once,
	Loop,
	/// Goes back to the start, and so on.
	PingPong,
}

/// Plays a timeline (`.mtimeline.ron`) on the entity and what is below it.
#[derive(Component, Clone, Debug, PartialEq)]
#[component(category = "Animation")]
pub struct TimelinePlayer {
	#[reflect(asset = "timeline")]
	pub timeline: String,
	pub autoplay: bool,
	pub mode: TimelineMode,
	#[reflect(range(0.0, 100.0))]
	pub speed: f32,
}

impl Default for TimelinePlayer {
	fn default() -> Self {
		Self { timeline: String::new(), autoplay: true, mode: TimelineMode::Once, speed: 1.0 }
	}
}

/// Where a track writes: the entity, and what its field holds now, which decides the kind of the value.
type Bound = Option<(Entity, Value)>;

/// The runtime side of a [`TimelinePlayer`], added by the asset manager.
#[derive(Clone, Debug)]
pub struct TimelineState {
	/// The [`TimelinePlayer::timeline`] this was loaded for.
	path: String,
	/// `None` if it could not be loaded.
	timeline: Option<Arc<Timeline>>,
	bound: Option<Vec<Bound>>,
	time: f32,
	playing: bool,
	backwards: bool,
	finished: bool,
	/// The start itself, whose events are due.
	begins: bool,
	/// Shows a time that was set while it does not play.
	moved: bool,
	fired: Vec<String>,
}

impl TimelineState {
	pub fn new(path: String, timeline: Option<Arc<Timeline>>, playing: bool) -> Self {
		Self {
			path,
			timeline,
			bound: None,
			time: 0.0,
			playing,
			backwards: false,
			finished: false,
			begins: true,
			moved: false,
			fired: Vec::new(),
		}
	}

	pub fn path(&self) -> &str {
		&self.path
	}

	/// Plays from the start.
	pub fn play(&mut self) {
		self.time = 0.0;
		self.bound = None;
		(self.playing, self.begins, self.backwards, self.finished) = (true, true, false, false);
	}

	pub fn set_paused(&mut self, paused: bool) {
		self.playing = !paused && !self.finished;
	}

	pub fn is_playing(&self) -> bool {
		self.playing
	}

	/// Whether a timeline that does not repeat has come to its end.
	pub fn finished(&self) -> bool {
		self.finished
	}

	/// In seconds.
	pub fn time(&self) -> f32 {
		self.time
	}

	/// Goes to a time without the events and sounds on the way.
	pub fn seek(&mut self, time: f32) {
		self.time = time.max(0.0).min(self.timeline.as_ref().map_or(f32::MAX, |t| t.duration));
		(self.begins, self.finished, self.moved) = (false, false, true);
	}

	/// Whether playback came to this event in the last update.
	pub fn event_fired(&self, name: &str) -> bool {
		self.fired.iter().any(|f| f == name)
	}

	/// Moves on by `step` seconds and returns the parts of the timeline that were played: from, to, and whether `from`
	/// itself belongs to it.
	fn advance(&mut self, step: f32, duration: f32, mode: TimelineMode) -> Vec<(f32, f32, bool)> {
		let mut left = step;
		let mut parts = Vec::new();
		// A very long frame does not play a short timeline over and over.
		for _ in 0..4 {
			let from = self.time;
			let to = if self.backwards { from - left } else { from + left };
			self.time = to.clamp(0.0, duration);
			parts.push((from, self.time, std::mem::take(&mut self.begins)));
			let over = if self.backwards { -to } else { to - duration };
			if over < 0.0 {
				break;
			}
			left = over;
			match mode {
				TimelineMode::Once => {
					(self.playing, self.finished) = (false, true);
					break;
				}
				TimelineMode::Loop => (self.time, self.begins, self.backwards) = (0.0, true, false),
				TimelineMode::PingPong => self.backwards = !self.backwards,
			}
		}
		parts
	}
}


/// The entity that a [`TimelineTrack::target`] of the timeline on `player` names.
pub fn timeline_target(world: &World, player: Entity, target: &str) -> Option<Entity> {
	let named = |entity: Entity, name: &str| world.get::<&Name>(entity).is_ok_and(|n| n.as_str() == name);
	let (mut found, path) = match target.strip_prefix('/') {
		Some(path) => (None, path),
		None => (Some(player), target),
	};
	for name in path.split('/').filter(|n| !n.is_empty()) {
		found = Some(match found {
			Some(parent) => {
				let children = world.get::<&mochi_ecs::Children>(parent).ok()?;
				children.as_slice().iter().copied().find(|c| named(*c, name))?
			}
			None => world.query::<&Name>().without::<&Parent>().iter().find(|(_, n)| n.as_str() == name)?.0,
		});
	}
	found
}

/// What `value` is for a field that holds `like`. `None` if it does not fit.
pub fn field_value(track: &TimelineTrack, value: &TimelineValue, like: &Value) -> Option<Value> {
	Some(match (value, like) {
		(TimelineValue::Vec3(x, y, z), Value::Vec4(_)) if is_rotation(track) => {
			let turn = |deg: f32| Rad::new(deg.to_radians());
			let q = (Quat::from_rotation_z(turn(*z)) * Quat::from_rotation_y(turn(*y)) * Quat::from_rotation_x(turn(*x))).normalize();
			Value::Vec4([q.x, q.y, q.z, q.w])
		}
		(TimelineValue::Bool(b), Value::Bool(_)) => Value::Bool(*b),
		(TimelineValue::Number(n), Value::Float(_)) => Value::Float(f64::from(*n)),
		(TimelineValue::Number(n), Value::Int(_)) => Value::Int(n.round() as i64),
		(TimelineValue::Vec2(x, y), Value::Vec2(_)) => Value::Vec2([*x, *y]),
		(TimelineValue::Vec3(x, y, z), Value::Vec3(_)) => Value::Vec3([*x, *y, *z]),
		(TimelineValue::Vec4(x, y, z, w), Value::Vec4(_)) => Value::Vec4([*x, *y, *z, *w]),
		(TimelineValue::Text(t), Value::String(_)) => Value::String(t.clone()),
		(TimelineValue::Text(t), Value::Enum(_)) => Value::Enum(t.clone()),
		_ => return None,
	})
}

/// Whether the keys of the track are degrees and its field is a quaternion.
pub fn is_rotation(track: &TimelineTrack) -> bool {
	track.component == LocalTransform::NAME && track.field == "rotation"
}

fn bind(world: &World, registry: &ComponentRegistry, player: Entity, track: &TimelineTrack) -> Result<(Entity, Value), String> {
	let entity = timeline_target(world, player, &track.target).ok_or_else(|| format!("there is no entity '{}'", track.target))?;
	if track.component == ACTIVE {
		return Ok((entity, Value::None));
	}
	let info = registry.get(&track.component).ok_or_else(|| format!("there is no component '{}'", track.component))?;
	let value = info.get(world, entity).ok_or_else(|| format!("'{}' has no {}", track.target, track.component))?;
	let like = value.get_path(&track.field).ok_or_else(|| format!("{} has no field '{}'", track.component, track.field))?;
	match track.keys.first() {
		Some(key) if field_value(track, &key.value, like).is_none() => {
			Err(format!("{}.{} is a {}, not what the keys hold", track.component, track.field, like.kind_name()))
		}
		_ => Ok((entity, like.clone())),
	}
}

fn write(world: &mut World, registry: &ComponentRegistry, track: &TimelineTrack, (entity, like): &(Entity, Value), time: f32) {
	let Some(value) = track.sample(time) else { return };
	if track.component == ACTIVE {
		if let TimelineValue::Bool(on) = value
			&& on == world.get::<&mochi_ecs::Inactive>(*entity).is_ok()
		{
			set_active(world, *entity, on);
		}
	} else if let (Some(info), Some(value)) = (registry.get(&track.component), field_value(track, &value, like)) {
		// The entity or its component may be gone; the track then does nothing.
		let _ = info.apply(world, *entity, &Value::at_path(&track.field, value));
	}
}

/// Puts everything that `timeline` changes to where it is at `time`, as if `player` played it. Returns what is wrong
/// with its tracks.
pub fn pose_timeline(world: &mut World, registry: &ComponentRegistry, player: Entity, timeline: &Timeline, time: f32) -> Vec<String> {
	let mut problems = Vec::new();
	for track in &timeline.tracks {
		match bind(world, registry, player, track) {
			Ok(bound) => write(world, registry, track, &bound, time),
			Err(e) => problems.push(e),
		}
	}
	problems
}

/// Plays all [`TimelinePlayer`]s on by `dt` seconds. Returns the sounds that are due, with the entities that play them.
pub fn update_timelines(world: &mut World, registry: &ComponentRegistry, dt: f32) -> Vec<(Entity, TimelineSound)> {
	let mut sounds = Vec::new();
	let players: Vec<Entity> = world.query_mut::<hecs::With<&TimelineState, &TimelinePlayer>>().into_iter().map(|(e, _)| e).collect();
	for entity in players {
		let Ok((state, player, inactive)) =
			world.query_one_mut::<(&mut TimelineState, &TimelinePlayer, Option<&InactiveInHierarchy>)>(entity)
		else {
			continue;
		};
		state.fired.clear();
		let Some(timeline) = state.timeline.clone().filter(|_| state.playing || state.moved) else { continue };
		// What is switched off waits, unless its own timeline did it.
		if inactive.is_some() && !timeline.tracks.iter().any(|t| t.component == ACTIVE && t.target.is_empty()) {
			continue;
		}
		let parts = match state.playing {
			true => state.advance(dt * player.speed.max(0.0), timeline.duration, player.mode),
			false => Vec::new(),
		};
		state.moved = false;
		let due = |time: f32| {
			parts.iter().any(|&(from, to, begins)| if from <= to { (time > from || (begins && time == from)) && time <= to } else { time < from && time >= to })
		};
		state.fired.extend(timeline.events.iter().filter(|e| due(e.time)).map(|e| e.name.clone()));
		sounds.extend(timeline.sounds.iter().filter(|s| due(s.time)).map(|s| (entity, s.clone())));
		let (time, path) = (state.time, state.path.clone());
		let bound = state.bound.take().unwrap_or_else(|| {
			let mut bound = Vec::new();
			for track in &timeline.tracks {
				let found = bind(world, registry, entity, track).inspect_err(|e| mochi_warn!("Timeline '{path}': {e}"));
				bound.push(found.ok());
			}
			bound
		});
		for (track, bound) in timeline.tracks.iter().zip(&bound) {
			if let Some(bound) = bound {
				write(world, registry, track, bound, time);
			}
		}
		if let Ok(mut state) = world.get::<&mut TimelineState>(entity) {
			state.bound = Some(bound);
		}
	}
	sounds
}


#[cfg(test)]
mod tests {
	use mochi_ecs::{Inactive, set_parent};
	use mochi_files::mtimeline::{KeyEase, TimelineEvent, TimelineKey};
	use mochi_math::Vec3;
	use super::*;

	fn track(target: &str, component: &str, field: &str, values: [TimelineValue; 2]) -> TimelineTrack {
		let keys = values.into_iter().enumerate().map(|(i, value)| TimelineKey { time: i as f32, value, ease: KeyEase::Linear }).collect();
		TimelineTrack { target: target.into(), component: component.into(), field: field.into(), keys }
	}

	fn world(timeline: Timeline, mode: TimelineMode) -> (World, ComponentRegistry, [Entity; 3]) {
		let mut registry = ComponentRegistry::new();
		mochi_ecs::register(&mut registry);
		let mut world = World::new();
		timeline.validate().unwrap();
		let state = TimelineState::new(String::new(), Some(Arc::new(timeline)), true);
		let player = world.spawn((Name::new("Gate"), LocalTransform::default(), TimelinePlayer { mode, ..Default::default() }, state));
		let door = world.spawn((Name::new("Door"), LocalTransform::default()));
		let lamp = world.spawn((Name::new("Lamp"), LocalTransform::default()));
		set_parent(&mut world, door, player);
		(world, registry, [player, door, lamp])
	}

	fn gate() -> Timeline {
		let vec3 = |x| TimelineValue::Vec3(x, 0.0, 0.0);
		Timeline {
			duration: 1.0,
			tracks: vec![
				track("Door", "Transform", "translation", [vec3(0.0), vec3(4.0)]),
				track("Door", "Transform", "rotation", [vec3(0.0), vec3(180.0)]),
				track("/Lamp", ACTIVE, "", [TimelineValue::Bool(true), TimelineValue::Bool(false)]),
				track("Nobody", "Transform", "translation", [vec3(0.0), vec3(1.0)]),
			],
			events: vec![TimelineEvent { time: 0.0, name: "start".into() }, TimelineEvent { time: 1.0, name: "open".into() }],
			sounds: vec![TimelineSound { time: 0.5, path: "a.ogg".into(), volume: 1.0, spatial: false }],
		}
	}

	#[test]
	fn a_timeline_moves_what_its_tracks_name() {
		let (mut world, registry, [player, door, lamp]) = world(gate(), TimelineMode::Once);
		let fired = |world: &World, name| world.get::<&TimelineState>(player).unwrap().event_fired(name);
		assert!(update_timelines(&mut world, &registry, 0.25).is_empty());
		assert!(fired(&world, "start") && !fired(&world, "open"));
		assert_eq!(update_timelines(&mut world, &registry, 0.25).len(), 1);
		assert!(!fired(&world, "start"));
		let half = *world.get::<&LocalTransform>(door).unwrap();
		assert!((half.translation.x - 2.0).abs() < 1e-5);
		assert!((half.rotation * Vec3::new(0.0, 1.0, 0.0)).z > 0.999);
		assert!(world.get::<&Inactive>(lamp).is_err());
		update_timelines(&mut world, &registry, 9.0);
		assert!(fired(&world, "open") && world.get::<&Inactive>(lamp).is_ok());
		assert!(world.get::<&TimelineState>(player).unwrap().finished());

		// Afterwards the entity is free, until it is played again.
		world.get::<&mut LocalTransform>(door).unwrap().translation.x = 7.0;
		update_timelines(&mut world, &registry, 0.5);
		assert_eq!(world.get::<&LocalTransform>(door).unwrap().translation.x, 7.0);
		world.get::<&mut TimelineState>(player).unwrap().seek(0.75);
		update_timelines(&mut world, &registry, 0.5);
		assert_eq!(world.get::<&LocalTransform>(door).unwrap().translation.x, 3.0);
	}

	#[test]
	fn repeats_go_around_or_back() {
		let x = |mode, steps: &[f32]| {
			let (mut world, registry, [player, door, _]) = world(gate(), mode);
			let mut opened = 0;
			for dt in steps {
				update_timelines(&mut world, &registry, *dt);
				opened += usize::from(world.get::<&TimelineState>(player).unwrap().event_fired("open"));
			}
			let x = world.get::<&LocalTransform>(door).unwrap().translation.x;
			((x * 100.0).round() / 100.0, opened)
		};
		assert_eq!(x(TimelineMode::Loop, &[0.75, 0.5]), (1.0, 1));
		assert_eq!(x(TimelineMode::PingPong, &[0.75, 0.5]), (3.0, 1));
		assert_eq!(x(TimelineMode::PingPong, &[0.75, 0.5, 1.0, 0.25]), (2.0, 1));
	}

	#[test]
	fn a_pose_names_what_does_not_fit() {
		let (mut world, registry, [player, door, _]) = world(gate(), TimelineMode::Once);
		assert_eq!(pose_timeline(&mut world, &registry, player, &gate(), 1.0), ["there is no entity 'Nobody'"]);
		assert_eq!(world.get::<&LocalTransform>(door).unwrap().translation.x, 4.0);
		let wrong = Timeline { tracks: vec![track("Door", "Transform", "scale", [TimelineValue::Number(1.0), TimelineValue::Number(2.0)])], ..gate() };
		assert!(pose_timeline(&mut world, &registry, player, &wrong, 0.0)[0].contains("vec3"));
	}
}
