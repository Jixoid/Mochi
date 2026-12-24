// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use mochi_files::import::{self, TextureCompression};
use mochi_files::mmaterial::{AlphaMode, Material};
use mochi_nimbus::{AssetKind, ColorValue, FileDropFieldConfig, insert_color_picker, insert_file_drop_field};
use nimbus::core::{Anchor, ObjectID, TaskQueue, UiTree};
use nimbus::ext::dock::{DockArea, DockPane, DockZone};
use nimbus::math::Color;
use nimbus::ui::{Button, ButtonVariant, ComboBox, Edit, FloatSpinBox, HBox, Switch, Text, Toast, ToastKind, VBox};

use super::console::push_console_log;
use super::inspector::params::param_field;
use super::state::{EditorState, OpenMaterialTab};
use super::viewport::update_header_and_status;


#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum PreviewPrimitive {
	Sphere,
	Cube,
	Cylinder,
	AssetModel,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum PreviewLighting {
	Studio,
	Daylight,
}

#[derive(Clone, Debug)]
pub struct MaterialEditorState {
	pub asset_path: PathBuf,
	pub project_dir: PathBuf,
	pub material: Material,
	pub preview_primitive: PreviewPrimitive,
	pub preview_lighting: PreviewLighting,
	pub dirty: bool,
}

impl MaterialEditorState {
	pub fn load(project_dir: impl AsRef<Path>, path: impl AsRef<Path>) -> Result<Self, String> {
		let path = path.as_ref().to_path_buf();
		let src = fs::read_to_string(&path).map_err(|e| format!("Read error: {e}"))?;
		let material: Material = ron::from_str(&src).map_err(|e| format!("Invalid .mmaterial.ron: {e}"))?;
		Ok(Self {
			asset_path: path,
			project_dir: project_dir.as_ref().to_path_buf(),
			material,
			preview_primitive: PreviewPrimitive::Sphere,
			preview_lighting: PreviewLighting::Studio,
			dirty: false,
		})
	}

	pub fn material_mut(&mut self) -> &mut Material {
		&mut self.material
	}

	pub fn to_ron_string(&self) -> Result<String, String> {
		ron::ser::to_string_pretty(&self.material, ron::ser::PrettyConfig::default()).map_err(|e| format!("RON serialization error: {e}"))
	}

	pub fn save(&mut self) -> Result<(), String> {
		let txt = self.to_ron_string()?;
		fs::write(&self.asset_path, txt).map_err(|e| format!("Save error: {e}"))?;
		self.dirty = false;
		Ok(())
	}
}

pub fn build_material_editor_panel<FSave>(
	tree: &mut UiTree,
	parent: ObjectID,
	state: Arc<Mutex<MaterialEditorState>>,
	on_saved: FSave,
) -> ObjectID
where
	FSave: Fn(Result<PathBuf, String>) + Send + Sync + 'static,
{
	let root = tree.insert_child(parent, VBox::builder().spacing(8.0).build());
	tree.set_anchor(root, Some(Anchor::TopFill));

	let (title, mat) = {
		let guard = state.lock().unwrap();
		let name = guard
			.asset_path
			.file_name()
			.and_then(|s| s.to_str())
			.unwrap_or("material.mmaterial.ron")
			.to_string();
		(name, guard.material.clone())
	};

	tree.insert_child(
		root,
		Text::builder().text(format!("Material Editor — {title}")).font_size(15.0).build(),
	);

	// Base Color (RGBA)
	let st_base = Arc::clone(&state);
	insert_color_picker(
		tree,
		root,
		"Base Color",
		ColorValue::from_rgba(mat.base_color),
		true,
		false,
		move |c| {
			let mut g = st_base.lock().unwrap();
			g.material_mut().base_color = c.to_rgba();
			g.dirty = true;
		},
	);

	// Emissive (RGB + HDR)
	let st_em = Arc::clone(&state);
	insert_color_picker(
		tree,
		root,
		"Emissive (HDR)",
		ColorValue::from_rgb(mat.emissive),
		false,
		true,
		move |c| {
			let mut g = st_em.lock().unwrap();
			g.material_mut().emissive = c.to_rgb_hdr();
			g.dirty = true;
		},
	);

	// Roughness, Metallic, Alpha Cutoff
	let st_rough = Arc::clone(&state);
	let rough_id = tree.insert_child(
		root,
		FloatSpinBox::builder()
			.title("Roughness")
			.value(mat.roughness as f64)
			.range(0.0, 1.0)
			.step(0.02)
			.decimals(2)
			.on_changed(move |v: f64| {
				let mut g = st_rough.lock().unwrap();
				g.material_mut().roughness = (v as f32).clamp(0.0, 1.0);
				g.dirty = true;
			})
			.build(),
	);
	tree.set_anchor(rough_id, Some(Anchor::TopFill));

	let st_metal = Arc::clone(&state);
	let metal_id = tree.insert_child(
		root,
		FloatSpinBox::builder()
			.title("Metallic")
			.value(mat.metallic as f64)
			.range(0.0, 1.0)
			.step(0.02)
			.decimals(2)
			.on_changed(move |v: f64| {
				let mut g = st_metal.lock().unwrap();
				g.material_mut().metallic = (v as f32).clamp(0.0, 1.0);
				g.dirty = true;
			})
			.build(),
	);
	tree.set_anchor(metal_id, Some(Anchor::TopFill));

	const ALPHA_MODES: [AlphaMode; 3] = [AlphaMode::Opaque, AlphaMode::Mask, AlphaMode::Blend];
	let st_mode = Arc::clone(&state);
	let mode_id = tree.insert_child(
		root,
		ComboBox::builder()
			.title("Alpha Mode")
			.items(vec!["Opaque".to_string(), "Mask".to_string(), "Blend".to_string()])
			.selected(ALPHA_MODES.iter().position(|m| *m == mat.alpha_mode).unwrap_or(0))
			.on_changed(move |idx: usize, _label: String| {
				let mut g = st_mode.lock().unwrap();
				g.material_mut().alpha_mode = ALPHA_MODES[idx.min(ALPHA_MODES.len() - 1)];
				g.dirty = true;
			})
			.build(),
	);
	tree.set_anchor(mode_id, Some(Anchor::TopFill));

	let st_cut = Arc::clone(&state);
	let cut_id = tree.insert_child(
		root,
		FloatSpinBox::builder()
			.title("Alpha Cutoff (Mask)")
			.value(mat.alpha_cutoff as f64)
			.range(0.0, 1.0)
			.step(0.02)
			.decimals(2)
			.on_changed(move |v: f64| {
				let mut g = st_cut.lock().unwrap();
				g.material_mut().alpha_cutoff = (v as f32).clamp(0.0, 1.0);
				g.dirty = true;
			})
			.build(),
	);
	tree.set_anchor(cut_id, Some(Anchor::TopFill));

	let st_sh = Arc::clone(&state);
	let sh_id = tree.insert_child(
		root,
		Edit::builder()
			.text(mat.shader.as_deref().unwrap_or(""))
			.on_changed(move |val: String| {
				let mut g = st_sh.lock().unwrap();
				g.material_mut().shader = (!val.trim().is_empty()).then_some(val);
				g.dirty = true;
			})
			.build(),
	);
	tree.set_anchor(sh_id, Some(Anchor::TopFill));

	for (index, param) in mat.params.iter().enumerate() {
		let st_param = Arc::clone(&state);
		param_field(tree, root, param, param.value.to_array(), move |value, _| {
			let mut g = st_param.lock().unwrap();
			if let Some(param) = g.material_mut().params.get_mut(index) {
				param.value = param.value.with_array(value);
				g.dirty = true;
			}
		});
	}

	let ds_row = tree.insert_child(root, HBox::builder().spacing(8.0).build());
	tree.set_anchor(ds_row, Some(Anchor::TopFill));
	tree.insert_child(ds_row, Text::builder().text("Double Sided").font_size(12.0).build());
	let st_ds = Arc::clone(&state);
	tree.insert_child(
		ds_row,
		Switch::builder()
			.checked(mat.double_sided)
			.on_changed(move |checked: bool| {
				let mut g = st_ds.lock().unwrap();
				g.material_mut().double_sided = checked;
				g.dirty = true;
			})
			.build(),
	);

	let project_dir = state.lock().unwrap().project_dir.clone();

	let st_albedo = Arc::clone(&state);
	insert_file_drop_field(
		tree,
		root,
		FileDropFieldConfig {
			label: "Albedo",
			expected_kind: AssetKind::Texture,
			current_path: mat.base_color_texture.as_deref().unwrap_or(""),
			project_dir: Some(&project_dir),
		},
		move |val| {
			let mut g = st_albedo.lock().unwrap();
			g.material_mut().base_color_texture = (!val.is_empty()).then_some(val);
			g.dirty = true;
		},
	);

	let st_ntex = Arc::clone(&state);
	insert_file_drop_field(
		tree,
		root,
		FileDropFieldConfig {
			label: "Normal",
			expected_kind: AssetKind::Texture,
			current_path: mat.normal_texture.as_deref().unwrap_or(""),
			project_dir: Some(&project_dir),
		},
		move |val| {
			let mut g = st_ntex.lock().unwrap();
			g.material_mut().normal_texture = (!val.is_empty()).then_some(val);
			g.dirty = true;
		},
	);

	let st_mr = Arc::clone(&state);
	insert_file_drop_field(
		tree,
		root,
		FileDropFieldConfig {
			label: "Occlusion/Roughness/Metallic",
			expected_kind: AssetKind::Texture,
			current_path: mat.orm_texture.as_deref().unwrap_or(""),
			project_dir: Some(&project_dir),
		},
		move |val| {
			let mut g = st_mr.lock().unwrap();
			g.material_mut().orm_texture = (!val.is_empty()).then_some(val);
			g.dirty = true;
		},
	);

	let st_etex = Arc::clone(&state);
	insert_file_drop_field(
		tree,
		root,
		FileDropFieldConfig {
			label: "Emissive",
			expected_kind: AssetKind::Texture,
			current_path: mat.emissive_texture.as_deref().unwrap_or(""),
			project_dir: Some(&project_dir),
		},
		move |val| {
			let mut g = st_etex.lock().unwrap();
			g.material_mut().emissive_texture = (!val.is_empty()).then_some(val);
			g.dirty = true;
		},
	);

	// Save button
	let st_save = Arc::clone(&state);
	let save_id = tree.insert_child(
		root,
		Button::builder()
			.text("Save")
			.variant(ButtonVariant::Tonal)
			.on_click(move || {
				let res = {
					let mut g = st_save.lock().unwrap();
					g.save().map(|_| g.asset_path.clone())
				};
				on_saved(res);
			})
			.build(),
	);
	tree.set_anchor(save_id, Some(Anchor::TopFill));

	root
}


pub fn open_material_editor_tab(
	tree: &mut UiTree,
	state: &Arc<Mutex<EditorState>>,
	tasks: &TaskQueue,
	path: PathBuf,
) {
	let (dock_id, anchor_pane, existing_pane) = {
		let guard = state.lock().unwrap();
		let Some(ids) = guard.ids else {
			return;
		};
		let existing = guard
			.open_material_tabs
			.iter()
			.find(|t| t.path == path)
			.map(|t| t.pane_id);
		(ids.dock_area, ids.initial_scene_pane, existing)
	};

	if let Some(pane_id) = existing_pane
		&& tree.get_widget::<DockPane>(pane_id).is_some()
	{
		if let Some(dock) = tree.get_widget_mut::<DockArea>(dock_id) {
			dock.activate_pane(pane_id);
		}
		return;
	}

	let project_dir = state.lock().unwrap().entry.project_dir.clone();
	let mat_state = match MaterialEditorState::load(&project_dir, &path) {
		Ok(ms) => ms,
		Err(err) => {
			push_console_log(tree, state, "MATERIAL", &err);
			Toast::builder()
				.title("Material Error")
				.message(err)
				.kind(ToastKind::Error)
				.show(tree);
			return;
		}
	};

	let file_name = path
		.file_name()
		.and_then(|s| s.to_str())
		.unwrap_or("material.mmaterial.ron")
		.to_string();
	let title = format!("Material: {file_name}");

	let pane_id = tree.insert_child(
		dock_id,
		DockPane::builder()
			.title(&title)
			.closable(true)
			.slot(DockZone::Center)
			.padding(8.0)
			.build(),
	);
	if let Some(dock) = tree.get_widget_mut::<DockArea>(dock_id)
		&& !dock.root.move_pane_to(pane_id, anchor_pane, DockZone::Center)
	{
		dock.dock_pane(pane_id, DockZone::Center);
	}

	let scroll_box = tree.insert_child(
		pane_id,
		VBox::builder()
			.spacing(8.0)
			.scrollable(true)
			.color(Color::TRANSPARENT)
			.build(),
	);
	tree.set_anchor(scroll_box, Some(Anchor::Fill));

	let st_save = Arc::clone(state);
	let tk_save = tasks.clone();
	build_material_editor_panel(tree, scroll_box, Arc::new(Mutex::new(mat_state)), move |res| {
		let st = Arc::clone(&st_save);
		tk_save.push_tree(move |tree| match res {
			Ok(saved_path) => {
				let project_dir = st.lock().unwrap().entry.project_dir.clone();
				let rel = saved_path.strip_prefix(&project_dir).unwrap_or(&saved_path).to_string_lossy().replace('\\', "/");
				let cook_res = import::cook(&project_dir, &rel, TextureCompression::default())
					.map_err(|e| e.to_string())
					.and_then(|files| {
						for file in &files {
							let out_path = project_dir.join("target").join(&file.path);
							if let Some(parent) = out_path.parent() {
								fs::create_dir_all(parent).map_err(|e| format!("Folder error: {e}"))?;
							}
							fs::write(&out_path, &file.bytes).map_err(|e| format!("Write error: {e}"))?;
						}
						Ok((rel.clone(), files.iter().map(|f| f.bytes.len()).sum::<usize>()))
					});
				match cook_res {
					Ok((cooked_rel, len)) => {
						st.lock().unwrap().reload_viewport_scene();
						let msg = format!("Material saved and compiled: {cooked_rel} ({len} B)");
						push_console_log(tree, &st, "MATERIAL", &msg);
						update_header_and_status(tree, &st, Some(msg.clone()));
						Toast::builder()
							.title("Material Saved")
							.message(msg)
							.kind(ToastKind::Success)
							.show(tree);
					}
					Err(err) => {
						let msg = format!("Material saved but failed to compile: {err}");
						push_console_log(tree, &st, "MATERIAL", &msg);
						Toast::builder()
							.title("Compile Error")
							.message(msg)
							.kind(ToastKind::Error)
							.show(tree);
					}
				}
			}
			Err(err) => {
				push_console_log(tree, &st, "MATERIAL", &err);
				Toast::builder()
					.title("Save Error")
					.message(err)
					.kind(ToastKind::Error)
					.show(tree);
			}
		});
	});

	{
		let mut guard = state.lock().unwrap();
		guard.open_material_tabs.retain(|t| t.path != path);
		guard.open_material_tabs.push(OpenMaterialTab {
			path,
			title: title.clone(),
			pane_id,
		});
	}

	if let Some(dock) = tree.get_widget_mut::<DockArea>(dock_id) {
		dock.activate_pane(pane_id);
	}

	let msg = format!("Opened material editor: {file_name}");
	push_console_log(tree, state, "MATERIAL", &msg);
	update_header_and_status(tree, state, Some(msg));
}


pub fn handle_pane_closed(state: &Arc<Mutex<EditorState>>, title: &str) -> bool {
	let mut guard = state.lock().unwrap();
	let before = guard.open_material_tabs.len();
	guard.open_material_tabs.retain(|t| t.title != title);
	guard.open_material_tabs.len() != before
}


#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn material_editor_roundtrips_mmaterial_ron() {
		let dir = std::env::temp_dir().join(format!("mochi_mat_ed_{}", std::process::id()));
		fs::create_dir_all(&dir).unwrap();
		let path = dir.join("gold.mmaterial.ron");
		fs::write(&path, "(base_color: (1.0, 0.8, 0.3, 1.0))").unwrap();

		let mut ed = MaterialEditorState::load(&dir, &path).unwrap();
		ed.material_mut().roughness = 0.25;
		ed.material_mut().metallic = 0.9;
		ed.save().unwrap();

		let reloaded = MaterialEditorState::load(&dir, &path).unwrap();
		assert!((reloaded.material.roughness - 0.25).abs() < 1e-6);
		assert!((reloaded.material.metallic - 0.9).abs() < 1e-6);
		assert_eq!(reloaded.material.base_color, [1.0, 0.8, 0.3, 1.0]);

		let _ = fs::remove_dir_all(&dir);
	}
}
