// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


//! Shows the scene as a timeline leaves it at some time, without changing the scene.


use mochi::animation::{pose_timeline, timeline_target};
use mochi::ecs::{EntityId, Inactive, World, set_active};
use mochi_files::mtimeline::{ACTIVE, Timeline};

use super::*;
use crate::editor::inspector::reflect_ui::registry;


#[derive(Clone)]
pub struct TimelinePose {
	/// The id of the entity that plays the timeline.
	pub player: u64,
	pub timeline: Arc<Timeline>,
	pub time: f32,
}

/// What is shown, and what the scene holds in place of it.
#[derive(Default)]
pub(super) struct Posed {
	pub(super) wanted: Option<TimelinePose>,
	held: bool,
	components: Vec<(Entity, &'static str, Value)>,
	active: Vec<(Entity, bool)>,
}

impl Posed {
	/// Forgets a scene that is gone.
	pub(super) fn forget(&mut self) {
		self.components.clear();
		self.active.clear();
		self.held = false;
	}

	/// Gives the scene its own values back.
	pub(super) fn restore(&mut self, world: &mut World) {
		self.held = false;
		for (entity, name, value) in self.components.drain(..) {
			if let Some(info) = registry().get(name) {
				let _ = info.apply(world, entity, &value);
			}
		}
		for (entity, on) in self.active.drain(..) {
			if world.contains(entity) {
				set_active(world, entity, on);
			}
		}
	}

	/// Shows what is wanted. True if that changed the scene.
	pub(super) fn show(&mut self, world: &mut World) -> bool {
		let Some(pose) = self.wanted.clone().filter(|_| !self.held) else { return false };
		let Some(player) = EntityId::from_raw(pose.player).find(world) else { return false };
		self.held = true;
		for track in &pose.timeline.tracks {
			let Some(entity) = timeline_target(world, player, &track.target) else { continue };
			if track.component == ACTIVE {
				self.active.push((entity, world.get::<&Inactive>(entity).is_err()));
			} else if let Some(info) = registry().get(&track.component)
				&& !self.components.iter().any(|(e, name, _)| (*e, *name) == (entity, info.name()))
				&& let Some(value) = info.get(world, entity)
			{
				self.components.push((entity, info.name(), value));
			}
		}
		pose_timeline(world, registry(), player, &pose.timeline, pose.time);
		true
	}
}


#[cfg(test)]
mod tests {
	use mochi::ecs::Name;
	use mochi_files::mtimeline::{TimelineKey, TimelineTrack, TimelineValue};
	use super::*;

	#[test]
	fn a_pose_leaves_no_trace() {
		let mut world = World::new();
		let place = LocalTransform::new(Vec3::new(1.0, 2.0, 3.0));
		let entity = world.spawn((EntityId::from_raw(7), Name::new("Door"), place));
		let track = |component: &str, field: &str, value| TimelineTrack {
			component: component.into(),
			field: field.into(),
			keys: vec![TimelineKey { time: 0.0, value, ease: Default::default() }],
			..Default::default()
		};
		let tracks = vec![track("Transform", "translation", TimelineValue::Vec3(9.0, 0.0, 0.0)), track(ACTIVE, "", TimelineValue::Bool(false))];
		let timeline = Arc::new(Timeline { tracks, ..Default::default() });
		let mut posed = Posed { wanted: Some(TimelinePose { player: 7, timeline, time: 1.0 }), ..Default::default() };
		assert!(posed.show(&mut world) && !posed.show(&mut world));
		assert_eq!(world.get::<&LocalTransform>(entity).unwrap().translation.x, 9.0);
		assert!(world.get::<&Inactive>(entity).is_ok());
		posed.restore(&mut world);
		assert_eq!(*world.get::<&LocalTransform>(entity).unwrap(), place);
		assert!(world.get::<&Inactive>(entity).is_err());
	}
}
