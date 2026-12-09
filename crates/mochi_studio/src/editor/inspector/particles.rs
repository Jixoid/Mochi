// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use std::path::Path;
use std::sync::{Arc, Mutex};

use mochi_files::mscene::{ParticleBlendMode, ParticleEmitterDesc, ParticleSimulationSpace};
use mochi_files::mscene_raw::{RawComponent, RawEntity};
use nimbus::core::{Anchor, ObjectID, TaskQueue, UiTree};
use nimbus::ui::{Button, ButtonVariant};

use crate::viewport_renderer::ViewportController;

use super::super::console::push_console_log;
use super::super::state::EditorState;
use super::super::viewport::update_header_and_status;
use super::fields::{
	insert_combo_field, insert_file_drop_field, insert_float_field, insert_label, insert_remove_component_button, insert_section,
	insert_switch_field, insert_vec4_field,
};
use super::rebuild_inspector;


/// Image extensions that are wrapped into a sprite `.masset.ron` when dropped onto the texture field.
const IMAGE_EXTENSIONS: [&str; 5] = ["png", "jpg", "jpeg", "tga", "bmp"];


pub(super) fn build_particle_emitter_section(
	tree: &mut UiTree,
	parent: ObjectID,
	entity: &RawEntity,
	state: &Arc<Mutex<EditorState>>,
	tasks: &TaskQueue,
) {
	let Some(d) = entity.components.iter().find_map(RawComponent::to_particle_desc) else {
		return;
	};
	let sec = insert_section(tree, parent, "Particle Emitter", true);

	// Playback
	insert_restart_button(tree, sec, state);
	insert_switch_field(
		tree,
		sec,
		"Otomatik Başlat",
		d.autoplay,
		Arc::clone(state),
		tasks.clone(),
		|e, idx, vp, v| {
			edit_desc(e, idx, vp, |d| d.autoplay = v);
		},
	);
	insert_switch_field(
		tree,
		sec,
		"Döngü",
		d.looping,
		Arc::clone(state),
		tasks.clone(),
		|e, idx, vp, v| {
			edit_desc(e, idx, vp, |d| d.looping = v);
		},
	);
	let float = |tree: &mut UiTree, label: &str, value: f32, range: (f64, f64, f64), suffix: &str, set: fn(&mut ParticleEmitterDesc, f32)| {
		insert_float_field(
			tree,
			sec,
			label,
			value,
			range.0,
			range.1,
			range.2,
			suffix,
			Arc::clone(state),
			tasks.clone(),
			move |e, idx, vp, v| edit_desc(e, idx, vp, |d| set(d, v)),
		);
	};
	float(tree, "Döngü Süresi", d.duration, (0.05, 600.0, 0.1), " s", |d, v| {
		d.duration = v.max(0.05)
	});

	// Emission
	float(tree, "Maks. Parçacık", d.max_particles as f32, (1.0, 4096.0, 16.0), "", |d, v| {
		d.max_particles = v.round().clamp(1.0, 4096.0) as u32;
	});
	float(tree, "Üretim Hızı", d.spawn_rate, (0.0, 5000.0, 1.0), " /s", |d, v| {
		d.spawn_rate = v.max(0.0)
	});
	float(
		tree,
		"Patlama (Döngü Başı)",
		d.burst_count as f32,
		(0.0, 4096.0, 1.0),
		"",
		|d, v| {
			d.burst_count = v.round().max(0.0) as u32;
		},
	);
	float(tree, "Ömür Min", d.lifetime[0], (0.01, 60.0, 0.05), " s", |d, v| {
		d.lifetime[0] = v.max(0.01)
	});
	float(tree, "Ömür Max", d.lifetime[1], (0.01, 60.0, 0.05), " s", |d, v| {
		d.lifetime[1] = v.max(0.01)
	});

	// Motion
	float(tree, "Hız Min", d.speed[0], (0.0, 200.0, 0.1), " m/s", |d, v| d.speed[0] = v);
	float(tree, "Hız Max", d.speed[1], (0.0, 200.0, 0.1), " m/s", |d, v| d.speed[1] = v);
	float(tree, "Yayılma Açısı", d.spread_angle_deg, (0.0, 180.0, 1.0), "°", |d, v| {
		d.spread_angle_deg = v.clamp(0.0, 180.0)
	});
	float(tree, "Doğma Yarıçapı", d.emit_radius, (0.0, 100.0, 0.05), " m", |d, v| {
		d.emit_radius = v.max(0.0)
	});
	float(tree, "Yerçekimi Ölçeği", d.gravity_scale, (-10.0, 10.0, 0.05), "", |d, v| {
		d.gravity_scale = v
	});
	float(tree, "Sürtünme", d.drag, (0.0, 50.0, 0.05), "", |d, v| d.drag = v.max(0.0));
	insert_combo_field(
		tree,
		sec,
		"Simülasyon Uzayı",
		&["World", "Local"],
		match d.simulation_space {
			ParticleSimulationSpace::World => 0,
			ParticleSimulationSpace::Local => 1,
		},
		false,
		Arc::clone(state),
		tasks.clone(),
		|e, idx, vp, label| {
			let space = if label == "Local" {
				ParticleSimulationSpace::Local
			} else {
				ParticleSimulationSpace::World
			};
			edit_desc(e, idx, vp, |d| d.simulation_space = space);
		},
	);

	// Appearance
	float(tree, "Başlangıç Boyutu", d.start_size, (0.0, 100.0, 0.01), " m", |d, v| {
		d.start_size = v.max(0.0)
	});
	float(tree, "Bitiş Boyutu", d.end_size, (0.0, 100.0, 0.01), " m", |d, v| {
		d.end_size = v.max(0.0)
	});
	insert_vec4_field(
		tree,
		sec,
		"Başlangıç Rengi (RGBA)",
		d.start_color,
		[1.0, 1.0, 1.0, 1.0],
		0.02,
		Some(0.0),
		None,
		Arc::clone(state),
		tasks.clone(),
		|e, idx, vp, v| edit_desc(e, idx, vp, |d| d.start_color = v),
	);
	insert_vec4_field(
		tree,
		sec,
		"Bitiş Rengi (RGBA)",
		d.end_color,
		[1.0, 1.0, 1.0, 0.0],
		0.02,
		Some(0.0),
		None,
		Arc::clone(state),
		tasks.clone(),
		|e, idx, vp, v| edit_desc(e, idx, vp, |d| d.end_color = v),
	);
	float(tree, "HDR Yoğunluk", d.intensity, (0.0, 1000.0, 0.1), "", |d, v| {
		d.intensity = v.max(0.0)
	});
	insert_combo_field(
		tree,
		sec,
		"Karışım Modu",
		&["Additive", "AlphaBlend"],
		match d.blend_mode {
			ParticleBlendMode::Additive => 0,
			ParticleBlendMode::AlphaBlend => 1,
		},
		false,
		Arc::clone(state),
		tasks.clone(),
		|e, idx, vp, label| {
			let mode = if label == "AlphaBlend" {
				ParticleBlendMode::AlphaBlend
			} else {
				ParticleBlendMode::Additive
			};
			edit_desc(e, idx, vp, |d| d.blend_mode = mode);
		},
	);
	float(
		tree,
		"Yumuşak Geçiş Mesafesi",
		d.soft_fade_distance,
		(0.0, 10.0, 0.05),
		" m",
		|d, v| {
			d.soft_fade_distance = v.max(0.0);
		},
	);

	// Texture (reload: cooking + GPU upload happen on scene load)
	let project_dir = state.lock().unwrap().entry.project_dir.clone();
	insert_file_drop_field(
		tree,
		sec,
		"Doku (.masset.ron / görsel)",
		mochi_nimbus::AssetKind::Material,
		d.texture.clone(),
		true,
		Arc::clone(state),
		tasks.clone(),
		move |e, idx, vp, path| {
			let texture = wrap_image_as_texture_asset(&project_dir, &path).unwrap_or(path);
			edit_desc(e, idx, vp, |d| d.texture = texture);
		},
	);
	if !d.texture.is_empty() {
		insert_clear_texture_button(tree, sec, state, tasks);
	} else {
		insert_label(tree, sec, "Doku yok: yumuşak prosedürel daire kullanılıyor.");
	}

	insert_remove_component_button(tree, sec, "Particle Emitter", true, Arc::clone(state), tasks.clone(), |e| {
		e.components.retain(|c| !matches!(c, RawComponent::ParticleEmitter { .. }));
	});
}


/// Applies `f` to the entity's emitter settings and pushes the result to the live viewport.
fn edit_desc(e: &mut RawEntity, idx: usize, vp: &ViewportController, f: impl FnOnce(&mut ParticleEmitterDesc)) {
	for c in &mut e.components {
		if let Some(mut d) = c.to_particle_desc() {
			f(&mut d);
			vp.update_particle_emitter(idx, d.clone());
			*c = RawComponent::from_particle_desc(d);
			return;
		}
	}
}


/// Turns a dropped image (`textures/smoke.png`) into a sprite texture asset next to it
/// (`textures/smoke.masset.ron`, created if missing) and returns the asset path.
fn wrap_image_as_texture_asset(project_dir: &Path, rel: &str) -> Option<String> {
	let rel_path = Path::new(rel);
	let ext = rel_path.extension()?.to_str()?.to_ascii_lowercase();
	if !IMAGE_EXTENSIONS.contains(&ext.as_str()) {
		return None;
	}
	let file_name = rel_path.file_name()?.to_str()?;
	let stem = rel_path.file_stem()?.to_str()?;
	let asset_rel = rel_path.with_file_name(format!("{stem}.masset.ron"));
	let asset_abs = project_dir.join(&asset_rel);
	if !asset_abs.exists() {
		let ron = format!("RawAsset(\n\tname: \"{stem}\",\n\tsource: File(\"{file_name}\"),\n)\n");
		std::fs::write(&asset_abs, ron).ok()?;
	}
	Some(asset_rel.to_string_lossy().replace('\\', "/"))
}


fn insert_restart_button(tree: &mut UiTree, parent: ObjectID, state: &Arc<Mutex<EditorState>>) {
	let state = Arc::clone(state);
	let id = tree.insert_child(
		parent,
		Button::builder()
			.text("Önizlemeyi Yeniden Başlat")
			.font_size(12.0)
			.variant(ButtonVariant::Tonal)
			.on_click(move || {
				let guard = state.lock().unwrap();
				if let Some(idx) = guard.selected_index {
					guard.vp_ctrl.restart_particle_emitter(idx);
				}
			})
			.build(),
	);
	tree.set_anchor(id, Some(Anchor::TopFill));
}


fn insert_clear_texture_button(tree: &mut UiTree, parent: ObjectID, state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue) {
	let state = Arc::clone(state);
	let tasks = tasks.clone();
	let id = tree.insert_child(
		parent,
		Button::builder()
			.text("Dokuyu Temizle")
			.font_size(12.0)
			.variant(ButtonVariant::Outlined)
			.on_click(move || {
				{
					let mut guard = state.lock().unwrap();
					let Some(idx) = guard.selected_index else {
						return;
					};
					guard.record_undo("Parçacık Dokusunu Temizle");
					let vp_ctrl = guard.vp_ctrl.clone();
					if let Some(e) = guard.scene.entities.get_mut(idx) {
						edit_desc(e, idx, &vp_ctrl, |d| d.texture.clear());
						guard.dirty = true;
					}
					guard.reload_viewport_scene();
				}
				let state_inner = Arc::clone(&state);
				let tasks_inner = tasks.clone();
				tasks.push_tree(move |tree| {
					push_console_log(tree, &state_inner, "ECS", "Parçacık dokusu temizlendi");
					update_header_and_status(tree, &state_inner, None);
					rebuild_inspector(tree, &state_inner, &tasks_inner);
				});
			})
			.build(),
	);
	tree.set_anchor(id, Some(Anchor::TopFill));
}
