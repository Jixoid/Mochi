// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


//! The open scene as a timeline leaves it: what the gizmo and the Inspector show, and edits that become keys.


use std::sync::Arc;

use mochi::animation::{TimelinePlayer, field_value, is_rotation};
use mochi::ecs::{Component, LocalTransform, Name, Tag};
use mochi::math::Transform;
use mochi::reflect::{FieldAttrs, Reflect, TypeInfo, Value};
use mochi_editor::{Node, NodeSource};
use mochi_files::mtimeline::{ACTIVE, Timeline, TimelineTrack, TimelineValue};
use mochi_server::SceneKey;

use crate::viewport_renderer::TimelinePose;
use super::asset_tab::FileEditor;
use super::inspector::fields::quat_to_euler_deg;
use super::inspector::reflect_ui::registry;
use super::state::EditorState;


/// The timeline that the viewport shows the scene with.
pub struct Posing {
	pub editor: FileEditor<Timeline>,
	pub timeline: Arc<Timeline>,
	pub time: f32,
	/// Edits of the scene become keys.
	pub record: bool,
	scene: SceneKey,
	player: Option<Player>,
	/// Where the entity of each track is.
	targets: Vec<Option<(Vec<usize>, NodeSource)>>,
}

#[derive(Clone)]
pub struct Player {
	pub path: Vec<usize>,
	pub name: String,
	pub settings: TimelinePlayer,
	id: u64,
}

/// A field that keys can change.
pub struct KeyField {
	pub path: String,
	pub ty: TypeInfo,
	pub attrs: FieldAttrs,
}

/// The fields of a component that keys can change, those inside of its structs too.
pub fn key_fields(component: &str) -> Vec<KeyField> {
	fn collect(ty: &TypeInfo, path: String, attrs: FieldAttrs, out: &mut Vec<KeyField>) {
		match ty {
			TypeInfo::Struct(info) => {
				for field in info.fields.iter().filter(|f| !f.attrs.hidden) {
					let path = if path.is_empty() { field.name.to_string() } else { format!("{path}.{}", field.name) };
					collect(&field.ty, path, field.attrs, out);
				}
			}
			TypeInfo::Enum(info) if info.variants.iter().any(|v| !v.fields.is_empty()) => {}
			TypeInfo::Entity | TypeInfo::List(_) | TypeInfo::Option(_) => {}
			_ if path.is_empty() => {}
			_ => out.push(KeyField { path, ty: ty.clone(), attrs }),
		}
	}
	let mut out = Vec::new();
	if ![Name::NAME, Tag::NAME, TimelinePlayer::NAME].contains(&component)
		&& let Some(info) = registry().get(component)
	{
		collect(&info.type_info(), String::new(), FieldAttrs::default(), &mut out);
	}
	out
}

/// What a key of the track holds for `value`. `near` is the value before, so that turns do not jump by 360 degrees.
pub fn key_value(track: &TimelineTrack, value: &Value, near: Option<&TimelineValue>) -> Option<TimelineValue> {
	Some(match value {
		Value::Vec4(q) if is_rotation(track) => {
			let near = match near {
				Some(TimelineValue::Vec3(x, y, z)) => [*x, *y, *z],
				_ => [0.0; 3],
			};
			let [x, y, z] = near_turn(quat_to_euler_deg(*q), near);
			TimelineValue::Vec3(x, y, z)
		}
		Value::Bool(b) => TimelineValue::Bool(*b),
		Value::Int(i) => TimelineValue::Number(*i as f32),
		Value::Float(x) => TimelineValue::Number(*x as f32),
		Value::Vec2([x, y]) => TimelineValue::Vec2(*x, *y),
		Value::Vec3([x, y, z]) => TimelineValue::Vec3(*x, *y, *z),
		Value::Vec4([x, y, z, w]) => TimelineValue::Vec4(*x, *y, *z, *w),
		Value::String(s) | Value::Enum(s) => TimelineValue::Text(s.clone()),
		_ => return None,
	})
}

/// The angles of the same turn that are closest to `near`.
fn near_turn([x, y, z]: [f32; 3], near: [f32; 3]) -> [f32; 3] {
	let close = |turn: [f32; 3]| -> [f32; 3] { std::array::from_fn(|i| turn[i] + ((near[i] - turn[i]) / 360.0).round() * 360.0) };
	let far = |turn: &[f32; 3]| -> f32 { (0..3).map(|i| (turn[i] - near[i]).abs()).sum() };
	let (a, b) = (close([x, y, z]), close([x + 180.0, 180.0 - y, z + 180.0]));
	let best = if far(&b) + 1e-2 < far(&a) { b } else { a };
	best.map(|deg| (deg * 1000.0).round() / 1000.0)
}

/// Equal but for the rounding of a way through other transforms.
fn same(a: &Value, b: &Value) -> bool {
	let close = |a: &[f32], b: &[f32]| a.iter().zip(b).all(|(a, b)| (a - b).abs() <= 1e-4 * (1.0 + a.abs()));
	match (a, b) {
		(Value::Float(a), Value::Float(b)) => close(&[*a as f32], &[*b as f32]),
		(Value::Vec2(a), Value::Vec2(b)) => close(a, b),
		(Value::Vec3(a), Value::Vec3(b)) => close(a, b),
		(Value::Vec4(a), Value::Vec4(b)) => close(a, b),
		_ => a == b,
	}
}

fn slot<'a>(mut value: &'a mut Value, path: &str) -> Option<&'a mut Value> {
	for part in path.split('.') {
		value = match value {
			Value::Struct(fields) => &mut fields.iter_mut().find(|(n, _)| n == part)?.1,
			_ => return None,
		};
	}
	Some(value)
}

fn node_name(node: &Node) -> &str {
	node.entity.name().unwrap_or_default()
}

fn node_at<'a>(roots: &'a [Node], path: &[usize]) -> Option<&'a Node> {
	let (first, rest) = path.split_first()?;
	roots.get(*first)?.at(rest)
}

/// Where the entity is that `target` names, like `timeline_target` finds it in a world.
fn find_target(roots: &[Node], player: &[usize], target: &str) -> Option<Vec<usize>> {
	let (mut path, names) = match target.strip_prefix('/') {
		Some(names) => (Vec::new(), names),
		None => (player.to_vec(), target),
	};
	for name in names.split('/').filter(|n| !n.is_empty()) {
		let among = if path.is_empty() { roots } else { &node_at(roots, &path)?.children };
		path.push(among.iter().position(|n| node_name(n) == name)?);
	}
	(!path.is_empty()).then_some(path)
}

/// The [`TimelineTrack::target`] for the entity at `path`.
fn target_name(roots: &[Node], player: &[usize], path: &[usize]) -> Result<String, String> {
	let below = path.starts_with(player);
	let from = if below { player.len() } else { 0 };
	let names: Vec<&str> = (from..path.len()).filter_map(|i| node_at(roots, &path[..=i])).map(node_name).collect();
	let target = format!("{}{}", if below { "" } else { "/" }, names.join("/"));
	match find_target(roots, player, &target) {
		Some(found) if found == path => Ok(target),
		_ => Err(format!("A timeline finds entities by name: give '{target}' a name that no entity beside it has")),
	}
}

fn find_player(roots: &[Node], timeline: &str) -> Option<Player> {
	fn walk(node: &Node, path: Vec<usize>, timeline: &str) -> Option<Player> {
		let player = mochi::asset::read_component::<TimelinePlayer>(&node.entity).filter(|p| p.timeline == timeline);
		if let (Some(settings), Some(id)) = (player, node.entity.id) {
			return Some(Player { path, name: node_name(node).to_string(), settings, id });
		}
		node.children.iter().enumerate().find_map(|(i, c)| walk(c, [path.as_slice(), &[i]].concat(), timeline))
	}
	roots.iter().enumerate().find_map(|(i, root)| walk(root, vec![i], timeline))
}

/// Puts keys into the track of `target.component.field`, which is added if there is none. A new track also keeps what was
/// there before at its start.
pub fn put_key(timeline: &mut Timeline, target: &str, component: &str, field: &str, time: f32, old: Option<&Value>, new: &Value) {
	let is_it = |t: &TimelineTrack| t.target == target && t.component == component && t.field == field;
	let found = timeline.tracks.iter().position(is_it);
	let at = found.unwrap_or_else(|| {
		let mut track = TimelineTrack { target: target.into(), component: component.into(), field: field.into(), keys: Vec::new() };
		if time > 1e-3
			&& let Some(old) = old.and_then(|old| key_value(&track, old, None))
		{
			track.set_key(0.0, old);
		}
		timeline.tracks.push(track);
		timeline.tracks.len() - 1
	});
	let track = &mut timeline.tracks[at];
	if let Some(value) = key_value(track, new, track.sample(time).as_ref()) {
		track.set_key(time, value);
	}
}

impl Posing {
	pub fn new(editor: FileEditor<Timeline>, scene: SceneKey) -> Self {
		let timeline = Arc::new(editor.get());
		Self { editor, timeline, time: 0.0, record: false, scene, player: None, targets: Vec::new() }
	}

	pub fn player(&self) -> Option<&Player> {
		self.player.as_ref()
	}

	/// Whether the scene has an entity for the track.
	pub fn is_found(&self, track: usize) -> bool {
		self.targets.get(track).is_some_and(Option::is_some)
	}

	pub fn changes(&self, source: &NodeSource) -> bool {
		self.targets.iter().flatten().any(|(_, s)| s == source)
	}

	fn tracks_of(&self, component: &str, is_it: impl Fn(&(Vec<usize>, NodeSource)) -> bool) -> impl Iterator<Item = &TimelineTrack> {
		let component = component.to_string();
		let tracks = self.timeline.tracks.iter().zip(&self.targets);
		tracks.filter(move |(t, at)| t.component == component && at.as_ref().is_some_and(&is_it)).map(|(t, _)| t)
	}

	fn pose<'a>(&self, tracks: impl Iterator<Item = &'a TimelineTrack>, value: &mut Value) {
		for track in tracks {
			if let (Some(at), Some(slot)) = (track.sample(self.time), slot(value, &track.field))
				&& let Some(new) = field_value(track, &at, slot)
			{
				*slot = new;
			}
		}
	}

	/// The placement of the entity at a hierarchy position, which is `own` in the scene.
	pub fn transform(&self, path: &[usize], own: Transform<f32>) -> Transform<f32> {
		let mut tracks = self.tracks_of(LocalTransform::NAME, |(p, _)| p == path).peekable();
		if tracks.peek().is_none() {
			return own;
		}
		let mut value = LocalTransform(own).to_value();
		self.pose(tracks, &mut value);
		LocalTransform::from_value(&value).map_or(own, |t| t.0)
	}
}

impl EditorState {
	/// The timeline that changes what is shown of the open scene.
	pub fn posing_here(&self) -> Option<&Posing> {
		self.posing.as_ref().filter(|p| !self.is_playing && p.player.is_some() && p.scene == *self.scene.key())
	}

	/// A component of the scene, as the timeline leaves it.
	pub fn shown_value(&self, source: &NodeSource, component: &str, mut full: Value) -> Value {
		if let Some(posing) = self.posing_here() {
			posing.pose(posing.tracks_of(component, |(_, s)| s == source), &mut full);
		}
		full
	}

	/// Finds the entities of the timeline again, and shows it.
	pub fn refresh_posing(&mut self) {
		let Some(file) = self.posing.as_ref().map(|p| p.editor.path.clone()) else { return };
		let (rel, scene) = (self.path_of(&file), self.scene.key().clone());
		let roots = self.scene.doc_mut().view();
		let Some(posing) = &mut self.posing else { return };
		posing.player = find_player(&roots, &rel);
		posing.scene = scene;
		let player = posing.player.as_ref().map(|p| p.path.clone());
		let find = |t: &TimelineTrack| {
			let path = find_target(&roots, player.as_ref()?, &t.target)?;
			let source = node_at(&roots, &path)?.source.clone();
			Some((path, source))
		};
		posing.targets = posing.timeline.tracks.iter().map(find).collect();
		self.show_pose();
	}

	/// Shows the scene at the time of the timeline.
	pub fn show_pose(&self) {
		let pose = self.posing.as_ref().and_then(|p| {
			let player = p.player.as_ref()?.id;
			Some(TimelinePose { player, timeline: Arc::clone(&p.timeline), time: p.time })
		});
		self.vp_ctrl.pose_timeline(pose);
	}

	/// The name that the timeline finds an entity by.
	pub fn target_of(&mut self, source: &NodeSource) -> Result<String, String> {
		fn find(nodes: &[Node], source: &NodeSource) -> Option<Vec<usize>> {
			nodes.iter().enumerate().find_map(|(i, node)| match node.source == *source {
				true => Some(vec![i]),
				false => find(&node.children, source).map(|below| [vec![i], below].concat()),
			})
		}
		let roots = self.scene.doc_mut().view();
		let player = self.posing_here().and_then(|p| p.player.as_ref()).ok_or("No entity of this scene plays the timeline")?;
		let path = find(&roots, source).ok_or("The entity is gone")?;
		target_name(&roots, &player.path, &path)
	}

	/// Turns the changes in `full` into keys while the timeline records. Returns what is left for the scene to keep.
	pub fn take_keys(&mut self, source: &NodeSource, component: &str, full: Value) -> Result<Option<Value>, String> {
		let Some(posing) = self.posing_here() else { return Ok(Some(full)) };
		let record = posing.record;
		if !record && !posing.changes(source) {
			return Ok(Some(full));
		}
		let own = self.node_component(source, component).zip(registry().get(component)).and_then(|(own, info)| info.complete(&own).ok());
		let Some(own) = own else { return Ok(Some(full)) };
		let shown = self.shown_value(source, component, own.clone());
		let mut rest = full.clone();
		let mut keys = Vec::new();
		for KeyField { path, .. } in key_fields(component) {
			let (Some(new), Some(old), Some(kept)) = (full.get_path(&path), shown.get_path(&path), own.get_path(&path)) else { continue };
			if !same(new, old) {
				if record {
					keys.push((path.clone(), old.clone(), new.clone()));
				} else if self.posing_here().is_some_and(|p| p.tracks_of(component, |(_, s)| s == source).any(|t| t.field == path)) {
					return Err(format!("{component}.{path} is moved by the timeline: turn on Record to change its keys"));
				} else {
					continue;
				}
			}
			if let Some(slot) = slot(&mut rest, &path) {
				*slot = kept.clone();
			}
		}
		if !keys.is_empty() {
			let target = self.target_of(source)?;
			let Some(posing) = &mut self.posing else { return Ok(None) };
			let (time, component) = (posing.time, component.to_string());
			let put = move |timeline: &mut Timeline| {
				for (path, old, new) in &keys {
					put_key(timeline, &target, &component, path, time, Some(old), new);
				}
			};
			let count = posing.timeline.tracks.len();
			put(Arc::make_mut(&mut posing.timeline));
			let (editor, name, added) = (posing.editor.clone(), format!("record {source:?}"), posing.timeline.tracks.len() != count);
			// The tab locks the state, which is locked here.
			posing.editor.tasks.push_tree(move |_| editor.edit(&name, put));
			if added { self.refresh_posing() } else { self.show_pose() }
		}
		Ok((rest != own).then_some(rest))
	}
}

/// Whether the track switches its entity on and off.
pub fn is_switch(track: &TimelineTrack) -> bool {
	track.component == ACTIVE
}


#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn turns_go_on_from_the_key_before() {
		assert_eq!(near_turn([-170.0, 0.0, 0.0], [170.0, 0.0, 0.0]), [190.0, 0.0, 0.0]);
		assert_eq!(near_turn([180.0, 80.0, 180.0], [0.0, 90.0, 0.0]), [0.0, 100.0, 0.0]);
	}

	#[test]
	fn a_new_track_starts_with_what_was_there() {
		let mut timeline = Timeline::default();
		let at = |x: f32| Value::Vec3([x, 0.0, 0.0]);
		put_key(&mut timeline, "Door", "Transform", "translation", 1.0, Some(&at(1.0)), &at(5.0));
		put_key(&mut timeline, "Door", "Transform", "translation", 1.0, Some(&at(5.0)), &at(6.0));
		let keys: Vec<_> = timeline.tracks[0].keys.iter().map(|k| (k.time, k.value.clone())).collect();
		assert_eq!(keys, [(0.0, TimelineValue::Vec3(1.0, 0.0, 0.0)), (1.0, TimelineValue::Vec3(6.0, 0.0, 0.0))]);
		assert!(timeline.validate().is_ok());
	}

	#[test]
	fn transforms_and_lights_have_fields_for_keys() {
		let fields = |c| key_fields(c).into_iter().map(|f| f.path).collect::<Vec<_>>();
		assert_eq!(fields(LocalTransform::NAME), ["translation", "rotation", "scale"]);
		assert!(fields("PointLight").iter().any(|f| f == "color"));
		assert!(fields(Name::NAME).is_empty());
	}
}
