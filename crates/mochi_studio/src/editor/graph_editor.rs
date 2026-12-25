// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın
//! The animation graph tab: states, transitions and parameters, tried on a model at once.


use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use mochi_files::manimgraph::{
	ANY_STATE, AnimConditionDesc, AnimEventDesc, AnimGraphDesc, AnimLayerBlend, AnimLayerDesc, AnimMotionDesc, AnimParamDesc, AnimParamKind,
	AnimStateDesc, AnimTransitionDesc,
};
use mochi_nimbus::{AssetKind, FileDropFieldConfig, insert_file_drop_field};
use nimbus::core::{Anchor, ObjectID, TaskQueue, UiTree};
use nimbus::math::Color;
use nimbus::ui::{Check, ComboBox, FloatSpinBox, HBox, SplitView, Text, VBox};

use crate::preview::{ImageView, Info, Previews, Subject};
use super::asset_tab::{FileEditor, open_tab, ron_file, scroll_box};
use super::commands::refuse;
use super::inspector::fields::{insert_label, insert_section};
use super::pixel_editor::tool_buttons;
use super::sheet_editor::{small_button, text_enter, text_field};
use super::state::{EditorState, clear_children};


type Editor = FileEditor<AnimGraphDesc>;

#[derive(Clone)]
struct GraphTab {
	editor: Editor,
	previews: Previews,
	/// The model that the graph is tried on, and the layer that is shown.
	model: Arc<Mutex<String>>,
	layer: Arc<Mutex<usize>>,
	clips: Arc<Mutex<Vec<String>>>,
	view: ObjectID,
	panel: ObjectID,
	tried: ObjectID,
}

pub fn open_graph_tab(tree: &mut UiTree, state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue, path: PathBuf) {
	let text = std::fs::read_to_string(&path).map_err(|e| e.to_string());
	let graph: AnimGraphDesc = match text.and_then(|t| ron::from_str(&t).map_err(|e| e.to_string())) {
		Ok(graph) => graph,
		Err(e) => return refuse(state, tasks, format!("Cannot open {}: {e}", path.display())),
	};
	let Some(pane) = open_tab(tree, state, &path) else { return };
	let editor = Editor::new(state, tasks, pane, &path, graph, |graph| {
		graph.validate().map_err(|e| e.to_string())?;
		ron_file(graph)
	});
	let previews = state.lock().unwrap().previews.clone();
	let split = tree.insert_child(pane, SplitView::horizontal(430.0));
	tree.set_anchor(split, Some(Anchor::Fill));
	let left = tree.insert_child(split, SplitView::vertical(220.0));
	let shown = tree.insert_child(left, VBox::builder().spacing(4.0).color(Color::TRANSPARENT).build());
	let status = tree.insert_child(shown, Text::builder().text("").font_size(13.0).build());
	let view = tree.insert_child(shown, ImageView::new(0.0).orbiting(previews.turner()));
	tree.set_anchor(view, Some(Anchor::Fill));
	let tried = scroll_box(tree, left);
	let panel = scroll_box(tree, split);
	let model = model_for(&editor.project_dir(), &editor.rel());
	let tab = GraphTab {
		editor: editor.clone(),
		previews: previews.clone(),
		model: Arc::new(Mutex::new(model)),
		layer: Arc::default(),
		clips: Arc::default(),
		view,
		panel,
		tried,
	};

	let watching = tab.clone();
	let mut last = Info::default();
	previews.watch(view, move |tree, info| {
		if let Some(text) = tree.get_widget_mut::<Text>(status) {
			text.text = match &info.error {
				Some(e) => e.clone(),
				None => format!("Playing: {}", info.states.join("  +  ")),
			};
		}
		if info.clips != last.clips {
			*watching.clips.lock().unwrap() = info.clips.iter().map(|(name, _)| name.clone()).collect();
			watching.show_panel(tree);
		}
		last = info.clone();
	});
	editor.on_change(move |tree, graph, all| {
		tab.try_out(graph);
		if all {
			tab.show_panel(tree);
			tab.show_params(tree, graph);
		}
	});
	editor.refresh();
}

/// The model of the first entity that plays the graph; without one, any model with a skeleton may do.
fn model_for(project: &Path, graph: &str) -> String {
	let scenes = super::asset_browser::scan_project_assets(project, None, "");
	for file in scenes.iter().filter(|f| matches!(f.kind, AssetKind::Scene | AssetKind::Prefab)) {
		let Ok(text) = std::fs::read_to_string(project.join(file.vfs_uri.trim_start_matches("res://"))) else { continue };
		let Ok(doc) = mochi_files::document::Document::from_text(&text) else { continue };
		let mut open: Vec<_> = doc.entities.iter().collect();
		while let Some(entity) = open.pop() {
			open.extend(&entity.children);
			let plays = mochi::asset::read_component::<mochi::animation::Animator>(entity).is_some_and(|a| a.graph == graph);
			if plays
				&& let Some(mochi::rendering::MeshSource::Asset { path }) = mochi::asset::read_component::<mochi::rendering::Model>(entity).map(|m| m.mesh)
			{
				return path;
			}
		}
	}
	let model = scenes.iter().find(|f| f.kind == AssetKind::Model);
	model.map(|f| f.vfs_uri.trim_start_matches("res://").to_string()).unwrap_or_default()
}

fn free_name<'a>(stem: &str, taken: impl Iterator<Item = &'a str> + Clone) -> String {
	(1..).map(|n| format!("{stem}{n}")).find(|n| taken.clone().all(|t| t != n)).unwrap_or_default()
}

/// Gives a state another name, also where transitions go from and to it.
fn rename_state(layer: &mut AnimLayerDesc, index: usize, name: &str) {
	let Some(state) = layer.states.get_mut(index) else { return };
	let old = std::mem::replace(&mut state.name, name.to_string());
	let ends = layer.transitions.iter_mut().flat_map(|t| [&mut t.from, &mut t.to]);
	ends.chain([&mut layer.entry]).filter(|n| **n == old).for_each(|n| *n = name.to_string());
}

fn remove_state(layer: &mut AnimLayerDesc, index: usize) {
	let name = layer.states.remove(index).name;
	layer.transitions.retain(|t| t.from != name && t.to != name);
	if layer.entry == name {
		layer.entry.clear();
	}
}

const CONDITIONS: [&str; 7] = [">", "<", "=", "is not", "is on", "is off", "fires"];

fn condition_parts(c: &AnimConditionDesc) -> (usize, f32) {
	match c {
		AnimConditionDesc::Greater(_, v) => (0, *v),
		AnimConditionDesc::Less(_, v) => (1, *v),
		AnimConditionDesc::Equals(_, v) => (2, *v),
		AnimConditionDesc::NotEquals(_, v) => (3, *v),
		AnimConditionDesc::IsTrue(_) => (4, 0.0),
		AnimConditionDesc::IsFalse(_) => (5, 0.0),
		AnimConditionDesc::Trigger(_) => (6, 0.0),
	}
}

/// The condition for a parameter: `kind` is taken when the type of the parameter allows it.
fn condition(graph: &AnimGraphDesc, param: &str, kind: usize, value: f32) -> AnimConditionDesc {
	let p = param.to_string();
	match (graph.param(param).map(|p| p.kind), kind) {
		(Some(AnimParamKind::Trigger), _) => AnimConditionDesc::Trigger(p),
		(Some(AnimParamKind::Bool(_)), 5) => AnimConditionDesc::IsFalse(p),
		(Some(AnimParamKind::Bool(_)), _) => AnimConditionDesc::IsTrue(p),
		(_, 1) => AnimConditionDesc::Less(p, value),
		(_, 2) => AnimConditionDesc::Equals(p, value),
		(_, 3) => AnimConditionDesc::NotEquals(p, value),
		_ => AnimConditionDesc::Greater(p, value),
	}
}

impl GraphTab {
	fn try_out(&self, graph: &AnimGraphDesc) {
		let model = self.model.lock().unwrap().clone();
		if model.is_empty() || graph.validate().is_err() {
			return;
		}
		if let Some(draft) = self.editor.write_draft() {
			self.previews.show(self.view, Subject::Model { path: model, graph: Some(draft) }, &self.editor.project_dir());
		}
	}

	/// Changes the shown layer.
	fn edit_layer(&self, field: &str, all: bool, change: impl FnOnce(&mut AnimLayerDesc)) {
		let i = *self.layer.lock().unwrap();
		let apply = |g: &mut AnimGraphDesc| {
			if let Some(layer) = g.layers.get_mut(i) {
				change(layer);
			}
		};
		if all { self.editor.edit_all(apply) } else { self.editor.edit(field, apply) }
	}

	fn edit_state(&self, index: usize, field: &str, all: bool, change: impl FnOnce(&mut AnimStateDesc)) {
		self.edit_layer(&format!("{field} {index}"), all, |l| {
			if let Some(state) = l.states.get_mut(index) {
				change(state);
			}
		});
	}

	/// Controls that set the parameters of the playing model.
	fn show_params(&self, tree: &mut UiTree, graph: &AnimGraphDesc) {
		clear_children(tree, self.tried);
		let project = self.editor.project_dir();
		let model = self.model.lock().unwrap().clone();
		let config = FileDropFieldConfig { label: "Try It On", expected_kind: AssetKind::Model, current_path: &model, project_dir: Some(&project) };
		let this = self.clone();
		insert_file_drop_field(tree, self.tried, config, move |path| {
			*this.model.lock().unwrap() = path;
			this.editor.with(|g| this.try_out(g));
		});
		for param in &graph.parameters {
			let (previews, view, name) = (self.previews.clone(), self.view, param.name.clone());
			match param.kind {
				AnimParamKind::Trigger => small_button(tree, self.tried, &format!("Fire {name}"), {
					let name = name.clone();
					move || previews.set_param(view, &name, 1.0)
				}),
				AnimParamKind::Bool(on) => {
					let check = Check::builder().text(&name).checked(on);
					let name = name.clone();
					tree.insert_child(self.tried, check.on_changed(move |on: bool| previews.set_param(view, &name, f32::from(u8::from(on)))).build());
				}
				AnimParamKind::Float(v) => {
					let field = FloatSpinBox::builder().title(&name).value(f64::from(v)).range(-1000.0, 1000.0).step(0.1).decimals(2);
					let id = tree.insert_child(self.tried, field.on_changed(move |v: f64| previews.set_param(view, &name, v as f32)).build());
					tree.set_anchor(id, Some(Anchor::TopFill));
				}
				AnimParamKind::Int(v) => {
					let field = FloatSpinBox::builder().title(&name).value(f64::from(v)).range(-1000.0, 1000.0).step(1.0).decimals(0);
					let id = tree.insert_child(self.tried, field.on_changed(move |v: f64| previews.set_param(view, &name, v as f32)).build());
					tree.set_anchor(id, Some(Anchor::TopFill));
				}
			}
		}
		tree.needs_layout = true;
	}

	fn show_panel(&self, tree: &mut UiTree) {
		let graph = self.editor.get();
		clear_children(tree, self.panel);
		if let Err(e) = graph.validate() {
			insert_label(tree, self.panel, &format!("Not playable yet: {e}"));
		}
		self.param_fields(tree, &graph);
		let section = insert_section(tree, self.panel, "Layers", graph.layers.len() > 1);
		let mut layer = self.layer.lock().unwrap();
		*layer = (*layer).min(graph.layers.len().saturating_sub(1));
		let index = *layer;
		drop(layer);
		let names: Vec<String> = graph.layers.iter().map(|l| l.name.clone()).collect();
		let this = self.clone();
		tool_buttons(tree, section, &names, Some(index), move |i| {
			*this.layer.lock().unwrap() = i;
			this.editor.refresh();
		});
		let this = self.clone();
		tool_buttons(tree, section, &["+ Layer", "Remove Layer"].map(String::from), None, move |i| {
			let at = *this.layer.lock().unwrap();
			this.editor.edit_all(|g| {
				if i == 1 && g.layers.len() > 1 {
					g.layers.remove(at);
				} else if i == 0 {
					let name = free_name("Layer", g.layers.iter().map(|l| l.name.as_str()));
					let first = g.layers.first().and_then(|l| l.states.first()).cloned();
					g.layers.push(AnimLayerDesc {
						name,
						weight: 1.0,
						blend: AnimLayerBlend::Override,
						mask: Vec::new(),
						mask_children: true,
						entry: String::new(),
						states: first.into_iter().collect(),
						transitions: Vec::new(),
					});
				}
			});
		});
		if let Some(layer) = graph.layers.get(index) {
			self.layer_fields(tree, section, layer);
			self.state_fields(tree, &graph, layer);
			self.transition_fields(tree, &graph, layer);
		}
		self.event_fields(tree, &graph);
		tree.needs_layout = true;
		tree.needs_redraw = true;
	}

	fn param_fields(&self, tree: &mut UiTree, graph: &AnimGraphDesc) {
		let section = insert_section(tree, self.panel, "Parameters", true);
		for (i, param) in graph.parameters.iter().enumerate() {
			let (kind, value) = match param.kind {
				AnimParamKind::Float(v) => ("number", Some(v)),
				AnimParamKind::Int(v) => ("whole number", Some(v as f32)),
				AnimParamKind::Bool(_) => ("on / off", None),
				AnimParamKind::Trigger => ("trigger", None),
			};
			let line = self.row(tree, section);
			let id = tree.insert_child(line, Text::builder().text(format!("{}  ({kind})", param.name)).font_size(12.5).build());
			tree.set_anchor(id, Some(Anchor::Fill));
			if let Some(value) = value {
				let e = self.editor.clone();
				let field = FloatSpinBox::builder().title("At First").value(f64::from(value)).range(-1000.0, 1000.0).step(0.1).decimals(2);
				let field = field.on_changed(move |v: f64| {
					e.edit(&format!("param {i}"), |g| {
						g.parameters[i].kind = if matches!(g.parameters[i].kind, AnimParamKind::Int(_)) { AnimParamKind::Int(v as i32) } else { AnimParamKind::Float(v as f32) };
					});
				});
				tree.insert_child(line, field.build());
			}
			let e = self.editor.clone();
			small_button(tree, line, "x", move || {
				let used = e.with(|g| uses_param(g, &g.parameters[i].name));
				if used {
					refuse(&e.state, &e.tasks, "The graph still uses this parameter".to_string());
				} else {
					e.edit_all(|g| _ = g.parameters.remove(i));
				}
			});
		}
		let kind = Arc::new(Mutex::new(0));
		let picked = Arc::clone(&kind);
		let kinds = ComboBox::builder().title("Type of the New One").items(["Number", "Whole Number", "On / Off", "Trigger"].map(String::from).to_vec()).selected(0);
		let id = tree.insert_child(section, kinds.on_changed(move |i: usize, _: String| *picked.lock().unwrap() = i).build());
		tree.set_anchor(id, Some(Anchor::TopFill));
		let e = self.editor.clone();
		text_enter(tree, section, "New parameter: name + Enter", move |name| {
			let kinds = [AnimParamKind::Float(0.0), AnimParamKind::Int(0), AnimParamKind::Bool(false), AnimParamKind::Trigger];
			let kind = kinds[*kind.lock().unwrap()];
			e.edit_all(|g| {
				if g.param(&name).is_none() {
					g.parameters.push(AnimParamDesc { name, kind });
				}
			});
		});
	}

	fn layer_fields(&self, tree: &mut UiTree, section: ObjectID, layer: &AnimLayerDesc) {
		let this = self.clone();
		text_field(tree, section, "Name", &layer.name, move |name| this.edit_layer("layer name", false, |l| l.name = name));
		let this = self.clone();
		super::inspector::reflect_ui::spin(tree, section, "Weight", f64::from(layer.weight), (0.0, 1.0), 0.05, 2, move |v| {
			this.edit_layer("weight", false, |l| l.weight = v as f32);
		});
		let this = self.clone();
		let add = Check::builder().text("Added to the layers below").checked(layer.blend == AnimLayerBlend::Additive).on_changed(move |on: bool| {
			this.edit_layer("", false, |l| l.blend = if on { AnimLayerBlend::Additive } else { AnimLayerBlend::Override });
		});
		tree.insert_child(section, add.build());
		let this = self.clone();
		text_field(tree, section, "Only these bones: Spine, Head (empty: all)", &layer.mask.join(", "), move |text| {
			this.edit_layer("mask", false, |l| l.mask = text.split(',').map(str::trim).filter(|b| !b.is_empty()).map(String::from).collect());
		});
	}

	fn state_fields(&self, tree: &mut UiTree, graph: &AnimGraphDesc, layer: &AnimLayerDesc) {
		let section = insert_section(tree, self.panel, "States", true);
		let numbers: Vec<String> = graph
			.parameters
			.iter()
			.filter(|p| matches!(p.kind, AnimParamKind::Float(_) | AnimParamKind::Int(_)))
			.map(|p| p.name.clone())
			.collect();
		for (i, state) in layer.states.iter().enumerate() {
			let first = if layer.entry.is_empty() { i == 0 } else { layer.entry == state.name };
			let title = if first { format!("{}  (first)", state.name) } else { state.name.clone() };
			let open = insert_section(tree, section, &title, layer.states.len() < 4);
			let this = self.clone();
			text_field(tree, open, "Name", &state.name, move |name| this.edit_layer(&format!("state name {i}"), false, |l| rename_state(l, i, &name)));

			let kind = match state.motion {
				AnimMotionDesc::Clip(_) => 0,
				AnimMotionDesc::Blend1D { .. } => 1,
				AnimMotionDesc::Blend2D { .. } => 2,
			};
			let (this, params) = (self.clone(), numbers.clone());
			tool_buttons(tree, open, &["One Clip", "Blend by 1 Number", "Blend by 2 Numbers"].map(String::from), Some(kind), move |k| {
				if k > 0 && params.is_empty() {
					return refuse(&this.editor.state, &this.editor.tasks, "A blend needs a number parameter first".to_string());
				}
				let param = |i: usize| params.get(i).or(params.first()).cloned().unwrap_or_default();
				this.edit_state(i, "", true, |s| {
					let names: Vec<String> = s.motion.clip_names().into_iter().map(String::from).collect();
					s.motion = match k {
						0 => AnimMotionDesc::Clip(names.first().cloned().unwrap_or_default()),
						1 => AnimMotionDesc::Blend1D { param: param(0), clips: names.into_iter().enumerate().map(|(i, n)| (n, i as f32)).collect() },
						_ => AnimMotionDesc::Blend2D { x: param(0), y: param(1), clips: names.into_iter().enumerate().map(|(i, n)| (n, i as f32, 0.0)).collect() },
					};
				});
			});
			self.motion_fields(tree, open, i, &state.motion, &numbers);

			let row = self.row(tree, open);
			let this = self.clone();
			let speed = FloatSpinBox::builder().title("Speed").value(f64::from(state.speed)).range(-10.0, 10.0).step(0.1).decimals(2);
			let id = tree.insert_child(row, speed.on_changed(move |v: f64| this.edit_state(i, "speed", false, |s| s.speed = v as f32)).build());
			tree.set_anchor(id, Some(Anchor::Fill));
			let this = self.clone();
			let looping = Check::builder().text("Loop").checked(state.looping);
			tree.insert_child(row, looping.on_changed(move |on: bool| this.edit_state(i, "", false, |s| s.looping = on)).build());
			let this = self.clone();
			tool_buttons(tree, open, &["Start Here", "Remove State"].map(String::from), None, move |b| {
				this.edit_layer("", true, |l| match b {
					0 => l.entry = l.states[i].name.clone(),
					_ if l.states.len() > 1 => remove_state(l, i),
					_ => {}
				});
			});
		}
		let this = self.clone();
		small_button(tree, section, "+ State", move || {
			let clip = this.clips.lock().unwrap().first().cloned().unwrap_or_default();
			this.edit_layer("", true, |l| {
				let name = free_name("State", l.states.iter().map(|s| s.name.as_str()));
				l.states.push(AnimStateDesc { name, motion: AnimMotionDesc::Clip(clip), speed: 1.0, looping: true });
			});
		});
	}

	fn motion_fields(&self, tree: &mut UiTree, parent: ObjectID, state: usize, motion: &AnimMotionDesc, numbers: &[String]) {
		let params: Vec<&String> = match motion {
			AnimMotionDesc::Clip(clip) => {
				let this = self.clone();
				self.clip_field(tree, parent, clip, move |name| this.edit_state(state, "", false, |s| s.motion = AnimMotionDesc::Clip(name)));
				return;
			}
			AnimMotionDesc::Blend1D { param, .. } => vec![param],
			AnimMotionDesc::Blend2D { x, y, .. } => vec![x, y],
		};
		let row = self.row(tree, parent);
		for (axis, param) in params.iter().enumerate() {
			let this = self.clone();
			self.pick_field(tree, row, ["Across", "Up"][axis], numbers.to_vec(), param, move |name| {
				this.edit_state(state, "", false, |s| match &mut s.motion {
					AnimMotionDesc::Blend1D { param, .. } => *param = name,
					AnimMotionDesc::Blend2D { x, y, .. } => *(if axis == 0 { x } else { y }) = name,
					AnimMotionDesc::Clip(_) => {}
				});
			});
		}
		let places: Vec<(String, Vec<f32>)> = match motion {
			AnimMotionDesc::Clip(_) => Vec::new(),
			AnimMotionDesc::Blend1D { clips, .. } => clips.iter().map(|(c, x)| (c.clone(), vec![*x])).collect(),
			AnimMotionDesc::Blend2D { clips, .. } => clips.iter().map(|(c, x, y)| (c.clone(), vec![*x, *y])).collect(),
		};
		for (at, (clip, place)) in places.into_iter().enumerate() {
			let row = self.row(tree, parent);
			let this = self.clone();
			self.clip_field(tree, row, &clip, move |name| {
				this.edit_state(state, "", false, |s| match &mut s.motion {
					AnimMotionDesc::Blend1D { clips, .. } => clips[at].0 = name,
					AnimMotionDesc::Blend2D { clips, .. } => clips[at].0 = name,
					AnimMotionDesc::Clip(_) => {}
				});
			});
			for (axis, value) in place.into_iter().enumerate() {
				let this = self.clone();
				let field = FloatSpinBox::builder().title("At").value(f64::from(value)).range(-1000.0, 1000.0).step(0.1).decimals(2);
				let field = field.on_changed(move |v: f64| {
					this.edit_state(state, &format!("place {at} {axis}"), false, |s| match &mut s.motion {
						AnimMotionDesc::Blend1D { clips, .. } => clips[at].1 = v as f32,
						AnimMotionDesc::Blend2D { clips, .. } => *(if axis == 0 { &mut clips[at].1 } else { &mut clips[at].2 }) = v as f32,
						AnimMotionDesc::Clip(_) => {}
					});
				});
				tree.insert_child(row, field.build());
			}
			let this = self.clone();
			small_button(tree, row, "x", move || {
				this.edit_state(state, "", true, |s| match &mut s.motion {
					AnimMotionDesc::Blend1D { clips, .. } if clips.len() > 1 => _ = clips.remove(at),
					AnimMotionDesc::Blend2D { clips, .. } if clips.len() > 1 => _ = clips.remove(at),
					_ => {}
				});
			});
		}
		let this = self.clone();
		small_button(tree, parent, "+ Clip", move || {
			let clip = this.clips.lock().unwrap().first().cloned().unwrap_or_default();
			this.edit_state(state, "", true, |s| match &mut s.motion {
				AnimMotionDesc::Blend1D { clips, .. } => clips.push((clip, clips.last().map_or(0.0, |c| c.1 + 1.0))),
				AnimMotionDesc::Blend2D { clips, .. } => clips.push((clip, 0.0, 0.0)),
				AnimMotionDesc::Clip(_) => {}
			});
		});
	}

	fn transition_fields(&self, tree: &mut UiTree, graph: &AnimGraphDesc, layer: &AnimLayerDesc) {
		let section = insert_section(tree, self.panel, "Transitions", true);
		let states: Vec<String> = layer.states.iter().map(|s| s.name.clone()).collect();
		let any = "(any state)".to_string();
		let from: Vec<String> = std::iter::once(any.clone()).chain(states.iter().cloned()).collect();
		let params: Vec<String> = graph.parameters.iter().map(|p| p.name.clone()).collect();
		let edit = |i: usize| {
			let this = self.clone();
			move |field: &str, all: bool, change: &dyn Fn(&mut AnimTransitionDesc)| {
				this.edit_layer(&format!("{field} t{i}"), all, |l| {
					if let Some(t) = l.transitions.get_mut(i) {
						change(t);
					}
				});
			}
		};
		for (i, t) in layer.transitions.iter().enumerate() {
			let source = if t.from == ANY_STATE { &any } else { &t.from };
			let open = insert_section(tree, section, &format!("{source}  >  {}", t.to), layer.transitions.len() < 3);
			let row = self.row(tree, open);
			let (set, any_name) = (edit(i), any.clone());
			self.pick_field(tree, row, "From", from.clone(), source, move |name| {
				let name = if name == any_name { ANY_STATE.to_string() } else { name };
				set("", true, &|t| t.from.clone_from(&name));
			});
			let set = edit(i);
			self.pick_field(tree, row, "To", states.clone(), &t.to, move |name| set("", true, &|t| t.to.clone_from(&name)));

			for (c, what) in t.conditions.iter().enumerate() {
				let row = self.row(tree, open);
				let (kind, value) = condition_parts(what);
				let (set, graph_now) = (edit(i), graph.clone());
				self.pick_field(tree, row, "When", params.clone(), what.param(), move |name| {
					set("", true, &|t| t.conditions[c] = condition(&graph_now, &name, kind, value));
				});
				let allowed = match graph.param(what.param()).map(|p| p.kind) {
					Some(AnimParamKind::Trigger) => &CONDITIONS[6..],
					Some(AnimParamKind::Bool(_)) => &CONDITIONS[4..6],
					_ => &CONDITIONS[..4],
				};
				let (set, graph_now, name) = (edit(i), graph.clone(), what.param().to_string());
				self.pick_field(tree, row, "", allowed.iter().map(|s| s.to_string()).collect(), CONDITIONS[kind], move |text| {
					let kind = CONDITIONS.iter().position(|c| *c == text).unwrap_or(0);
					set("", true, &|t| t.conditions[c] = condition(&graph_now, &name, kind, value));
				});
				if kind < 4 {
					let (set, graph_now, name) = (edit(i), graph.clone(), what.param().to_string());
					let field = FloatSpinBox::builder().value(f64::from(value)).range(-1000.0, 1000.0).step(0.1).decimals(2);
					let field = field.on_changed(move |v: f64| set(&format!("c{c}"), false, &|t| t.conditions[c] = condition(&graph_now, &name, kind, v as f32)));
					tree.insert_child(row, field.build());
				}
				let set = edit(i);
				small_button(tree, row, "x", move || set("", true, &|t| _ = t.conditions.remove(c)));
			}
			if t.conditions.is_empty() && t.exit_time.is_none() {
				insert_label(tree, open, "Without a condition it waits for the end of the state.");
			}
			let row = self.row(tree, open);
			let set = edit(i);
			let fade = FloatSpinBox::builder().title("Fade (s)").value(f64::from(t.duration)).range(0.0, 10.0).step(0.05).decimals(2);
			let id = tree.insert_child(row, fade.on_changed(move |v: f64| set("fade", false, &|t| t.duration = v as f32)).build());
			tree.set_anchor(id, Some(Anchor::Fill));
			let set = edit(i);
			let exit = FloatSpinBox::builder().title("Not Before (1 = one play)").value(f64::from(t.exit_time.unwrap_or(0.0))).range(0.0, 100.0).step(0.05).decimals(2);
			let id = tree.insert_child(row, exit.on_changed(move |v: f64| set("exit", false, &|t| t.exit_time = Some(v as f32).filter(|v| *v > 0.0))).build());
			tree.set_anchor(id, Some(Anchor::Fill));
			let set = edit(i);
			let cut = Check::builder().text("Others may cut it short").checked(t.interruptible);
			tree.insert_child(open, cut.on_changed(move |on: bool| set("", false, &|t| t.interruptible = on)).build());
			let (this, graph_now, first) = (self.clone(), graph.clone(), params.first().cloned());
			tool_buttons(tree, open, &["+ Condition", "Remove Transition"].map(String::from), None, move |b| match (b, &first) {
				(0, Some(param)) => this.edit_layer("", true, |l| l.transitions[i].conditions.push(condition(&graph_now, param, 0, 0.0))),
				(0, None) => refuse(&this.editor.state, &this.editor.tasks, "A condition needs a parameter first".to_string()),
				_ => this.edit_layer("", true, |l| _ = l.transitions.remove(i)),
			});
		}
		let this = self.clone();
		small_button(tree, section, "+ Transition", move || {
			this.edit_layer("", true, |l| {
				let (from, to) = (l.states[0].name.clone(), l.states.last().map(|s| s.name.clone()).unwrap_or_default());
				l.transitions.push(AnimTransitionDesc { from, to, conditions: Vec::new(), duration: 0.2, exit_time: None, interruptible: false });
			});
		});
	}

	fn event_fields(&self, tree: &mut UiTree, graph: &AnimGraphDesc) {
		let section = insert_section(tree, self.panel, "Events for Scripts", !graph.events.is_empty());
		for (i, event) in graph.events.iter().enumerate() {
			let row = self.row(tree, section);
			let e = self.editor.clone();
			text_field(tree, row, "Name", &event.name, move |name| e.edit(&format!("event {i}"), |g| g.events[i].name = name));
			let e = self.editor.clone();
			self.clip_field(tree, row, &event.clip, move |clip| e.edit("", |g| g.events[i].clip = clip));
			let e = self.editor.clone();
			let time = FloatSpinBox::builder().title("Second").value(f64::from(event.time)).range(0.0, 1000.0).step(0.05).decimals(2);
			tree.insert_child(row, time.on_changed(move |v: f64| e.edit(&format!("event time {i}"), |g| g.events[i].time = v as f32)).build());
			let e = self.editor.clone();
			small_button(tree, row, "x", move || e.edit_all(|g| _ = g.events.remove(i)));
		}
		let this = self.clone();
		text_enter(tree, section, "New event: name + Enter", move |name| {
			let clip = this.clips.lock().unwrap().first().cloned().unwrap_or_default();
			this.editor.edit_all(|g| g.events.push(AnimEventDesc { clip, time: 0.0, name }));
		});
	}

	fn row(&self, tree: &mut UiTree, parent: ObjectID) -> ObjectID {
		let row = tree.insert_child(parent, HBox::builder().spacing(4.0).color(Color::TRANSPARENT).build());
		tree.set_anchor(row, Some(Anchor::TopFill));
		row
	}

	fn clip_field(&self, tree: &mut UiTree, parent: ObjectID, current: &str, set: impl Fn(String) + Send + Sync + 'static) {
		let clips = self.clips.lock().unwrap().clone();
		if clips.is_empty() {
			return text_field(tree, parent, "Clip", current, set);
		}
		// Graphs may name a clip by a part of its name.
		let known = clips.iter().find(|c| *c == current).or_else(|| clips.iter().find(|c| c.to_lowercase().contains(&current.to_lowercase())));
		let current = known.cloned().unwrap_or_else(|| current.to_string());
		self.pick_field(tree, parent, "Clip", clips, &current, set);
	}

	/// A list to pick from. What is not in it stays shown.
	fn pick_field(&self, tree: &mut UiTree, parent: ObjectID, title: &str, mut items: Vec<String>, current: &str, set: impl Fn(String) + Send + Sync + 'static) {
		let at = items.iter().position(|i| i == current).unwrap_or_else(|| {
			items.push(current.to_string());
			items.len() - 1
		});
		let list = ComboBox::builder().title(title).items(items).selected(at).on_changed(move |_: usize, name: String| set(name));
		let id = tree.insert_child(parent, list.build());
		let in_row = tree.get_widget::<HBox>(parent).is_some();
		tree.set_anchor(id, Some(if in_row { Anchor::Fill } else { Anchor::TopFill }));
	}
}

fn uses_param(graph: &AnimGraphDesc, name: &str) -> bool {
	graph.layers.iter().any(|l| {
		let blends = l.states.iter().any(|s| match &s.motion {
			AnimMotionDesc::Clip(_) => false,
			AnimMotionDesc::Blend1D { param, .. } => param == name,
			AnimMotionDesc::Blend2D { x, y, .. } => x == name || y == name,
		});
		blends || l.transitions.iter().flat_map(|t| &t.conditions).any(|c| c.param() == name)
	})
}


#[cfg(test)]
mod tests {
	use super::*;

	fn graph() -> AnimGraphDesc {
		AnimGraphDesc::from_ron_str(
			"AnimGraph(parameters: [(name: \"speed\", kind: Float(0.0)), (name: \"hit\", kind: Trigger)], layers: [(name: \"Base\", entry: \"A\",
				states: [(name: \"A\", motion: Clip(\"a\")), (name: \"B\", motion: Blend1D(param: \"speed\", clips: [(\"a\", 0.0)]))],
				transitions: [(from: \"A\", to: \"B\", conditions: [Trigger(\"hit\")])])])",
		)
		.unwrap()
	}

	#[test]
	fn states_are_renamed_and_removed_with_their_transitions() {
		let mut g = graph();
		rename_state(&mut g.layers[0], 0, "Idle");
		g.validate().unwrap();
		assert_eq!((g.layers[0].entry.as_str(), g.layers[0].transitions[0].from.as_str()), ("Idle", "Idle"));
		remove_state(&mut g.layers[0], 0);
		g.validate().unwrap();
		assert!(g.layers[0].transitions.is_empty());
	}

	#[test]
	fn conditions_follow_the_type_of_their_parameter() {
		let g = graph();
		assert_eq!(condition(&g, "hit", 0, 1.0), AnimConditionDesc::Trigger("hit".into()));
		assert_eq!(condition(&g, "speed", 6, 1.0), AnimConditionDesc::Greater("speed".into(), 1.0));
		assert!(uses_param(&g, "speed") && uses_param(&g, "hit") && !uses_param(&g, "x"));
	}
}
