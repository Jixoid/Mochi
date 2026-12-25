// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


//! The tab of a timeline (`.mtimeline.ron`): keys on tracks, events and sounds, shown in the open scene.


use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use mochi::animation::{TimelineMode, TimelinePlayer, is_rotation};
use mochi::ecs::{Component, Inactive};
use mochi::math::Ease;
use mochi::reflect::{Reflect, TypeInfo, Value};
use mochi_files::mtimeline::{ACTIVE, KeyEase, Timeline, TimelineEvent, TimelineKey, TimelineSound, TimelineTrack, TimelineValue};
use mochi_files::params::{ParamValue, ShaderParam};
use mochi_nimbus::{AssetKind, FileDropFieldConfig, insert_file_drop_field};
use nimbus::core::{Anchor, ObjectID, TaskQueue, UiTree};
use nimbus::ext::dock::{DockArea, DockNode, DockSplitAxis};
use nimbus::ext::timeline::{CurveEditor, Keyframe, TimelineEdit, TimelineTrack as Row, TimelineView};
use nimbus::math::{Color, Vec2};
use nimbus::ui::{Check, ComboBox, ContextMenu, PopupItem, SplitView, VBox};

use super::asset_tab::{FileEditor, open_tab_beside, ron_file, scroll_box};
use super::commands::refuse;
use super::inspector::fields::{insert_label, insert_section};
use super::inspector::params::param_field;
use super::inspector::rebuild_inspector;
use super::inspector::reflect_ui::{asset_kind, registry, spin, title_case};
use super::pixel_editor::tool_buttons;
use super::posing::{KeyField, Posing, is_switch, key_fields, key_value};
use super::sheet_editor::{small_button, text_enter, text_field};
use super::state::{EditorState, clear_children};
use super::viewport::sync_gizmo_from_selection;


type Editor = FileEditor<Timeline>;

const FPS: f32 = 30.0;

/// Keys that were copied: their track, and the key with a time from the first one on.
static CLIPBOARD: Mutex<Vec<(TimelineTrack, TimelineKey)>> = Mutex::new(Vec::new());

/// Selected rows and keys. Events and sounds are the two rows below the tracks.
#[derive(Clone, Debug, Default, PartialEq)]
struct Pick {
	row: Option<usize>,
	keys: Vec<(usize, usize)>,
}

#[derive(Clone)]
struct TimelineTab {
	editor: Editor,
	pick: Arc<Mutex<Pick>>,
	time: Arc<Mutex<f32>>,
	record: Arc<Mutex<bool>>,
	bar: ObjectID,
	view: ObjectID,
	panel: ObjectID,
}

pub fn open_timeline_tab(tree: &mut UiTree, state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue, path: PathBuf) {
	let text = std::fs::read_to_string(&path).map_err(|e| e.to_string());
	let timeline: Timeline = match text.and_then(|t| ron::from_str(&t).map_err(|e| e.to_string())) {
		Ok(timeline) => timeline,
		Err(e) => return refuse(state, tasks, format!("Cannot open {}: {e}", path.display())),
	};
	// The scene stays in sight.
	let Some(beside) = state.lock().unwrap().ids.map(|ids| ids.console_pane) else { return };
	let Some(pane) = open_tab_beside(tree, state, &path, beside) else { return };
	if let Some(dock) = state.lock().unwrap().ids.and_then(|ids| tree.get_widget_mut::<DockArea>(ids.dock_area)) {
		make_room(&mut dock.root, pane);
	}
	let editor = Editor::new(state, tasks, pane, &path, timeline, |timeline| {
		timeline.validate()?;
		ron_file(timeline)
	});
	let column = tree.insert_child(pane, VBox::builder().spacing(6.0).color(Color::TRANSPARENT).build());
	tree.set_anchor(column, Some(Anchor::Fill));
	let bar = tree.insert_child(column, VBox::builder().color(Color::TRANSPARENT).build());
	tree.set_anchor(bar, Some(Anchor::TopFill));
	let split = tree.insert_child(column, SplitView::horizontal(300.0));
	tree.set_anchor(split, Some(Anchor::Fill));
	let view = tree.insert_child(split, TimelineView::builder().fps(FPS).build());
	tree.set_anchor(view, Some(Anchor::Fill));
	let panel = scroll_box(tree, split);
	let tab = TimelineTab { editor: editor.clone(), pick: Arc::default(), time: Arc::default(), record: Arc::default(), bar, view, panel };

	if let Some(widget) = tree.get_widget_mut::<TimelineView>(view) {
		(widget.header_width, widget.row_height, widget.track_buttons) = (230.0, 26.0, false);
		let this = tab.clone();
		widget.on_edit = Some(Box::new(move |edit| this.edited(edit)));
		let this = tab.clone();
		widget.on_time_changed = Some(nimbus::core::MethodCallback::new(move |time: f32| {
			let tab = this.clone();
			this.editor.tasks.push_tree(move |tree| tab.show_time(tree, time));
		}));
	}
	let this = tab.clone();
	editor.on_command(move |command| this.command(command));
	let this = tab.clone();
	editor.on_change(move |tree, timeline, all| this.show(tree, timeline, all));
	let (st, tk) = (Arc::clone(state), tasks.clone());
	if let Some(asset) = state.lock().unwrap().asset_tabs.iter_mut().find(|t| t.pane == pane) {
		asset.on_close = Some(Box::new(move || {
			{
				let mut guard = st.lock().unwrap();
				if guard.posing.as_ref().is_none_or(|p| p.editor.pane != pane) {
					return;
				}
				guard.posing = None;
				guard.show_pose();
			}
			tk.clone().push_tree(move |tree| {
				sync_gizmo_from_selection(tree, &st);
				rebuild_inspector(tree, &st, &tk);
			});
		}));
	}
	tab.show_bar(tree);
	editor.refresh();
	let tasks = tasks.clone();
	tasks.push_tree(move |tree| tab.fit(tree));
}

/// Gives the panes below the scene enough height for some tracks.
fn make_room(node: &mut DockNode, pane: ObjectID) {
	if let DockNode::Split { axis, ratio, first, second } = node {
		if *axis == DockSplitAxis::Vertical && matches!(&**second, DockNode::Tabs { panes, .. } if panes.contains(&pane)) {
			*ratio = ratio.min(0.6);
		}
		make_room(first, pane);
		make_room(second, pane);
	}
}

fn last_time(timeline: &Timeline) -> f32 {
	let keys = timeline.tracks.iter().flat_map(|t| &t.keys).map(|k| k.time);
	keys.chain(timeline.events.iter().map(|e| e.time)).chain(timeline.sounds.iter().map(|s| s.time)).fold(0.0, f32::max)
}

/// Moves keys, events and sounds. A key that lands on another one takes its place. Returns where they are now.
fn move_keys(timeline: &mut Timeline, keys: &[(usize, usize)], by: f32) -> Vec<(usize, usize)> {
	let rows = timeline.tracks.len();
	let duration = timeline.duration;
	let moved = |time: f32| (time + by).clamp(0.0, duration);
	let mut now = Vec::new();
	for (row, track) in timeline.tracks.iter_mut().enumerate() {
		let is_moved = |i: usize| keys.contains(&(row, i));
		if !(0..track.keys.len()).any(is_moved) {
			continue;
		}
		let mut all: Vec<(bool, TimelineKey)> = track.keys.drain(..).enumerate().map(|(i, key)| (is_moved(i), key)).collect();
		all.iter_mut().filter(|(m, _)| *m).for_each(|(_, key)| key.time = moved(key.time));
		let places: Vec<f32> = all.iter().filter(|(m, _)| *m).map(|(_, k)| k.time).collect();
		all.retain(|(m, k)| *m || places.iter().all(|t| (t - k.time).abs() > 1e-3));
		all.sort_by(|(_, a), (_, b)| a.time.total_cmp(&b.time));
		now.extend(all.iter().enumerate().filter(|(_, (m, _))| *m).map(|(i, _)| (row, i)));
		track.keys = all.into_iter().map(|(_, key)| key).collect();
	}
	for &(row, i) in keys.iter().filter(|(row, _)| *row >= rows) {
		let time = match row - rows {
			0 => timeline.events.get_mut(i).map(|e| &mut e.time),
			_ => timeline.sounds.get_mut(i).map(|s| &mut s.time),
		};
		if let Some(time) = time {
			*time = moved(*time);
			now.push((row, i));
		}
	}
	now
}

fn remove_keys(timeline: &mut Timeline, keys: &[(usize, usize)]) {
	fn keep<T>(list: &mut Vec<T>, row: usize, keys: &[(usize, usize)]) {
		let mut i = 0;
		list.retain(|_| {
			i += 1;
			!keys.contains(&(row, i - 1))
		});
	}
	let rows = timeline.tracks.len();
	timeline.tracks.iter_mut().enumerate().for_each(|(row, track)| keep(&mut track.keys, row, keys));
	keep(&mut timeline.events, rows, keys);
	keep(&mut timeline.sounds, rows + 1, keys);
}

/// Puts copied keys at `time`, each into its own track. Returns where they are now.
fn paste_keys(timeline: &mut Timeline, copied: &[(TimelineTrack, TimelineKey)], time: f32) -> Vec<(usize, usize)> {
	let mut pasted = Vec::new();
	for (from, key) in copied {
		let at = time + key.time;
		if at > timeline.duration + 1e-3 {
			continue;
		}
		let is_it = |t: &TimelineTrack| (&t.target, &t.component, &t.field) == (&from.target, &from.component, &from.field);
		let i = timeline.tracks.iter().position(is_it).unwrap_or_else(|| {
			timeline.tracks.push(TimelineTrack { keys: Vec::new(), ..from.clone() });
			timeline.tracks.len() - 1
		});
		let track = &mut timeline.tracks[i];
		let place = track.set_key(at, key.value.clone());
		track.keys[place].ease = key.ease.clone();
		pasted.push((i, track.keys[place].time));
	}
	let place = |(row, at): (usize, f32)| Some((row, timeline.tracks[row].keys.iter().position(|k| k.time == at)?));
	pasted.into_iter().filter_map(place).collect()
}

fn track_title(track: &TimelineTrack) -> String {
	let who = track.target.rsplit('/').next().filter(|n| !n.is_empty()).unwrap_or("(itself)");
	let what = if is_switch(track) { "Active" } else { track.field.rsplit('.').next().unwrap_or_default() };
	format!("{who}: {}", title_case(what))
}

fn choice(text: &str, id: String) -> PopupItem {
	PopupItem { text: text.to_string(), action: Some(id), ..Default::default() }
}

impl TimelineTab {
	/// Shows the timeline after a change.
	fn show(&self, tree: &mut UiTree, timeline: &Timeline, all: bool) {
		{
			let mut guard = self.editor.state.lock().unwrap();
			self.pose_with(&mut guard, timeline);
			guard.refresh_posing();
		}
		self.show_rows(tree, timeline);
		if all {
			self.show_panel(tree, timeline);
		}
		self.sync_scene(tree, all);
	}

	/// Makes the scene follow this timeline, also when another one did before.
	fn pose_with(&self, state: &mut EditorState, timeline: &Timeline) {
		if state.posing.as_ref().is_none_or(|p| p.editor.pane != self.editor.pane) {
			state.posing = Some(Posing::new(self.editor.clone(), state.scene.key().clone()));
		}
		let time = self.time.lock().unwrap().min(timeline.duration);
		if let Some(posing) = &mut state.posing {
			posing.timeline = Arc::new(timeline.clone());
			(posing.time, posing.record) = (time, *self.record.lock().unwrap());
		}
	}

	fn sync_scene(&self, tree: &mut UiTree, inspector: bool) {
		sync_gizmo_from_selection(tree, &self.editor.state);
		let shown = {
			let mut guard = self.editor.state.lock().unwrap();
			let source = guard.selected_node().map(|n| n.source);
			source.is_some_and(|s| guard.posing_here().is_some_and(|p| p.changes(&s)))
		};
		if inspector && shown {
			rebuild_inspector(tree, &self.editor.state, &self.editor.tasks);
		}
	}

	fn show_time(&self, tree: &mut UiTree, time: f32) {
		*self.time.lock().unwrap() = time;
		let mine = {
			let mut guard = self.editor.state.lock().unwrap();
			let mine = guard.posing.as_ref().is_some_and(|p| p.editor.pane == self.editor.pane);
			if let Some(posing) = guard.posing.as_mut().filter(|_| mine) {
				posing.time = time;
				guard.show_pose();
			}
			mine
		};
		if !mine {
			return self.show(tree, &self.editor.get(), false);
		}
		let mut playing = false;
		if let Some(view) = tree.get_widget_mut::<TimelineView>(self.view) {
			playing = view.playing;
			if playing && !view.looping && time >= view.duration {
				view.set_playing(false);
				playing = false;
				self.show_bar(tree);
			}
		}
		self.sync_scene(tree, !playing);
	}

	fn show_rows(&self, tree: &mut UiTree, timeline: &Timeline) {
		let (found, looping) = {
			let guard = self.editor.state.lock().unwrap();
			let posing = guard.posing_here();
			let found: Vec<bool> = (0..timeline.tracks.len()).map(|i| posing.is_none_or(|p| p.is_found(i))).collect();
			(found, posing.and_then(|p| p.player()).is_none_or(|p| p.settings.mode != TimelineMode::Once))
		};
		let row = |name: String, times: Vec<f32>| Row { keyframes: times.into_iter().map(|t| Keyframe::new(t, 0.0)).collect(), ..Row::new(name) };
		let mut rows: Vec<Row> = Vec::new();
		for (track, found) in timeline.tracks.iter().zip(found) {
			let title = track_title(track) + if found { "" } else { " (not found)" };
			rows.push(Row { muted: !found, ..row(title, track.keys.iter().map(|k| k.time).collect()) });
		}
		rows.push(row("Events".into(), timeline.events.iter().map(|e| e.time).collect()));
		rows.push(row("Sounds".into(), timeline.sounds.iter().map(|s| s.time).collect()));
		let mut pick = self.pick.lock().unwrap();
		pick.keys.retain(|(r, k)| rows.get(*r).is_some_and(|row| *k < row.keyframes.len()));
		pick.row = pick.row.filter(|r| *r < rows.len());
		if let Some(view) = tree.get_widget_mut::<TimelineView>(self.view) {
			(view.tracks, view.duration, view.looping) = (rows, timeline.duration, looping);
			(view.selection, view.selected_track) = (pick.keys.clone(), pick.row);
			if view.playhead > timeline.duration {
				view.set_playhead(timeline.duration);
			}
		}
		tree.needs_redraw = true;
	}

	fn show_bar(&self, tree: &mut UiTree) {
		clear_children(tree, self.bar);
		let playing = tree.get_widget::<TimelineView>(self.view).is_some_and(|v| v.playing);
		let record = *self.record.lock().unwrap();
		let names = ["To Start", if playing { "Pause" } else { "Play" }, "+ Key", "+ Track", if record { "Recording" } else { "Record" }, "Fit"];
		let this = self.clone();
		tool_buttons(tree, self.bar, &names.map(String::from), if record { Some(4) } else { playing.then_some(1) }, move |i| {
			let tab = this.clone();
			this.editor.take_commands();
			this.editor.tasks.push_tree(move |tree| match i {
				0 => tab.go_to(tree, 0.0),
				1 => tab.toggle_play(tree),
				2 => tab.add_keys(),
				3 => tab.open_track_menu(tree),
				4 => tab.toggle_record(tree),
				_ => tab.fit(tree),
			});
		});
		tree.needs_layout = true;
	}

	fn go_to(&self, tree: &mut UiTree, time: f32) {
		if let Some(view) = tree.get_widget_mut::<TimelineView>(self.view) {
			view.set_playhead(time);
		}
		tree.needs_redraw = true;
		self.show_time(tree, time);
	}

	fn toggle_play(&self, tree: &mut UiTree) {
		let mut time = 0.0;
		if let Some(view) = tree.get_widget_mut::<TimelineView>(self.view) {
			if !view.playing && view.playhead >= view.duration {
				view.set_playhead(0.0);
			}
			view.set_playing(!view.playing);
			time = view.playhead;
		}
		self.show_bar(tree);
		self.show_time(tree, time);
	}

	fn toggle_record(&self, tree: &mut UiTree) {
		let has_player = self.editor.state.lock().unwrap().posing_here().is_some();
		let on = {
			let mut record = self.record.lock().unwrap();
			*record = !*record && has_player;
			*record
		};
		if let Some(posing) = self.editor.state.lock().unwrap().posing.as_mut().filter(|p| p.editor.pane == self.editor.pane) {
			posing.record = on;
		}
		if !has_player {
			self.refuse("Recording needs an entity in the open scene that plays this timeline");
		}
		self.show_bar(tree);
	}

	fn fit(&self, tree: &mut UiTree) {
		if let Some(view) = tree.get_widget_mut::<TimelineView>(self.view) {
			view.fit = true;
		}
		tree.needs_layout = true;
		tree.needs_redraw = true;
	}

	fn refuse(&self, reason: impl Into<String>) {
		refuse(&self.editor.state, &self.editor.tasks, reason);
	}

	/// What the user did in the view.
	fn edited(&self, edit: TimelineEdit) {
		self.editor.take_commands();
		match edit {
			TimelineEdit::KeysMoved { keys, by } => {
				let mut now = Vec::new();
				self.editor.edit_all(|t| now = move_keys(t, &keys, by));
				self.pick.lock().unwrap().keys = now;
			}
			TimelineEdit::KeysRemoved(keys) => {
				self.pick.lock().unwrap().keys.clear();
				self.editor.edit_all(|t| remove_keys(t, &keys));
			}
			TimelineEdit::KeyAdded { track, time } => self.add_key(track, time),
			TimelineEdit::Selected => {
				let tab = self.clone();
				self.editor.tasks.push_tree(move |tree| {
					let Some(view) = tree.get_widget::<TimelineView>(tab.view) else { return };
					*tab.pick.lock().unwrap() = Pick { row: view.selected_track, keys: view.selection.clone() };
					tab.show_panel(tree, &tab.editor.get());
				});
			}
			TimelineEdit::Pressed(key) => {
				let tab = self.clone();
				self.editor.tasks.push_tree(move |tree| {
					let time = *tab.time.lock().unwrap();
					let end = tab.editor.with(|t| t.duration);
					match key.as_str() {
						"Space" | " " => tab.toggle_play(tree),
						"K" | "k" => tab.add_keys(),
						"Home" => tab.go_to(tree, 0.0),
						"End" => tab.go_to(tree, end),
						"ArrowLeft" => tab.go_to(tree, (time - 1.0 / FPS).max(0.0)),
						"ArrowRight" => tab.go_to(tree, (time + 1.0 / FPS).min(end)),
						_ => {}
					}
				});
			}
		}
	}

	fn command(&self, command: &str) -> bool {
		match command {
			"EditCopy" => {
				let keys = self.pick.lock().unwrap().keys.clone();
				let mut copied = self.editor.with(|t| {
					let key = |(row, i): &(usize, usize)| {
						let track = t.tracks.get(*row)?;
						Some((TimelineTrack { keys: Vec::new(), ..track.clone() }, track.keys.get(*i)?.clone()))
					};
					keys.iter().filter_map(key).collect::<Vec<_>>()
				});
				if copied.is_empty() {
					return true;
				}
				let first = copied.iter().map(|(_, k)| k.time).fold(f32::MAX, f32::min);
				copied.iter_mut().for_each(|(_, k)| k.time -= first);
				*CLIPBOARD.lock().unwrap() = copied;
			}
			"EditPaste" => {
				let (copied, time) = (CLIPBOARD.lock().unwrap().clone(), *self.time.lock().unwrap());
				let mut now = Vec::new();
				self.editor.edit_all(|t| now = paste_keys(t, &copied, time));
				self.pick.lock().unwrap().keys = now;
			}
			_ => return false,
		}
		true
	}

	/// A key at the time of the playhead: in the selected row, or in every track.
	fn add_keys(&self) {
		let time = *self.time.lock().unwrap();
		if let Some(row) = self.pick.lock().unwrap().row {
			return self.add_key(row, time);
		}
		self.editor.edit_all(|t| {
			for track in &mut t.tracks {
				if let Some(value) = track.sample(time) {
					track.set_key(time, value);
				}
			}
		});
	}

	fn add_key(&self, row: usize, time: f32) {
		let mut at = 0;
		self.editor.edit_all(|t| {
			if let Some(track) = t.tracks.get_mut(row) {
				// A track is made with its first key; without keys nothing says what it held.
				let Some(value) = track.sample(time).or_else(|| default_value(track)) else { return };
				at = track.set_key(time, value);
			} else if row == t.tracks.len() {
				at = t.events.len();
				t.events.push(TimelineEvent { time, name: format!("event{}", at + 1) });
			} else {
				at = t.sounds.len();
				t.sounds.push(TimelineSound { time, path: String::new(), volume: 1.0, spatial: false });
			}
		});
		*self.pick.lock().unwrap() = Pick { row: Some(row), keys: vec![(row, at)] };
	}

	/// Asks for a component of the selected entity, then for its field.
	fn open_track_menu(&self, tree: &mut UiTree) {
		let node = {
			let mut guard = self.editor.state.lock().unwrap();
			if guard.posing_here().is_none() {
				None
			} else {
				guard.selected_node()
			}
		};
		let Some(node) = node else {
			return self.refuse("Select the entity to animate; an entity of the scene must play this timeline");
		};
		let bar = tree.bounds(self.bar);
		let place = Vec2::new(bar.x() + 200.0, bar.y() + bar.height());
		let mut items = vec![choice("Switch On and Off", ACTIVE.to_string())];
		items.extend(node.entity.components.iter().filter(|(c, _)| !key_fields(c).is_empty()).map(|(c, _)| choice(&title_case(c), c.clone())));
		let this = self.clone();
		ContextMenu::open(tree, place, items, move |component: String| {
			let (tab, source) = (this.clone(), node.source.clone());
			if component == ACTIVE {
				return tab.add_track(&source, ACTIVE, "");
			}
			let tasks = tab.editor.tasks.clone();
			tasks.push_tree(move |tree| {
				let items = key_fields(&component).iter().map(|f| choice(&title_case(&f.path.replace('.', " ")), f.path.clone())).collect();
				ContextMenu::open(tree, place, items, move |field: String| tab.add_track(&source, &component, &field));
				tree.needs_layout = true;
			});
		});
		tree.needs_layout = true;
	}

	/// Adds a track with a key of what the entity holds now.
	fn add_track(&self, source: &mochi_editor::NodeSource, component: &str, field: &str) {
		let time = *self.time.lock().unwrap();
		let found = {
			let mut guard = self.editor.state.lock().unwrap();
			guard.target_of(source).map(|target| {
				let value = match component {
					ACTIVE => Some(Value::Bool(guard.node_component(source, Inactive::NAME).is_none())),
					_ => {
						let own = guard.node_component(source, component).zip(registry().get(component));
						own.and_then(|(own, info)| info.complete(&own).ok()).and_then(|v| v.get_path(field).cloned())
					}
				};
				(target, value)
			})
		};
		let (target, value) = match found {
			Ok((target, Some(value))) => (target, value),
			Ok(_) => return self.refuse(format!("The entity has no {component}.{field}")),
			Err(e) => return self.refuse(e),
		};
		let mut track = TimelineTrack { target, component: component.into(), field: field.into(), keys: Vec::new() };
		let there = |t: &Timeline| t.tracks.iter().position(|o| (&o.target, &o.component, &o.field) == (&track.target, &track.component, &track.field));
		if let Some(row) = self.editor.with(there) {
			*self.pick.lock().unwrap() = Pick { row: Some(row), keys: Vec::new() };
			return self.editor.refresh();
		}
		let Some(value) = key_value(&track, &value, None) else { return };
		track.set_key(time, value);
		let row = self.editor.with(|t| t.tracks.len());
		*self.pick.lock().unwrap() = Pick { row: Some(row), keys: vec![(row, 0)] };
		self.editor.edit_all(|t| t.tracks.push(track));
	}

	fn show_panel(&self, tree: &mut UiTree, timeline: &Timeline) {
		clear_children(tree, self.panel);
		let pick = self.pick.lock().unwrap().clone();
		let rows = timeline.tracks.len();
		match pick.keys.as_slice() {
			[(row, i)] if *row < rows => self.key_fields(tree, timeline, *row, *i),
			[(row, i)] if *row == rows => self.event_fields(tree, timeline, *i),
			[(_, i)] => self.sound_fields(tree, timeline, *i),
			[] => {}
			keys => {
				let section = insert_section(tree, self.panel, &format!("{} Keys", keys.len()), true);
				let (editor, keys) = (self.editor.clone(), keys.to_vec());
				self.ease_field(tree, section, &KeyEase::Linear, move |ease| {
					editor.edit_all(|t| {
						for &(row, i) in &keys {
							if let Some(key) = t.tracks.get_mut(row).and_then(|t| t.keys.get_mut(i)) {
								key.ease = ease.clone();
							}
						}
					});
				});
			}
		}
		if let Some((row, track)) = pick.row.and_then(|row| Some((row, timeline.tracks.get(row)?))) {
			self.track_fields(tree, row, track);
		}
		self.timeline_fields(tree, timeline);
		tree.needs_layout = true;
	}

	fn timeline_fields(&self, tree: &mut UiTree, timeline: &Timeline) {
		let section = insert_section(tree, self.panel, "Timeline", true);
		let player = self.editor.state.lock().unwrap().posing_here().and_then(|p| p.player().cloned());
		match player {
			Some(player) => insert_label(tree, section, &format!("Played by '{}' in the open scene.", player.name)),
			None => {
				insert_label(tree, section, "No entity of the open scene plays it, so the viewport cannot show it.");
				let this = self.clone();
				small_button(tree, section, "Play It on the Selected Entity", move || this.give_player());
			}
		}
		let editor = self.editor.clone();
		spin(tree, section, "Duration (s)", f64::from(timeline.duration), (0.1, 3600.0), 0.1, 2, move |v| {
			editor.edit("duration", |t| t.duration = (v as f32).max(last_time(t)).max(0.1));
		});
		let this = self.clone();
		text_enter(tree, section, "New event: name + Enter", move |name| {
			let time = *this.time.lock().unwrap();
			this.editor.edit_all(|t| t.events.push(TimelineEvent { time, name }));
		});
		for hint in ["Double click: new key", "Right click: remove it", "Drag beside the keys: select many", "Space: play, K: key, arrows: one frame"] {
			insert_label(tree, section, hint);
		}
	}

	fn give_player(&self) {
		let rel = self.editor.rel();
		let result = {
			let mut guard = self.editor.state.lock().unwrap();
			match guard.selected_node() {
				Some(node) => {
					let old = mochi::asset::read_component::<TimelinePlayer>(&node.entity).unwrap_or_default();
					let player = TimelinePlayer { timeline: rel, ..old };
					guard.set_node_component("Play Timeline", None, &node.source, TimelinePlayer::NAME, player.to_value())
				}
				None => Err("Select an entity first".to_string()),
			}
		};
		match result {
			Ok(()) => {
				self.editor.refresh();
				let (state, tasks) = (Arc::clone(&self.editor.state), self.editor.tasks.clone());
				self.editor.tasks.push_tree(move |tree| rebuild_inspector(tree, &state, &tasks));
			}
			Err(e) => self.refuse(e),
		}
	}

	fn track_fields(&self, tree: &mut UiTree, row: usize, track: &TimelineTrack) {
		let what = if is_switch(track) { "On and Off".to_string() } else { format!("{} {}", track.component, track.field) };
		let section = insert_section(tree, self.panel, &format!("Track: {}", title_case(&what)), true);
		let editor = self.editor.clone();
		text_field(tree, section, "Entity (empty: the player itself)", &track.target, move |target| {
			editor.edit(&format!("target {row}"), |t| t.tracks[row].target = target);
		});
		let this = self.clone();
		small_button(tree, section, "Remove Track", move || {
			*this.pick.lock().unwrap() = Pick::default();
			this.editor.edit_all(|t| {
				if row < t.tracks.len() {
					t.tracks.remove(row);
				}
			});
		});
	}

	fn time_field(&self, tree: &mut UiTree, parent: ObjectID, timeline: &Timeline, at: (usize, usize), time: f32) {
		let this = self.clone();
		spin(tree, parent, "Second", f64::from(time), (0.0, f64::from(timeline.duration)), 0.05, 3, move |v| {
			let now = this.pick.lock().unwrap().keys.first().copied().unwrap_or(at);
			let mut moved = Vec::new();
			this.editor.edit("time", |t| {
				let old = match now.0.checked_sub(t.tracks.len()) {
					None => t.tracks[now.0].keys.get(now.1).map(|k| k.time),
					Some(0) => t.events.get(now.1).map(|e| e.time),
					Some(_) => t.sounds.get(now.1).map(|s| s.time),
				};
				if let Some(old) = old {
					moved = move_keys(t, &[now], v as f32 - old);
				}
			});
			if !moved.is_empty() {
				this.pick.lock().unwrap().keys = moved;
			}
		});
	}

	/// Changes the key that is selected; its place in the track moves with its time.
	fn edit_key(&self, field: &str, change: impl FnOnce(&mut TimelineKey)) {
		let Some((row, i)) = self.pick.lock().unwrap().keys.first().copied() else { return };
		self.editor.edit(field, |t| {
			if let Some(key) = t.tracks.get_mut(row).and_then(|t| t.keys.get_mut(i)) {
				change(key);
			}
		});
	}

	fn key_fields(&self, tree: &mut UiTree, timeline: &Timeline, row: usize, i: usize) {
		let track = &timeline.tracks[row];
		let Some(key) = track.keys.get(i) else { return };
		let section = insert_section(tree, self.panel, "Key", true);
		self.time_field(tree, section, timeline, (row, i), key.time);
		self.value_field(tree, section, track, key);
		if i + 1 < track.keys.len() && key.value.numbers().is_some() {
			let this = self.clone();
			self.ease_field(tree, section, &key.ease, move |ease| {
				this.edit_key("", |key| key.ease = ease);
				this.editor.refresh();
			});
			if let KeyEase::Curve(x1, y1, x2, y2) = key.ease {
				self.curve_field(tree, section, [x1, y1, x2, y2]);
			}
		}
	}

	fn value_field(&self, tree: &mut UiTree, section: ObjectID, track: &TimelineTrack, key: &TimelineKey) {
		let field = key_fields(&track.component).into_iter().find(|f| f.path == track.field);
		let title = if is_rotation(track) { "Degrees" } else { "Value" };
		let this = self.clone();
		if let TimelineValue::Bool(on) = key.value {
			let text = if is_switch(track) { "On" } else { "Value" };
			let set = move |on: bool| this.edit_key("value", |k| k.value = TimelineValue::Bool(on));
			tree.insert_child(section, Check::builder().text(text).checked(on).on_changed(set).build());
			return;
		}
		if let TimelineValue::Text(text) = &key.value {
			let set = move |text: String| this.edit_key("value", |k| k.value = TimelineValue::Text(text));
			match field {
				Some(KeyField { ty: TypeInfo::Enum(info), .. }) => {
					let names: Vec<String> = info.variants.iter().map(|v| v.name.to_string()).collect();
					let at = names.iter().position(|n| n == text).unwrap_or(0);
					let list = ComboBox::builder().title(title).items(names).selected(at).on_changed(move |_: usize, name: String| set(name));
					let id = tree.insert_child(section, list.build());
					tree.set_anchor(id, Some(Anchor::TopFill));
				}
				Some(KeyField { attrs, .. }) if attrs.asset.is_some() => {
					self.file_field(tree, section, asset_kind(attrs.asset.unwrap_or_default()), text, set);
				}
				_ => text_field(tree, section, title, text, set),
			}
			return;
		}
		let Some((now, count)) = key.value.numbers() else { return };
		let (is_color, range) = field.map_or((false, None), |f| (f.attrs.color || f.ty == TypeInfo::Color, f.attrs.range));
		let [x, y, z, w] = now;
		let value = match count {
			_ if is_color && count >= 3 => ParamValue::Color([x, y, z, if count == 3 { 1.0 } else { w }]),
			1 => ParamValue::Float(x),
			2 => ParamValue::Vec2([x, y]),
			3 => ParamValue::Vec3([x, y, z]),
			_ => ParamValue::Vec4(now),
		};
		let param = ShaderParam { name: title.to_string(), value, range: range.map(|(lo, hi)| (lo as f32, hi as f32)) };
		let current = if is_color && count == 3 { [x, y, z, 1.0] } else { now };
		param_field(tree, section, &param, current, move |v, _| this.edit_key("value", |k| k.value = TimelineValue::from_numbers(v, count)));
	}

	fn file_field(&self, tree: &mut UiTree, parent: ObjectID, kind: AssetKind, path: &str, set: impl Fn(String) + Send + Sync + 'static) {
		let project = self.editor.project_dir();
		let config = FileDropFieldConfig { label: "File", expected_kind: kind, current_path: path, project_dir: Some(&project) };
		insert_file_drop_field(tree, parent, config, set);
	}

	fn ease_field(&self, tree: &mut UiTree, section: ObjectID, ease: &KeyEase, set: impl Fn(KeyEase) + Send + Sync + 'static) {
		let mut names = vec!["Linear".to_string(), "Hold".to_string(), "Curve".to_string()];
		names.extend(Ease::ALL.iter().map(|e| e.name().to_string()).filter(|n| n != "Linear"));
		let current = match ease {
			KeyEase::Linear => "Linear",
			KeyEase::Hold => "Hold",
			KeyEase::Curve(..) => "Curve",
			KeyEase::Ease(name) => name,
		};
		let at = names.iter().position(|n| n == current).unwrap_or(0);
		let list = ComboBox::builder().title("Way to the Next Key").items(names).selected(at).on_changed(move |_: usize, name: String| {
			set(match name.as_str() {
				"Linear" => KeyEase::Linear,
				"Hold" => KeyEase::Hold,
				"Curve" => KeyEase::Curve(0.4, 0.0, 0.2, 1.0),
				_ => KeyEase::Ease(name),
			});
		});
		let id = tree.insert_child(section, list.build());
		tree.set_anchor(id, Some(Anchor::TopFill));
	}

	fn curve_field(&self, tree: &mut UiTree, section: ObjectID, [x1, y1, x2, y2]: [f32; 4]) {
		let (start, end) = (Keyframe::new(0.0, 0.0), Keyframe::new(1.0, 1.0));
		let keys = vec![
			start.with_tangents(Vec2::ZERO, Vec2::new(x1, y1)),
			end.with_tangents(Vec2::new(x2 - 1.0, y2 - 1.0), Vec2::ZERO),
		];
		let curve = CurveEditor::builder().tracks(vec![Row::new("Way").with_keyframes(keys)]).fixed_keys(true).time_range(-0.1, 1.1).value_range(-0.4, 1.4);
		let id = tree.insert_child(section, curve.build());
		tree.set_anchor(id, Some(Anchor::TopFill));
		let this = self.clone();
		let changed = move || {
			let tab = this.clone();
			this.editor.tasks.push_tree(move |tree| {
				let Some(curve) = tree.get_widget_mut::<CurveEditor>(id) else { return };
				let [start, end] = curve.tracks[0].keyframes.as_mut_slice() else { return };
				start.out_tangent.x = start.out_tangent.x.clamp(0.0, 1.0);
				end.in_tangent.x = end.in_tangent.x.clamp(-1.0, 0.0);
				let (a, b) = (start.out_tangent, end.in_tangent);
				let round = |v: f32| (v * 1000.0).round() / 1000.0;
				let ease = KeyEase::Curve(round(a.x), round(a.y), round(b.x + 1.0), round(b.y + 1.0));
				tab.edit_key("curve", |key| key.ease = ease);
			});
		};
		if let Some(curve) = tree.get_widget_mut::<CurveEditor>(id) {
			curve.on_curve_changed = Some(nimbus::core::MethodCallback::new(changed));
		}
	}

	fn event_fields(&self, tree: &mut UiTree, timeline: &Timeline, i: usize) {
		let Some(event) = timeline.events.get(i) else { return };
		let section = insert_section(tree, self.panel, "Event for Scripts", true);
		let editor = self.editor.clone();
		text_field(tree, section, "Name", &event.name, move |name| {
			editor.edit("event", |t| _ = t.events.get_mut(i).map(|e| e.name = name));
		});
		self.time_field(tree, section, timeline, (timeline.tracks.len(), i), event.time);
	}

	fn sound_fields(&self, tree: &mut UiTree, timeline: &Timeline, i: usize) {
		let Some(sound) = timeline.sounds.get(i) else { return };
		let section = insert_section(tree, self.panel, "Sound", true);
		let edit = |field: &'static str| {
			let editor = self.editor.clone();
			move |change: &dyn Fn(&mut TimelineSound)| editor.edit(field, |t| _ = t.sounds.get_mut(i).map(change))
		};
		let set = edit("");
		self.file_field(tree, section, AssetKind::Audio, &sound.path, move |path| set(&|s| s.path.clone_from(&path)));
		self.time_field(tree, section, timeline, (timeline.tracks.len() + 1, i), sound.time);
		let set = edit("volume");
		spin(tree, section, "Volume", f64::from(sound.volume), (0.0, 4.0), 0.05, 2, move |v| set(&|s| s.volume = v as f32));
		let set = edit("");
		let spatial = Check::builder().text("Heard from the entity").checked(sound.spatial);
		tree.insert_child(section, spatial.on_changed(move |on: bool| set(&|s| s.spatial = on)).build());
	}
}

/// The value of a new component for a track that has no keys.
fn default_value(track: &TimelineTrack) -> Option<TimelineValue> {
	if is_switch(track) {
		return Some(TimelineValue::Bool(true));
	}
	key_value(track, registry().get(&track.component)?.default_value().get_path(&track.field)?, None)
}


#[cfg(test)]
mod tests {
	use super::*;

	fn timeline() -> Timeline {
		let key = |time, x| TimelineKey { time, value: TimelineValue::Number(x), ease: KeyEase::Hold };
		let track = TimelineTrack { component: "Camera".into(), field: "fov_deg".into(), keys: vec![key(0.0, 1.0), key(1.0, 2.0), key(2.0, 3.0)], ..Default::default() };
		Timeline { duration: 3.0, tracks: vec![track], events: vec![TimelineEvent { time: 1.0, name: "go".into() }], sounds: Vec::new() }
	}

	fn numbers(t: &Timeline) -> Vec<(f32, f32)> {
		t.tracks[0].keys.iter().map(|k| (k.time, k.value.numbers().unwrap().0[0])).collect()
	}

	#[test]
	fn moved_keys_stay_in_order_and_selected() {
		let mut t = timeline();
		assert_eq!(move_keys(&mut t, &[(0, 0), (1, 0)], 1.5), [(0, 1), (1, 0)]);
		assert_eq!(numbers(&t), [(1.0, 2.0), (1.5, 1.0), (2.0, 3.0)]);
		assert_eq!(t.events[0].time, 2.5);
		assert_eq!(move_keys(&mut t, &[(0, 1)], 0.5), [(0, 1)]);
		assert_eq!(numbers(&t), [(1.0, 2.0), (2.0, 1.0)]);
		assert!(t.validate().is_ok());
	}

	#[test]
	fn keys_are_removed_and_pasted() {
		let mut t = timeline();
		let copied = vec![(TimelineTrack { keys: Vec::new(), ..t.tracks[0].clone() }, TimelineKey { time: 0.0, ..t.tracks[0].keys[2].clone() })];
		remove_keys(&mut t, &[(0, 1), (0, 2), (1, 0)]);
		assert_eq!((numbers(&t), t.events.len()), (vec![(0.0, 1.0)], 0));
		assert_eq!(paste_keys(&mut t, &copied, 2.5), [(0, 1)]);
		assert_eq!(paste_keys(&mut t, &copied, 9.0), []);
		assert_eq!(numbers(&t), [(0.0, 1.0), (2.5, 3.0)]);
	}
}
