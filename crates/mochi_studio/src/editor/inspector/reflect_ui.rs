// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::sync::{Arc, Mutex, OnceLock};

use mochi::ecs::{Component, ComponentInfo, ComponentRegistry, Name};
use mochi::reflect::{FieldAttrs, FieldInfo, TypeInfo, Value};
use mochi_nimbus::ColorValue;
use nimbus::core::{Anchor, ObjectID, PropertyValue, TaskQueue, UiTree};
use nimbus::ext::inspector::{Vec2Edit, Vec3Edit, Vec4Edit};
use nimbus::ui::{Button, ButtonVariant, ComboBox, Edit, FloatSpinBox, HBox, Switch};

use super::super::hierarchy::rebuild_hierarchy;
use super::super::prefabs::{Node, NodeSource};
use super::super::state::{EditorState, entity_display_name};
use super::super::viewport::{sync_gizmo_from_selection, update_header_and_status};
use super::fields::{euler_deg_to_quat, insert_label, insert_section, quat_to_euler_deg};
use super::rebuild_inspector;


mod post_effects;


/// The components scenes can hold.
pub fn registry() -> &'static ComponentRegistry {
	static REGISTRY: OnceLock<ComponentRegistry> = OnceLock::new();
	REGISTRY.get_or_init(mochi::asset::engine_components)
}

/// Whether `name` may only be on a scene's Environment entity: the marker itself or a scene setting.
pub(crate) fn is_scene_setting(name: &str) -> bool {
	name == mochi::ecs::Environment::NAME || registry().get(name).is_some_and(|i| i.is_scene_setting())
}

/// Whether `entity` or one of its children holds scene settings: such a subtree is never copied or saved as a prefab.
pub(crate) fn holds_scene_settings(entity: &mochi_files::document::EntityDocument) -> bool {
	entity.components.iter().any(|(name, _)| is_scene_setting(name)) || entity.children.iter().any(holds_scene_settings)
}


#[derive(Clone, Debug, PartialEq)]
enum Seg {
	Field(String),
	Index(usize),
}

fn path_key(path: &[Seg]) -> String {
	path
		.iter()
		.map(|s| match s {
			Seg::Field(f) => f.clone(),
			Seg::Index(i) => i.to_string(),
		})
		.collect::<Vec<_>>()
		.join(".")
}

fn value_at_mut<'a>(mut value: &'a mut Value, path: &[Seg]) -> Option<&'a mut Value> {
	for seg in path {
		value = match (value, seg) {
			(Value::Struct(fields) | Value::Variant(_, fields), Seg::Field(name)) => {
				&mut fields.iter_mut().find(|(n, _)| n == name)?.1
			}
			(Value::List(items), Seg::Index(i)) => items.get_mut(*i)?,
			_ => return None,
		};
	}
	Some(value)
}


/// What an edit has to update besides the scene data.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Refresh {
	/// Continuous edits (spin boxes, vectors): merged into one undo step.
	Value,
	/// The shape of the inspector changes (enum variant, option, list length, file).
	Inspector,
}

/// One component of one entity, as edited by its inspector section.
#[derive(Clone)]
struct Target {
	state: Arc<Mutex<EditorState>>,
	tasks: TaskQueue,
	source: NodeSource,
	component: &'static str,
}

impl Target {
	/// Runs `edit` on the full value of the component and stores the result. Value edits with the same `key` in a
	/// short window share one undo step.
	fn edit(&self, key: &str, label: &str, refresh: Refresh, edit: impl FnOnce(&mut Value)) {
		let Some(info) = registry().get(self.component) else {
			return;
		};
		{
			let mut guard = self.state.lock().unwrap();
			let Some(saved) = guard.node_component(&self.source, self.component) else {
				return;
			};
			let Ok(mut full) = info.complete(&saved) else {
				return;
			};
			edit(&mut full);
			// Normalizes the edit (clamps, variant defaults) through the type itself.
			let Ok(full) = info.complete(&full) else {
				return;
			};
			if refresh == Refresh::Value {
				guard.record_undo_merged(format!("{:?}:{}:{key}", self.source, self.component), format!("Edit {label}"));
			} else {
				guard.record_undo(format!("Edit {label}"));
			}
			guard.set_node_component(&self.source, self.component, full);
		}
		let state = Arc::clone(&self.state);
		let tasks = self.tasks.clone();
		let is_name = self.component == Name::NAME;
		let structure = !matches!(&self.source, NodeSource::Own(path) if path.len() == 1);
		self.tasks.push_tree(move |tree| {
			update_header_and_status(tree, &state, None);
			sync_gizmo_from_selection(tree, &state);
			if is_name || structure {
				rebuild_hierarchy(tree, &state);
			}
			if refresh == Refresh::Inspector {
				rebuild_inspector(tree, &state, &tasks);
			}
		});
	}

	fn set(&self, path: Vec<Seg>, label: &str, refresh: Refresh, value: Value) {
		self.edit(&path_key(&path), label, refresh, move |full| {
			if let Some(slot) = value_at_mut(full, &path) {
				*slot = value;
			}
		});
	}
}


/// The inspector section of one component: a widget per field, from the component's reflected type.
#[allow(clippy::too_many_arguments)]
pub(super) fn build_component_section(
	tree: &mut UiTree,
	parent: ObjectID,
	source: &NodeSource,
	info: &ComponentInfo,
	saved: &Value,
	overridden: bool,
	state: &Arc<Mutex<EditorState>>,
	tasks: &TaskQueue,
) -> ObjectID {
	let title = if overridden { format!("{} (overridden)", title_case(info.name())) } else { title_case(info.name()) };
	let section = insert_section(tree, parent, &title, true);
	let target = Target {
		state: Arc::clone(state),
		tasks: tasks.clone(),
		source: source.clone(),
		component: info.name(),
	};
	let full = info.complete(saved).unwrap_or_else(|_| info.default_value());
	let entities = entity_choices(state);
	let mut ui = Ui {
		tree,
		target: &target,
		entities: &entities,
	};
	if info.name() == mochi::rendering::PostProcessSettings::NAME {
		ui.post_effects(section, &full);
	} else {
		ui.value(section, None, &info.type_info(), FieldAttrs::default(), &full, Vec::new());
	}
	section
}


/// Other entities that an `Entity` field can point to: `(id, name)`.
/// Every entity of the hierarchy with an id, prefab entities included (instances give them stable ids).
fn entity_choices(state: &Arc<Mutex<EditorState>>) -> Vec<(u64, String)> {
	fn collect(nodes: &[Node], out: &mut Vec<(u64, String)>) {
		for (i, node) in nodes.iter().enumerate() {
			if let Some(id) = node.entity.id {
				out.push((id, entity_display_name(&node.entity, i)));
			}
			collect(&node.children, out);
		}
	}
	let view = state.lock().unwrap().view();
	let mut out = Vec::new();
	collect(&view, &mut out);
	out
}


struct Ui<'a> {
	tree: &'a mut UiTree,
	target: &'a Target,
	entities: &'a [(u64, String)],
}

impl Ui<'_> {
	fn value(&mut self, parent: ObjectID, label: Option<&str>, ty: &TypeInfo, attrs: FieldAttrs, value: &Value, path: Vec<Seg>) {
		let label_text = label.unwrap_or("Value").to_string();
		let target = self.target.clone();
		match (ty, value) {
			(TypeInfo::Struct(info), Value::Struct(fields)) => self.fields(parent, label, &info.fields, fields, path),
			(TypeInfo::Enum(info), _) => {
				let current = match value {
					Value::Enum(name) | Value::Variant(name, _) => name.as_str(),
					Value::None => "None",
					_ => "",
				};
				let names: Vec<&str> = info.variants.iter().map(|v| v.name).collect();
				let selected = names.iter().position(|n| *n == current).unwrap_or(0);
				let combo_path = path.clone();
				let id = self.tree.insert_child(
					parent,
					ComboBox::builder()
						.title(label_text.clone())
						.items(names.iter().map(|n| title_case(n)))
						.selected(selected)
						.on_changed(move |index: usize, _label: String| {
							let Some(name) = names.get(index) else { return };
							target.set(combo_path.clone(), &label_text, Refresh::Inspector, Value::Enum(name.to_string()));
						})
						.build(),
				);
				self.tree.set_anchor(id, Some(Anchor::TopFill));
				if let (Some(variant), Value::Variant(_, fields)) = (info.variants.iter().find(|v| v.name == current), value) {
					self.fields(parent, None, &variant.fields, fields, path);
				}
			}
			(TypeInfo::Option(inner), _) => {
				let present = !matches!(value, Value::None);
				let inner_ty = (**inner).clone();
				let switch_path = path.clone();
				self.tree.insert_child(
					parent,
					Switch::builder()
						.text(label_text.clone())
						.checked(present)
						.on_changed(move |on: bool| {
							let new = if on { default_for(&inner_ty) } else { Value::None };
							target.set(switch_path.clone(), &label_text, Refresh::Inspector, new);
						})
						.build(),
				);
				if present {
					self.value(parent, label, inner, attrs, value, path);
				}
			}
			(TypeInfo::List(item), Value::List(items)) => self.list(parent, &label_text, item, attrs, items, path),
			(TypeInfo::Bool, Value::Bool(b)) => {
				self.tree.insert_child(
					parent,
					Switch::builder()
						.text(label_text.clone())
						.checked(*b)
						.on_changed(move |on: bool| target.set(path.clone(), &label_text, Refresh::Inspector, Value::Bool(on)))
						.build(),
				);
			}
			(TypeInfo::Int { min, max }, Value::Int(i)) => {
				let (lo, hi) = attrs.range.unwrap_or((*min as f64, *max as f64));
				self.spin(parent, &label_text.clone(), *i as f64, lo, hi, attrs.step.unwrap_or(1.0), 0, move |v| {
					target.set(path.clone(), &label_text, Refresh::Value, Value::Int(v.round() as i64));
				});
			}
			(TypeInfo::Float, Value::Float(f)) => {
				let (lo, hi) = attrs.range.unwrap_or((-1.0e9, 1.0e9));
				self.spin(parent, &label_text.clone(), *f, lo, hi, attrs.step.unwrap_or(0.05), 3, move |v| {
					target.set(path.clone(), &label_text, Refresh::Value, Value::Float(v));
				});
			}
			(TypeInfo::String, Value::String(s)) => match attrs.asset {
				Some(ext) => self.file(parent, &label_text, ext, s, path),
				None => {
					let id = self.tree.insert_child(
						parent,
						Edit::builder()
							.title(label_text.clone())
							.text(s.clone())
							.on_changed(move |text: String| target.set(path.clone(), &label_text, Refresh::Value, Value::String(text)))
							.build(),
					);
					self.tree.set_anchor(id, Some(Anchor::TopFill));
				}
			},
			(TypeInfo::Vec2, Value::Vec2(v)) => {
				insert_label(self.tree, parent, &label_text);
				let mut edit = Vec2Edit::new(*v).with_step(attrs.step.unwrap_or(0.05) as f32).with_on_changed(move |args: &[PropertyValue]| {
					if let Some(v) = floats::<2>(args) {
						target.set(path.clone(), &label_text, Refresh::Value, Value::Vec2(v));
					}
				});
				(edit.min, edit.max) = range_f32(attrs);
				let id = self.tree.insert_child(parent, edit);
				self.tree.set_anchor(id, Some(Anchor::TopFill));
			}
			(TypeInfo::Vec3, Value::Vec3([r, g, b])) if attrs.color => {
				let initial = ColorValue { r: *r, g: *g, b: *b, a: 1.0, intensity: 1.0 };
				mochi_nimbus::insert_color_picker(self.tree, parent, &label_text.clone(), initial, false, false, move |c: ColorValue| {
					target.set(path.clone(), &label_text, Refresh::Value, Value::Vec3([c.r, c.g, c.b]));
				});
			}
			(TypeInfo::Vec4 | TypeInfo::Color, Value::Vec4([r, g, b, a])) if attrs.color || matches!(ty, TypeInfo::Color) => {
				let initial = ColorValue { r: *r, g: *g, b: *b, a: *a, intensity: 1.0 };
				mochi_nimbus::insert_color_picker(self.tree, parent, &label_text.clone(), initial, true, false, move |c: ColorValue| {
					target.set(path.clone(), &label_text, Refresh::Value, Value::Vec4([c.r, c.g, c.b, c.a]));
				});
			}
			(TypeInfo::Vec3, Value::Vec3(v)) => {
				insert_label(self.tree, parent, &label_text);
				let mut edit = Vec3Edit::new(*v).with_step(attrs.step.unwrap_or(0.1) as f32).with_on_changed(move |args: &[PropertyValue]| {
					if let Some(v) = floats::<3>(args) {
						target.set(path.clone(), &label_text, Refresh::Value, Value::Vec3(v));
					}
				});
				(edit.min, edit.max) = range_f32(attrs);
				let id = self.tree.insert_child(parent, edit);
				self.tree.set_anchor(id, Some(Anchor::TopFill));
			}
			(TypeInfo::Vec4, Value::Vec4(v)) => {
				insert_label(self.tree, parent, &label_text);
				let mut edit = Vec4Edit::new(*v).with_step(attrs.step.unwrap_or(0.1) as f32).with_on_changed(move |args: &[PropertyValue]| {
					if let Some(v) = floats::<4>(args) {
						target.set(path.clone(), &label_text, Refresh::Value, Value::Vec4(v));
					}
				});
				(edit.min, edit.max) = range_f32(attrs);
				let id = self.tree.insert_child(parent, edit);
				self.tree.set_anchor(id, Some(Anchor::TopFill));
			}
			(TypeInfo::Quat, Value::Vec4(q)) => {
				insert_label(self.tree, parent, &format!("{label_text} (°)"));
				let mut edit = Vec3Edit::new(quat_to_euler_deg(*q)).with_step(1.0).with_on_changed(move |args: &[PropertyValue]| {
					if let Some(euler) = floats::<3>(args) {
						target.set(path.clone(), &label_text, Refresh::Value, Value::Vec4(euler_deg_to_quat(euler)));
					}
				});
				edit.suffix = "°".to_string();
				let id = self.tree.insert_child(parent, edit);
				self.tree.set_anchor(id, Some(Anchor::TopFill));
			}
			(TypeInfo::Entity, _) => {
				let current = match value {
					Value::Entity(id) => Some(*id),
					_ => None,
				};
				let mut names = vec!["(none)".to_string()];
				names.extend(self.entities.iter().map(|(_, n)| n.clone()));
				let ids: Vec<u64> = self.entities.iter().map(|(id, _)| *id).collect();
				let selected = current.and_then(|c| ids.iter().position(|id| *id == c)).map_or(0, |i| i + 1);
				let id = self.tree.insert_child(
					parent,
					ComboBox::builder()
						.title(label_text.clone())
						.items(names)
						.selected(selected)
						.on_changed(move |index: usize, _label: String| {
							let new = index.checked_sub(1).and_then(|i| ids.get(i)).map_or(Value::None, |id| Value::Entity(*id));
							target.set(path.clone(), &label_text, Refresh::Inspector, new);
						})
						.build(),
				);
				self.tree.set_anchor(id, Some(Anchor::TopFill));
			}
			_ => insert_label(self.tree, parent, &format!("{label_text}: {}", value.kind_name())),
		}
	}

	fn fields(&mut self, parent: ObjectID, label: Option<&str>, infos: &[FieldInfo], values: &[(String, Value)], path: Vec<Seg>) {
		let parent = match label {
			Some(label) if !path.is_empty() => insert_section(self.tree, parent, label, false),
			_ => parent,
		};
		for field in infos.iter().filter(|f| !f.attrs.hidden) {
			let Some((_, v)) = values.iter().find(|(n, _)| n == field.name) else {
				continue;
			};
			let mut field_path = path.clone();
			field_path.push(Seg::Field(field.name.to_string()));
			self.value(parent, Some(&field.label()), &field.ty, field.attrs, v, field_path);
		}
	}

	fn list(&mut self, parent: ObjectID, label: &str, item: &TypeInfo, attrs: FieldAttrs, items: &[Value], path: Vec<Seg>) {
		let section = insert_section(self.tree, parent, &format!("{label} ({})", items.len()), true);
		for (index, value) in items.iter().enumerate() {
			let mut item_path = path.clone();
			item_path.push(Seg::Index(index));
			let item_label = format!("#{}", index + 1);
			self.value(section, Some(&item_label), item, attrs, value, item_path);

			let row = self.tree.insert_child(section, HBox::builder().spacing(4.0).build());
			let count = items.len();
			for (text, enabled, op) in [("Up", index > 0, ListOp::Up), ("Down", index + 1 < count, ListOp::Down), ("Remove", true, ListOp::Remove)] {
				if !enabled {
					continue;
				}
				let target = self.target.clone();
				let list_path = path.clone();
				let label = label.to_string();
				self.tree.insert_child(
					row,
					Button::builder()
						.text(text)
						.font_size(11.0)
						.variant(ButtonVariant::Outlined)
						.on_click(move || {
							target.edit(&path_key(&list_path), &label, Refresh::Inspector, |full| {
								if let Some(Value::List(items)) = value_at_mut(full, &list_path) {
									match op {
										ListOp::Up => items.swap(index, index - 1),
										ListOp::Down => items.swap(index, index + 1),
										ListOp::Remove => {
											items.remove(index);
										}
									}
								}
							});
						})
						.build(),
				);
			}
		}
		let target = self.target.clone();
		let label = label.to_string();
		let new_item = default_for(item);
		let id = self.tree.insert_child(
			section,
			Button::builder()
				.text(format!("+ Add {label}"))
				.font_size(12.0)
				.variant(ButtonVariant::Tonal)
				.on_click(move || {
					target.edit(&path_key(&path), &label, Refresh::Inspector, |full| {
						if let Some(Value::List(items)) = value_at_mut(full, &path) {
							items.push(new_item.clone());
						}
					});
				})
				.build(),
		);
		self.tree.set_anchor(id, Some(Anchor::TopFill));
	}

	#[allow(clippy::too_many_arguments)]
	fn spin(&mut self, parent: ObjectID, label: &str, value: f64, min: f64, max: f64, step: f64, decimals: usize, on_changed: impl Fn(f64) + Send + Sync + 'static) {
		let id = self.tree.insert_child(
			parent,
			FloatSpinBox::builder()
				.title(label)
				.value(value)
				.range(min, max)
				.step(step)
				.decimals(decimals)
				.on_changed(on_changed)
				.build(),
		);
		self.tree.set_anchor(id, Some(Anchor::TopFill));
	}

	fn file(&mut self, parent: ObjectID, label: &str, kind: &str, current: &str, path: Vec<Seg>) {
		let target = self.target.clone();
		let project_dir = target.state.lock().unwrap().entry.project_dir.clone();
		let label_owned = label.to_string();
		mochi_nimbus::insert_file_drop_field(
			self.tree,
			parent,
			mochi_nimbus::FileDropFieldConfig {
				label,
				expected_kind: asset_kind(kind),
				current_path: current,
				project_dir: Some(&project_dir),
			},
			move |new_path: String| {
				target.set(path.clone(), &label_owned, Refresh::Inspector, Value::String(new_path));
			},
		);
	}
}


#[derive(Clone, Copy)]
enum ListOp {
	Up,
	Down,
	Remove,
}


/// A value of type `ty` that its type accepts as "default" (structs fill missing fields themselves).
fn default_for(ty: &TypeInfo) -> Value {
	match ty {
		TypeInfo::Bool => Value::Bool(false),
		TypeInfo::Int { min, .. } => Value::Int((*min).max(0)),
		TypeInfo::Float => Value::Float(0.0),
		TypeInfo::String => Value::String(String::new()),
		TypeInfo::Vec2 => Value::Vec2([0.0; 2]),
		TypeInfo::Vec3 => Value::Vec3([0.0; 3]),
		TypeInfo::Vec4 => Value::Vec4([0.0; 4]),
		TypeInfo::Quat => Value::Vec4([0.0, 0.0, 0.0, 1.0]),
		TypeInfo::Color => Value::Vec4([1.0; 4]),
		TypeInfo::Entity | TypeInfo::Option(_) => Value::None,
		TypeInfo::Enum(info) => Value::Enum(info.variants.first().map_or("", |v| v.name).to_string()),
		TypeInfo::Struct(_) => Value::Struct(Vec::new()),
		TypeInfo::List(_) => Value::List(Vec::new()),
	}
}

fn floats<const N: usize>(args: &[PropertyValue]) -> Option<[f32; N]> {
	let mut out = [0.0; N];
	for (i, slot) in out.iter_mut().enumerate() {
		*slot = args.get(i)?.as_f32()?;
	}
	Some(out)
}

fn range_f32(attrs: FieldAttrs) -> (Option<f32>, Option<f32>) {
	attrs.range.map_or((None, None), |(lo, hi)| (Some(lo as f32), Some(hi as f32)))
}

/// The drop field kind for an asset kind named in `#[reflect(asset = "...")]`.
fn asset_kind(kind: &str) -> mochi_nimbus::AssetKind {
	use mochi_nimbus::AssetKind;
	match kind {
		"scene" => AssetKind::Scene,
		"prefab" => AssetKind::Prefab,
		"mesh" => AssetKind::Model,
		"material" => AssetKind::Material,
		"texture" => AssetKind::Texture,
		"shader" => AssetKind::Shader,
		"post" => AssetKind::PostEffect,
		"script" => AssetKind::Script,
		"audio" => AssetKind::Audio,
		_ => AssetKind::Other,
	}
}

/// `PostProcess` -> `Post Process`, `cast_shadows` -> `Cast Shadows`.
pub fn title_case(name: &str) -> String {
	let mut out = String::new();
	let mut prev_lower = false;
	for c in name.chars() {
		if c == '_' {
			out.push(' ');
			prev_lower = false;
			continue;
		}
		if c.is_uppercase() && prev_lower {
			out.push(' ');
		}
		if out.is_empty() || out.ends_with(' ') {
			out.extend(c.to_uppercase());
		} else {
			out.push(c);
		}
		prev_lower = c.is_lowercase() || c.is_ascii_digit();
	}
	out
}


#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn title_case_splits_words() {
		assert_eq!(title_case("PostProcess"), "Post Process");
		assert_eq!(title_case("cast_shadows"), "Cast Shadows");
		assert_eq!(title_case("Fog"), "Fog");
	}

	#[test]
	fn paths_reach_nested_values() {
		let mut v = Value::Struct(vec![("a".into(), Value::List(vec![Value::Struct(vec![("b".into(), Value::Int(1))])]))]);
		*value_at_mut(&mut v, &[Seg::Field("a".into()), Seg::Index(0), Seg::Field("b".into())]).unwrap() = Value::Int(2);
		assert_eq!(v.get_path("a.0.b"), Some(&Value::Int(2)));
		assert_eq!(path_key(&[Seg::Field("a".into()), Seg::Index(0)]), "a.0");
	}

	#[test]
	fn every_component_default_completes() {
		for info in registry().iter() {
			let full = info.complete(&Value::Struct(Vec::new())).or_else(|_| info.complete(&info.default_value()));
			assert!(full.is_ok(), "{}", info.name());
		}
	}
}
