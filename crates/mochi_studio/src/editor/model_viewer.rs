// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın
//! The model tab: the model with its clips, bones and keys.


use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use mochi::math::Vec3;
use nimbus::core::{Anchor, ObjectID, TaskQueue, UiTree};
use nimbus::ext::timeline::{Keyframe, KeyframeInterp, TimelineTrack, TimelineView};
use nimbus::math::Color;
use nimbus::ui::{Button, ButtonVariant, Check, Choice, ComboBox, HBox, SplitView, Text, TreeItem, TreeView, VBox};

use crate::preview::{ImageView, Info, Light, Motion, Previews, Subject};
use super::asset_tab::{open_tab, scroll_box};
use super::commands::refuse;
use super::inspector::fields::{insert_label, insert_section};
use super::inspector::reflect_ui::spin;
use super::state::{EditorState, clear_children};


/// Clips baked at every frame have too many keys to show one by one.
const MOST_KEYS: usize = 120;

/// Play, loop, speed and a timeline for the clips of the model in `view`.
#[derive(Clone)]
pub struct Player {
	view: ObjectID,
	motion: Arc<Mutex<Motion>>,
	previews: Previews,
	play: ObjectID,
	clips: ObjectID,
	time: ObjectID,
	timeline: ObjectID,
}

impl Player {
	pub fn new(tree: &mut UiTree, parent: ObjectID, view: ObjectID, previews: &Previews) -> Self {
		let motion = Arc::new(Mutex::new(Motion::default()));
		let bar = tree.insert_child(parent, HBox::builder().spacing(8.0).color(Color::TRANSPARENT).build());
		tree.set_anchor(bar, Some(Anchor::TopFill));
		let change = |change: fn(&mut Motion, f64)| {
			let (motion, previews) = (Arc::clone(&motion), previews.clone());
			move |value: f64| {
				let mut motion = motion.lock().unwrap();
				change(&mut motion, value);
				previews.set_motion(view, motion.clone());
			}
		};
		let toggle = change(|m, _| m.playing = !m.playing);
		let play = tree.insert_child(bar, Button::builder().text("Pause").variant(ButtonVariant::Filled).on_click(move || toggle(0.0)).build());
		let clips = tree.insert_child(bar, HBox::builder().color(Color::TRANSPARENT).build());
		tree.set_anchor(clips, Some(Anchor::Fill));
		let looping = change(|m, v| m.looping = v != 0.0);
		tree.insert_child(bar, Check::builder().text("Loop").checked(true).on_changed(move |on: bool| looping(f64::from(on))).build());
		let bones = change(|m, v| m.bones = v != 0.0);
		tree.insert_child(bar, Check::builder().text("Bones").checked(false).on_changed(move |on: bool| bones(f64::from(on))).build());
		let time = tree.insert_child(bar, Text::builder().text("").font_size(12.0).build());

		let (seek, seek_motion) = (previews.clone(), Arc::clone(&motion));
		let timeline = TimelineView::builder().duration(1.0).snap(false).on_time_changed(move |t: f32| {
			let mut motion = seek_motion.lock().unwrap();
			if motion.playing {
				motion.playing = false;
				seek.set_motion(view, motion.clone());
			}
			seek.seek(view, t);
		});
		let timeline = tree.insert_child(parent, timeline.build());
		tree.set_anchor(timeline, Some(Anchor::Fill));
		Self { view, motion, previews: previews.clone(), play, clips, time, timeline }
	}

	/// The clip list, once it is known.
	fn show_clips(&self, tree: &mut UiTree, info: &Info) {
		clear_children(tree, self.clips);
		let names: Vec<String> = info.clips.iter().map(|(name, _)| name.clone()).collect();
		let (motion, previews, view) = (Arc::clone(&self.motion), self.previews.clone(), self.view);
		let list = ComboBox::builder().items(names).selected(info.clip).on_changed(move |_: usize, name: String| {
			let mut motion = motion.lock().unwrap();
			(motion.clip, motion.playing) = (name, true);
			previews.set_motion(view, motion.clone());
		});
		let id = tree.insert_child(self.clips, list.build());
		tree.set_anchor(id, Some(Anchor::Fill));
	}

	pub fn update(&self, tree: &mut UiTree, info: &Info, last: &Info) {
		if info.clips != last.clips {
			self.show_clips(tree, info);
			tree.needs_layout = true;
		}
		let length = info.clips.get(info.clip).map_or(0.0, |c| c.1);
		if let Some(text) = tree.get_widget_mut::<Text>(self.time) {
			text.text = format!("{:.2} / {length:.2} s", info.time);
		}
		if let Some(button) = tree.get_widget_mut::<Button>(self.play) {
			button.label = if self.motion.lock().unwrap().playing { "Pause" } else { "Play" }.to_string();
		}
		let Some(view) = tree.get_widget_mut::<TimelineView>(self.timeline) else { return };
		if !Arc::ptr_eq(&info.keys, &last.keys) || info.clip != last.clip {
			view.duration = length.max(0.1);
			view.tracks = info.keys.iter().map(|(bone, times)| track(bone, times)).collect();
		}
		view.set_playhead(info.time);
	}
}

fn track(bone: &str, times: &[f32]) -> TimelineTrack {
	let step = times.len().div_ceil(MOST_KEYS).max(1);
	let keys = times.iter().step_by(step).map(|&t| Keyframe::new(t, 0.0).with_interp(KeyframeInterp::Linear)).collect();
	let mut track = TimelineTrack::new(bone).with_keyframes(keys);
	track.locked = true;
	track
}

pub fn open_model_tab(tree: &mut UiTree, state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue, path: PathBuf) {
	let Some(pane) = open_tab(tree, state, &path) else { return };
	let (previews, project, rel) = {
		let guard = state.lock().unwrap();
		(guard.previews.clone(), guard.entry.project_dir.clone(), guard.path_of(&path))
	};
	let split = tree.insert_child(pane, SplitView::horizontal(300.0));
	tree.set_anchor(split, Some(Anchor::Fill));
	let main = tree.insert_child(split, SplitView::vertical(200.0));
	let view = tree.insert_child(main, ImageView::new(0.0).orbiting(previews.turner()));
	let below = tree.insert_child(main, VBox::builder().spacing(6.0).color(Color::TRANSPARENT).build());
	let player = Player::new(tree, below, view, &previews);

	let side = scroll_box(tree, split);
	let (st, tk, file) = (Arc::clone(state), tasks.clone(), rel.clone());
	let add = Button::builder().text("Add to the Scene").variant(ButtonVariant::Filled).on_click(move || {
		let result = {
			let mut guard = st.lock().unwrap();
			let [x, y, z] = guard.camera.target;
			guard.add_file_to_scene(&file, Vec3::new(x, y, z))
		};
		match result {
			Ok(done) => super::commands::push_refresh(&st, &tk, "OK", done),
			Err(e) => refuse(&st, &tk, e),
		}
	});
	let add = tree.insert_child(side, add.build());
	tree.set_anchor(add, Some(Anchor::TopFill));
	let lights = previews.clone();
	let light = Choice::builder().tabs(["Studio", "Daylight"]).on_changed(move |i: i32, _: String| {
		lights.set_light(view, if i == 0 { Light::Studio } else { Light::Daylight });
	});
	tree.insert_child(side, light.build());
	let speed = (Arc::clone(&player.motion), previews.clone());
	spin(tree, side, "Speed", 1.0, (0.0, 10.0), 0.1, 2, move |v| {
		let mut motion = speed.0.lock().unwrap();
		motion.speed = v as f32;
		speed.1.set_motion(view, motion.clone());
	});
	let facts = insert_section(tree, side, "Model", true);

	let mut last = Info::default();
	previews.watch(view, move |tree, info| {
		player.update(tree, info, &last);
		if (info.triangles, &info.error, info.bones.len()) != (last.triangles, &last.error, last.bones.len()) {
			clear_children(tree, facts);
			show_facts(tree, facts, info);
			tree.needs_layout = true;
		}
		last = info.clone();
	});
	previews.show(view, Subject::Model { path: rel, graph: None }, &project);
}

pub fn show_facts(tree: &mut UiTree, parent: ObjectID, info: &Info) {
	if let Some(error) = &info.error {
		insert_label(tree, parent, error);
	}
	let [x, y, z] = info.size;
	insert_label(tree, parent, &format!("Size: {x:.2} x {y:.2} x {z:.2} m"));
	insert_label(tree, parent, &format!("Triangles: {}", info.triangles));
	insert_label(tree, parent, &format!("Material slots: {}", info.materials));
	insert_label(tree, parent, &format!("Clips: {}", info.clips.len()));
	if !info.bones.is_empty() {
		insert_label(tree, parent, &format!("Nodes: {}", info.bones.len()));
		let items = info.bones.iter().map(TreeItem::new).collect();
		let list = tree.insert_child(parent, TreeView::builder().items(items).build());
		tree.set_anchor(list, Some(Anchor::TopFill));
	}
}
