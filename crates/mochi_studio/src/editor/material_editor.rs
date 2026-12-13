// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use mochi_files::masset::AlphaMode;
use mochi_files::masset_raw::{RawAsset, RawMaterial};
use mochi_nimbus::{AssetKind, ColorValue, FileDropFieldConfig, insert_color_picker, insert_file_drop_field};
use nimbus::core::{Anchor, ObjectID, TaskQueue, UiTree};
use nimbus::ext::dock::{DockArea, DockPane, DockZone};
use nimbus::math::Color;
use nimbus::ui::{Button, ButtonVariant, ComboBox, Edit, FloatSpinBox, HBox, Switch, Text, Toast, ToastKind, VBox};

use super::console::push_console_log;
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

fn default_raw_material() -> RawMaterial {
	RawMaterial {
		name: "Default".to_string(),
		target: None,
		base_color: [1.0, 1.0, 1.0, 1.0],
		roughness: 1.0,
		metallic: 0.0,
		emissive: [0.0, 0.0, 0.0],
		alpha_mode: AlphaMode::Opaque,
		alpha_cutoff: 0.5,
		double_sided: false,
		base_color_texture: None,
		normal_texture: None,
		metallic_roughness_texture: None,
		occlusion_texture: None,
		emissive_texture: None,
		shader: None,
	}
}

#[derive(Clone, Debug)]
pub struct MaterialEditorState {
	pub asset_path: PathBuf,
	pub asset: RawAsset,
	pub active_material_index: usize,
	pub preview_primitive: PreviewPrimitive,
	pub preview_lighting: PreviewLighting,
	pub dirty: bool,
}

impl MaterialEditorState {
	pub fn load(path: impl AsRef<Path>) -> Result<Self, String> {
		let path = path.as_ref().to_path_buf();
		let src = fs::read_to_string(&path).map_err(|e| format!("Okuma hatası: {e}"))?;
		let asset: RawAsset = ron::from_str(&src).map_err(|e| format!("Geçersiz .masset.ron: {e}"))?;
		Ok(Self {
			asset_path: path,
			asset,
			active_material_index: 0,
			preview_primitive: PreviewPrimitive::Sphere,
			preview_lighting: PreviewLighting::Studio,
			dirty: false,
		})
	}

	pub fn material_mut(&mut self) -> &mut RawMaterial {
		if self.asset.materials.is_empty() {
			self.asset.materials.push(default_raw_material());
			self.active_material_index = 0;
		}
		let idx = self.active_material_index.min(self.asset.materials.len() - 1);
		&mut self.asset.materials[idx]
	}

	pub fn to_ron_string(&self) -> Result<String, String> {
		ron::ser::to_string_pretty(&self.asset, ron::ser::PrettyConfig::default()).map_err(|e| format!("RON serileştirme hatası: {e}"))
	}

	pub fn save(&mut self) -> Result<(), String> {
		let txt = self.to_ron_string()?;
		fs::write(&self.asset_path, txt).map_err(|e| format!("Kaydetme hatası: {e}"))?;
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
			.unwrap_or("material.masset.ron")
			.to_string();
		let mat = guard
			.asset
			.materials
			.get(guard.active_material_index)
			.cloned()
			.unwrap_or_else(default_raw_material);
		(name, mat)
	};

	tree.insert_child(
		root,
		Text::builder().text(format!("Materyal Editörü — {title}")).font_size(15.0).build(),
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

	// Texture FileDropFields (Albedo, Normal, Metallic/Roughness, Occlusion, Emissive)
	let asset_dir = state.lock().unwrap().asset_path.parent().map(Path::to_path_buf);

	let st_albedo = Arc::clone(&state);
	insert_file_drop_field(
		tree,
		root,
		FileDropFieldConfig {
			label: "Albedo",
			expected_kind: AssetKind::Texture,
			current_path: mat.base_color_texture.as_deref().unwrap_or(""),
			project_dir: asset_dir.as_deref(),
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
			project_dir: asset_dir.as_deref(),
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
			label: "Metallic/Roughness",
			expected_kind: AssetKind::Texture,
			current_path: mat.metallic_roughness_texture.as_deref().unwrap_or(""),
			project_dir: asset_dir.as_deref(),
		},
		move |val| {
			let mut g = st_mr.lock().unwrap();
			g.material_mut().metallic_roughness_texture = (!val.is_empty()).then_some(val);
			g.dirty = true;
		},
	);

	let st_occ = Arc::clone(&state);
	insert_file_drop_field(
		tree,
		root,
		FileDropFieldConfig {
			label: "Occlusion",
			expected_kind: AssetKind::Texture,
			current_path: mat.occlusion_texture.as_deref().unwrap_or(""),
			project_dir: asset_dir.as_deref(),
		},
		move |val| {
			let mut g = st_occ.lock().unwrap();
			g.material_mut().occlusion_texture = (!val.is_empty()).then_some(val);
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
			project_dir: asset_dir.as_deref(),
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
			.text(".masset.ron Kaydet")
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

	let mat_state = match MaterialEditorState::load(&path) {
		Ok(ms) => ms,
		Err(err) => {
			push_console_log(tree, state, "MATERIAL", &err);
			Toast::builder()
				.title("Materyal Hatası")
				.message(err)
				.kind(ToastKind::Error)
				.show(tree);
			return;
		}
	};

	let file_name = path
		.file_name()
		.and_then(|s| s.to_str())
		.unwrap_or("material.masset.ron")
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
				let cook_res = RawAsset::compile_file(&project_dir, &saved_path)
					.map_err(|e| format!("{e}"))
					.and_then(|bytes| {
					let rel = saved_path
						.strip_prefix(&project_dir)
						.unwrap_or(&saved_path);
					let rel_str = rel.to_string_lossy().replace('\\', "/");
					let cooked_rel = rel_str
						.strip_suffix(".masset.ron")
						.map(|stem| format!("{stem}.masset"))
						.unwrap_or(rel_str);
					let out_path = project_dir.join("target").join(&cooked_rel);
					if let Some(parent) = out_path.parent() {
						fs::create_dir_all(parent).map_err(|e| format!("Klasör hatası: {e}"))?;
					}
					fs::write(&out_path, &bytes).map_err(|e| format!("Yazma hatası: {e}"))?;
					Ok((cooked_rel, bytes.len()))
				});

				match cook_res {
					Ok((cooked_rel, len)) => {
						st.lock().unwrap().reload_viewport_scene();
						let msg = format!("Materyal kaydedildi ve derlendi: {cooked_rel} ({len} B)");
						push_console_log(tree, &st, "MATERIAL", &msg);
						update_header_and_status(tree, &st, Some(msg.clone()));
						Toast::builder()
							.title("Materyal Kaydedildi")
							.message(msg)
							.kind(ToastKind::Success)
							.show(tree);
					}
					Err(err) => {
						let msg = format!("Materyal kaydedildi ancak derlenemedi: {err}");
						push_console_log(tree, &st, "MATERIAL", &msg);
						Toast::builder()
							.title("Derleme Hatası")
							.message(msg)
							.kind(ToastKind::Error)
							.show(tree);
					}
				}
			}
			Err(err) => {
				push_console_log(tree, &st, "MATERIAL", &err);
				Toast::builder()
					.title("Kaydetme Hatası")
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

	let msg = format!("Materyal editörü açıldı: {file_name}");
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
	use mochi_files::masset_raw::{AssetSource, CookOptions, PrimitiveKind};

	#[test]
	fn material_editor_roundtrips_masset_ron() {
		let path = std::env::temp_dir().join(format!("mochi_mat_ed_{}.masset.ron", std::process::id()));
		let raw = RawAsset {
			name: "PreviewSphere".to_string(),
			source: AssetSource::Primitive(PrimitiveKind::Sphere {
				radius: 1.0,
				segments: 16,
				rings: 12,
			}),
			scale: 1.0,
			exclude_meshes: Vec::new(),
			materials: vec![default_raw_material()],
			options: CookOptions::default(),
		};
		fs::write(&path, ron::ser::to_string_pretty(&raw, ron::ser::PrettyConfig::default()).unwrap()).unwrap();

		let mut ed = MaterialEditorState::load(&path).unwrap();
		ed.material_mut().roughness = 0.25;
		ed.material_mut().metallic = 0.9;
		ed.save().unwrap();

		let reloaded = MaterialEditorState::load(&path).unwrap();
		let mat = &reloaded.asset.materials[0];
		assert!((mat.roughness - 0.25).abs() < 1e-6);
		assert!((mat.metallic - 0.9).abs() < 1e-6);

		let _ = fs::remove_file(&path);
	}
}
