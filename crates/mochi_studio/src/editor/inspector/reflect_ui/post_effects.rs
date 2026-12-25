// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::path::Path;

use mochi::reflect::{FieldAttrs, TypeInfo, Value};
use mochi::rendering::{effect_name, shaders};
use mochi_files::mpost::PostEffect;
use mochi_files::params::ShaderParam;
use nimbus::core::{Anchor, ObjectID};
use nimbus::ui::{Button, ButtonVariant, ComboBox, Flow};

use super::super::super::console::push_console_log;
use super::super::fields::{insert_label, insert_section};
use super::super::params::param_field;
use super::{Refresh, Seg, Ui, title_case, value_at_mut};


impl Ui<'_> {
	/// The `PostProcess` setting: a block per effect with widgets for the parameters its effect file declares.
	pub(super) fn post_effects(&mut self, parent: ObjectID, full: &Value) {
		let Some(Value::List(slots)) = field(full, "effects") else {
			return;
		};
		let project_dir = self.target.state.lock().unwrap().entry.project_dir.clone();
		for (index, slot) in slots.iter().enumerate() {
			let effect = match field(slot, "effect") {
				Some(Value::String(s)) => s.as_str(),
				_ => "",
			};
			let title = match effect {
				"" => "(no effect)".to_string(),
				e if e.starts_with("engine://") => format!("{} (engine)", title_case(effect_name(e))),
				e => title_case(effect_name(e)),
			};
			let section = insert_section(self.tree, parent, &title, true);
			let path = |name: &str| vec![Seg::Field("effects".into()), Seg::Index(index), Seg::Field(name.into())];
			let enabled = field(slot, "enabled").cloned().unwrap_or(Value::Bool(true));
			self.value(section, Some("Enabled"), &TypeInfo::Bool, FieldAttrs::default(), &enabled, path("enabled"));
			self.file(section, "Effect", "post", effect, path("effect"));
			self.slot_buttons(section, index, slots.len(), effect, &project_dir);
			if effect.is_empty() {
				continue;
			}
			match definition(&project_dir, effect) {
				Ok(def) => {
					for param in &def.params {
						let current = overridden(slot, &param.name).unwrap_or_else(|| param.value.to_array());
						self.effect_param(section, index, param, current);
					}
				}
				Err(e) => insert_label(self.tree, section, &format!("Cannot read the effect: {e}")),
			}
		}
		self.add_effect(parent, &project_dir);
	}

	fn slot_buttons(&mut self, parent: ObjectID, index: usize, count: usize, effect: &str, project_dir: &Path) {
		let row = self.tree.insert_child(parent, Flow::builder().spacing(4.0).build());
		let ops: [(&str, bool, SlotOp); 4] = [
			("Up", index > 0, |s, i| s.swap(i, i - 1)),
			("Down", index + 1 < count, |s, i| s.swap(i, i + 1)),
			("Reset", true, |s, i| {
				if let Some(Value::Struct(fields)) = s.get_mut(i) {
					fields.retain(|(n, _)| n != "params");
				}
			}),
			("Remove", true, |s, i| {
				s.remove(i);
			}),
		];
		for (text, shown, op) in ops {
			if !shown {
				continue;
			}
			let target = self.target.clone();
			self.tree.insert_child(
				row,
				Button::builder()
					.text(text)
					.font_size(11.0)
					.variant(ButtonVariant::Outlined)
					.on_click(move || {
						target.edit("effects", "Post Effects", Refresh::Inspector, |full| {
							if let Some(Value::List(slots)) = value_at_mut(full, &[Seg::Field("effects".into())]) {
								op(slots, index);
							}
						});
					})
					.build(),
			);
		}
		if !effect.starts_with("engine://") {
			return;
		}
		let target = self.target.clone();
		let (effect, project_dir) = (effect.to_string(), project_dir.to_path_buf());
		self.tree.insert_child(
			row,
			Button::builder()
				.text("Copy to project")
				.font_size(11.0)
				.variant(ButtonVariant::Outlined)
				.on_click(move || {
					let msg = match mochi::asset::eject(&project_dir, &effect) {
						Ok(report) => {
							let path = vec![Seg::Field("effects".into()), Seg::Index(index), Seg::Field("effect".into())];
							target.set(path, "Effect", Refresh::Inspector, Value::String(report.path.clone()));
							format!("Copied '{effect}' to '{}' ({} files)", report.path, report.written.len())
						}
						Err(e) => format!("Could not copy '{effect}': {e}"),
					};
					let state = target.state.clone();
					target.tasks.push_tree(move |tree| push_console_log(tree, &state, "ASSET", &msg));
				})
				.build(),
		);
	}

	fn effect_param(&mut self, parent: ObjectID, index: usize, param: &ShaderParam, current: [f32; 4]) {
		let target = self.target.clone();
		let name = param.name.clone();
		let set = move |value: [f32; 4], refresh: Refresh| {
			let name = name.clone();
			target.edit(&format!("effects.{index}.{name}"), &title_case(&name), refresh, move |full| {
				let path = [Seg::Field("effects".into()), Seg::Index(index)];
				let Some(Value::Struct(fields)) = value_at_mut(full, &path) else {
					return;
				};
				if !fields.iter().any(|(n, _)| n == "params") {
					fields.push(("params".into(), Value::List(Vec::new())));
				}
				let Some((_, Value::List(params))) = fields.iter_mut().find(|(n, _)| n == "params") else {
					return;
				};
				let entry = Value::Struct(vec![("name".into(), Value::String(name.clone())), ("value".into(), Value::Vec4(value))]);
				match params.iter_mut().find(|p| matches!(field(p, "name"), Some(Value::String(n)) if *n == name)) {
					Some(p) => *p = entry,
					None => params.push(entry),
				}
			});
		};
		param_field(self.tree, parent, param, current, move |value, final_value| {
			set(value, if final_value { Refresh::Inspector } else { Refresh::Value })
		});
	}

	/// A menu of the engine's effects and the project's effect files; picking one appends it to the list.
	fn add_effect(&mut self, parent: ObjectID, project_dir: &Path) {
		let mut choices: Vec<String> = shaders::engine_effects().iter().map(|(file, _)| format!("{}{file}", shaders::ENGINE_POST)).collect();
		let mut project = Vec::new();
		project_effects(project_dir, project_dir, &mut project);
		project.sort();
		choices.extend(project);
		let mut items = vec!["+ Add effect".to_string()];
		items.extend(choices.iter().map(|c| match c.strip_prefix(shaders::ENGINE_POST) {
			Some(_) => format!("{} (engine)", title_case(effect_name(c))),
			None => c.clone(),
		}));
		let target = self.target.clone();
		let id = self.tree.insert_child(
			parent,
			ComboBox::builder()
				.items(items)
				.selected(0)
				.on_changed(move |index: usize, _label: String| {
					let Some(effect) = index.checked_sub(1).and_then(|i| choices.get(i)).cloned() else {
						return;
					};
					target.edit("effects", "Post Effects", Refresh::Inspector, move |full| {
						if let Some(Value::List(slots)) = value_at_mut(full, &[Seg::Field("effects".into())]) {
							slots.push(Value::Struct(vec![("effect".into(), Value::String(effect)), ("enabled".into(), Value::Bool(true))]));
						}
					});
				})
				.build(),
		);
		self.tree.set_anchor(id, Some(Anchor::TopFill));
	}
}


/// A change to the effect list, for the slot at an index.
type SlotOp = fn(&mut Vec<Value>, usize);

fn field<'a>(value: &'a Value, name: &str) -> Option<&'a Value> {
	match value {
		Value::Struct(fields) => fields.iter().find(|(n, _)| n == name).map(|(_, v)| v),
		_ => None,
	}
}

/// The value a slot sets for parameter `name`, if any.
fn overridden(slot: &Value, name: &str) -> Option<[f32; 4]> {
	let Some(Value::List(params)) = field(slot, "params") else {
		return None;
	};
	params.iter().find(|p| matches!(field(p, "name"), Some(Value::String(n)) if n == name)).and_then(|p| match field(p, "value") {
		Some(Value::Vec4(v)) => Some(*v),
		_ => None,
	})
}

/// The effect file behind a slot: an engine effect or a project `.mpost.ron`.
fn definition(project_dir: &Path, effect: &str) -> Result<PostEffect, String> {
	match shaders::engine_effect(effect) {
		Some(text) => ron::from_str(text).map_err(|e| e.to_string()),
		None => mochi_files::import::read_post_effect(project_dir, effect).map_err(|e| e.to_string()),
	}
}

fn project_effects(root: &Path, dir: &Path, out: &mut Vec<String>) {
	let Ok(entries) = std::fs::read_dir(dir) else {
		return;
	};
	for entry in entries.flatten() {
		let path = entry.path();
		let name = entry.file_name().to_string_lossy().into_owned();
		if path.is_dir() {
			if !name.starts_with('.') && !(dir == root && name == "target") {
				project_effects(root, &path, out);
			}
		} else if name.ends_with(".mpost.ron") {
			out.push(path.strip_prefix(root).unwrap_or(&path).to_string_lossy().replace('\\', "/"));
		}
	}
}
