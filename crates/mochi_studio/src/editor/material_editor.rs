// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın
//! The material tab: the material on a shape, beside its fields.


use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use mochi_files::mmaterial::{AlphaMode, Material};
use mochi_files::params::{ParamValue, ShaderParam};
use mochi_nimbus::{AssetKind, ColorValue, FileDropFieldConfig, insert_color_picker, insert_file_drop_field};
use nimbus::core::{Anchor, ObjectID, TaskQueue, UiTree};
use nimbus::math::Color;
use nimbus::ui::{Button, ButtonVariant, Choice, ComboBox, HBox, SplitView, Switch, VBox};

use crate::preview::{ImageView, Light, Motion, Previews, Shape, Subject};
use super::asset_tab::{FileEditor, open_tab, ron_file, scroll_box};
use super::commands::refuse;
use super::inspector::fields::insert_section;
use super::inspector::params::param_field;
use super::inspector::reflect_ui::spin;
use super::prompt::{Prompt, open_prompt};
use super::state::{EditorState, clear_children};


type Editor = FileEditor<Material>;

pub fn open_material_editor_tab(tree: &mut UiTree, state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue, path: PathBuf) {
	let read = std::fs::read_to_string(&path).map_err(|e| e.to_string());
	let material: Material = match read.and_then(|text| ron::from_str(&text).map_err(|e| e.to_string())) {
		Ok(material) => material,
		Err(e) => return refuse(state, tasks, format!("Cannot open {}: {e}", path.display())),
	};
	let Some(pane) = open_tab(tree, state, &path) else { return };
	let editor = Editor::new(state, tasks, pane, &path, material, ron_file);
	let previews = state.lock().unwrap().previews.clone();

	let split = tree.insert_child(pane, SplitView::horizontal(360.0));
	tree.set_anchor(split, Some(Anchor::Fill));
	let left = tree.insert_child(split, VBox::builder().spacing(6.0).color(Color::TRANSPARENT).build());
	let bar = tree.insert_child(left, HBox::builder().spacing(8.0).color(Color::TRANSPARENT).build());
	tree.set_anchor(bar, Some(Anchor::TopFill));
	let view = tree.insert_child(left, ImageView::new(0.0).orbiting(&previews));
	tree.set_anchor(view, Some(Anchor::Fill));

	let shape = Arc::new(Mutex::new(Shape::default()));
	{
		let (editor, shape) = (editor.clone(), Arc::clone(&shape));
		let shapes = Choice::builder().tabs(["Sphere", "Cube", "Cylinder", "Plane"]).on_changed(move |i: i32, _: String| {
			*shape.lock().unwrap() = [Shape::Sphere, Shape::Cube, Shape::Cylinder, Shape::Plane][i.clamp(0, 3) as usize];
			editor.refresh();
		});
		tree.insert_child(bar, shapes.build());
		insert_play_button(tree, bar, view, &previews, tasks);
		let previews = previews.clone();
		let lights = Choice::builder().tabs(["Studio", "Daylight"]).on_changed(move |i: i32, _: String| {
			previews.set_light(view, if i == 0 { Light::Studio } else { Light::Daylight });
		});
		tree.insert_child(bar, lights.build());
	}

	let fields = scroll_box(tree, split);
	let project = editor.project_dir();
	let e = editor.clone();
	editor.on_change(move |tree, material, all| {
		if let Some(path) = e.write_draft() {
			previews.show(view, Subject::Material { path, shape: *shape.lock().unwrap() }, &project);
		}
		if all {
			clear_children(tree, fields);
			build_fields(tree, fields, &e, material);
			tree.needs_layout = true;
		}
	});
	editor.refresh();
}

/// Lets the time of the shaders go on; it stands still at first, as most materials do not move.
fn insert_play_button(tree: &mut UiTree, bar: ObjectID, view: ObjectID, previews: &Previews, tasks: &TaskQueue) {
	let (previews, tasks, motion) = (previews.clone(), tasks.clone(), Mutex::new(Motion::default()));
	let button = Arc::new(Mutex::new(None));
	let own = Arc::clone(&button);
	let toggle = move || {
		let playing = {
			let mut motion = motion.lock().unwrap();
			motion.shaders = !motion.shaders;
			previews.set_motion(view, motion.clone());
			motion.shaders
		};
		let Some(id) = *own.lock().unwrap() else { return };
		tasks.push_tree(move |tree| {
			if let Some(button) = tree.get_widget_mut::<Button>(id) {
				button.label = if playing { "Pause" } else { "Play" }.to_string();
			}
			tree.needs_layout = true;
		});
	};
	let id = tree.insert_child(bar, Button::builder().text("Play").variant(ButtonVariant::Outlined).on_click(toggle).build());
	*button.lock().unwrap() = Some(id);
}

fn build_fields(tree: &mut UiTree, parent: ObjectID, editor: &Editor, m: &Material) {
	let section = insert_section(tree, parent, "Surface", true);
	let e = editor.clone();
	insert_color_picker(tree, section, "Base Color", ColorValue::from_rgba(m.base_color), true, false, move |c| {
		e.edit("base", |m| m.base_color = c.to_rgba());
	});
	let e = editor.clone();
	insert_color_picker(tree, section, "Emissive (HDR)", ColorValue::from_rgb(m.emissive), false, true, move |c| {
		e.edit("emissive", |m| m.emissive = c.to_rgb_hdr());
	});
	let e = editor.clone();
	spin(tree, section, "Roughness", f64::from(m.roughness), (0.0, 1.0), 0.02, 2, move |v| e.edit("roughness", |m| m.roughness = v as f32));
	let e = editor.clone();
	spin(tree, section, "Metallic", f64::from(m.metallic), (0.0, 1.0), 0.02, 2, move |v| e.edit("metallic", |m| m.metallic = v as f32));

	let section = insert_section(tree, parent, "Textures", true);
	let project = editor.project_dir();
	type Slot = fn(&mut Material) -> &mut Option<String>;
	let slots: [(&str, Slot); 4] = [
		("Albedo", |m| &mut m.base_color_texture),
		("Normal", |m| &mut m.normal_texture),
		("Occlusion / Roughness / Metallic", |m| &mut m.orm_texture),
		("Emissive", |m| &mut m.emissive_texture),
	];
	for (label, slot) in slots {
		let current = slot(&mut m.clone()).clone().unwrap_or_default();
		let config = FileDropFieldConfig { label, expected_kind: AssetKind::Texture, current_path: &current, project_dir: Some(&project) };
		let e = editor.clone();
		insert_file_drop_field(tree, section, config, move |path| {
			e.edit("", |m| *slot(m) = Some(path).filter(|p| !p.is_empty()));
		});
	}

	let section = insert_section(tree, parent, "Transparency", true);
	const MODES: [(AlphaMode, &str); 3] = [(AlphaMode::Opaque, "Opaque"), (AlphaMode::Mask, "Mask"), (AlphaMode::Blend, "Blend")];
	let e = editor.clone();
	let modes = ComboBox::builder()
		.title("Alpha Mode")
		.items(MODES.iter().map(|(_, name)| name.to_string()).collect::<Vec<_>>())
		.selected(MODES.iter().position(|(mode, _)| *mode == m.alpha_mode).unwrap_or(0))
		.on_changed(move |i: usize, _: String| e.edit("", |m| m.alpha_mode = MODES[i.min(2)].0))
		.build();
	let modes = tree.insert_child(section, modes);
	tree.set_anchor(modes, Some(Anchor::TopFill));
	let e = editor.clone();
	spin(tree, section, "Alpha Cutoff (Mask)", f64::from(m.alpha_cutoff), (0.0, 1.0), 0.02, 2, move |v| {
		e.edit("cutoff", |m| m.alpha_cutoff = v as f32);
	});
	let e = editor.clone();
	let sides = Switch::builder().text("Double Sided").checked(m.double_sided);
	tree.insert_child(section, sides.on_changed(move |on: bool| e.edit("", |m| m.double_sided = on)).build());

	let section = insert_section(tree, parent, "Shader", true);
	let shader = m.shader.clone().unwrap_or_default();
	let config = FileDropFieldConfig { label: "Surface Shader", expected_kind: AssetKind::Shader, current_path: &shader, project_dir: Some(&project) };
	let e = editor.clone();
	insert_file_drop_field(tree, section, config, move |path| {
		e.edit_all(|m| m.shader = Some(path).filter(|p| !p.is_empty()));
	});
	for param in &m.params {
		let (e, name) = (editor.clone(), param.name.clone());
		param_field(tree, section, param, param.value.to_array(), move |value, done| {
			e.edit(if done { "" } else { &name }, |m| {
				if let Some(param) = m.params.iter_mut().find(|p| p.name == name) {
					param.value = param.value.with_array(value);
				}
			});
		});
		let (e, name) = (editor.clone(), param.name.clone());
		let remove = Button::builder().text(format!("Remove {name}")).font_size(11.0).variant(ButtonVariant::Outlined);
		tree.insert_child(section, remove.on_click(move || e.edit_all(|m| m.params.retain(|p| p.name != name))).build());
	}
	let e = editor.clone();
	let add = Button::builder().text("+ Parameter").variant(ButtonVariant::Outlined).on_click(move || {
		let e = e.clone();
		e.tasks.clone().push_tree(move |tree| {
			let prompt = Prompt {
				title: "Add a Parameter".to_string(),
				message: "Name and type, as the shader reads it: float, int, bool, vec2, vec3, vec4 or color.".to_string(),
				input: Some("strength float".to_string()),
				ok: "Add",
			};
			let tasks = e.tasks.clone();
			open_prompt(tree, &tasks, prompt, move |text| match parse_param(&text) {
				Some(param) => e.edit_all(|m| {
					m.params.retain(|p| p.name != param.name);
					m.params.push(param);
				}),
				None => refuse(&e.state, &e.tasks, format!("'{text}' is not a name and a type")),
			});
		});
	});
	tree.insert_child(section, add.build());
	let e = editor.clone();
	spin(tree, section, "Bounds Padding", f64::from(m.bounds_padding), (0.0, 1000.0), 0.1, 2, move |v| {
		e.edit("padding", |m| m.bounds_padding = v as f32);
	});
}

fn parse_param(text: &str) -> Option<ShaderParam> {
	let (name, kind) = text.trim().split_once(char::is_whitespace)?;
	let value = match kind.trim() {
		"float" => ParamValue::Float(0.0),
		"int" => ParamValue::Int(0),
		"bool" => ParamValue::Bool(false),
		"vec2" => ParamValue::Vec2([0.0; 2]),
		"vec3" => ParamValue::Vec3([0.0; 3]),
		"vec4" => ParamValue::Vec4([0.0; 4]),
		"color" => ParamValue::Color([1.0; 4]),
		_ => return None,
	};
	Some(ShaderParam { name: name.to_string(), value, range: None })
}



#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn a_material_is_read_back_as_written() {
		let material = Material { roughness: 0.25, metallic: 0.9, base_color: [1.0, 0.8, 0.3, 1.0], ..Default::default() };
		assert_eq!(ron::de::from_bytes::<Material>(&ron_file(&material).unwrap()).unwrap(), material);
	}
}
