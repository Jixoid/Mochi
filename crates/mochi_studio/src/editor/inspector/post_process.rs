// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use std::sync::{Arc, Mutex};

use mochi_files::mscene::{PostProcessSettings, SkyMode, SkySettings, Tonemapper};
use mochi_files::mscene_raw::{RawPostProcessSettings, RawSkySettings};
use nimbus::core::{Anchor, ObjectID, TaskQueue, UiTree};
use nimbus::ui::{Button, ButtonVariant, ComboBox, Edit, FloatSpinBox, Switch};

use super::super::state::EditorState;
use super::super::viewport::update_header_and_status;
use super::fields::{insert_label, insert_section};
use super::rebuild_inspector;


const TONEMAPPERS: [(Tonemapper, &str); 5] = [
	(Tonemapper::Aces, "ACES Filmic"),
	(Tonemapper::Agx, "AgX"),
	(Tonemapper::Reinhard, "Reinhard"),
	(Tonemapper::Neutral, "Khronos Neutral"),
	(Tonemapper::None, "None (Clamp)"),
];

#[allow(clippy::too_many_arguments)]
fn insert_pp_float<F>(
	tree: &mut UiTree,
	parent: ObjectID,
	label: &str,
	value: f32,
	min: f32,
	max: f32,
	step: f32,
	state: Arc<Mutex<EditorState>>,
	tasks: TaskQueue,
	apply: F,
) where
	F: Fn(&mut RawPostProcessSettings, f32) + Send + Sync + 'static,
{
	insert_label(tree, parent, label);
	let spin = tree.insert_child(
		parent,
		FloatSpinBox::builder()
			.value(value as f64)
			.min(min as f64)
			.max(max as f64)
			.step(step as f64)
			.decimals(3)
			.on_changed(move |v: f64| {
				{
					let mut guard = state.lock().unwrap();
					apply(&mut guard.scene.settings.post_process, v as f32);
					guard.dirty = true;
					let pp = PostProcessSettings::from(&guard.scene.settings.post_process);
					guard.vp_ctrl.update_post_process(pp);
				}
				let state_inner = Arc::clone(&state);
				tasks.push_tree(move |tree| {
					update_header_and_status(tree, &state_inner, None);
				});
			})
			.build(),
	);
	tree.set_anchor(spin, Some(Anchor::TopFill));
}

pub fn build_scene_post_process_section(tree: &mut UiTree, parent: ObjectID, state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue) {
	let pp = state.lock().unwrap().scene.settings.post_process;
	let sec = insert_section(tree, parent, "HDR & Post-Processing", true);

	// Tonemapper selector
	let selected_tm = TONEMAPPERS.iter().position(|(t, _)| *t == pp.tonemapper).unwrap_or(0);
	let tm_labels: Vec<&str> = TONEMAPPERS.iter().map(|(_, name)| *name).collect();
	{
		let state_tm = Arc::clone(state);
		let tasks_tm = tasks.clone();
		let cb_id = tree.insert_child(
			sec,
			ComboBox::builder()
				.title("Tonemapper")
				.items(tm_labels)
				.selected(selected_tm)
				.on_changed(move |sel: usize, _label: String| {
					{
						let mut guard = state_tm.lock().unwrap();
						if let Some((tm, _)) = TONEMAPPERS.get(sel) {
							guard.scene.settings.post_process.tonemapper = *tm;
							guard.dirty = true;
							let pp = PostProcessSettings::from(&guard.scene.settings.post_process);
							guard.vp_ctrl.update_post_process(pp);
						}
					}
					let state_inner = Arc::clone(&state_tm);
					tasks_tm.push_tree(move |tree| {
						update_header_and_status(tree, &state_inner, None);
					});
				})
				.build(),
		);
		tree.set_anchor(cb_id, Some(Anchor::TopFill));
	}

	insert_pp_float(
		tree,
		sec,
		"Exposure",
		pp.exposure,
		0.0,
		10.0,
		0.05,
		Arc::clone(state),
		tasks.clone(),
		|p, v| p.exposure = v.max(0.0),
	);

	// Auto-exposure (eye adaptation); the manual exposure above then acts as compensation
	{
		let state_ae = Arc::clone(state);
		let tasks_ae = tasks.clone();
		let sw = tree.insert_child(
			sec,
			Switch::builder()
				.text("Otomatik Pozlama (Göz Adaptasyonu)")
				.checked(pp.auto_exposure_enabled)
				.on_changed(move |checked: bool| {
					{
						let mut guard = state_ae.lock().unwrap();
						guard.scene.settings.post_process.auto_exposure_enabled = checked;
						guard.dirty = true;
						let pp = PostProcessSettings::from(&guard.scene.settings.post_process);
						guard.vp_ctrl.update_post_process(pp);
					}
					let state_inner = Arc::clone(&state_ae);
					tasks_ae.push_tree(move |tree| {
						update_header_and_status(tree, &state_inner, None);
					});
				})
				.build(),
		);
		tree.set_anchor(sw, Some(Anchor::TopFill));
	}
	insert_pp_float(
		tree,
		sec,
		"Min EV",
		pp.auto_exposure_min_ev,
		-16.0,
		16.0,
		0.25,
		Arc::clone(state),
		tasks.clone(),
		|p, v| p.auto_exposure_min_ev = v,
	);
	insert_pp_float(
		tree,
		sec,
		"Max EV",
		pp.auto_exposure_max_ev,
		-16.0,
		16.0,
		0.25,
		Arc::clone(state),
		tasks.clone(),
		|p, v| p.auto_exposure_max_ev = v,
	);
	insert_pp_float(
		tree,
		sec,
		"Adaptasyon Hızı (Aydınlanma)",
		pp.auto_exposure_speed_up,
		0.0,
		20.0,
		0.1,
		Arc::clone(state),
		tasks.clone(),
		|p, v| p.auto_exposure_speed_up = v.max(0.0),
	);
	insert_pp_float(
		tree,
		sec,
		"Adaptasyon Hızı (Kararma)",
		pp.auto_exposure_speed_down,
		0.0,
		20.0,
		0.1,
		Arc::clone(state),
		tasks.clone(),
		|p, v| p.auto_exposure_speed_down = v.max(0.0),
	);

	// Bloom section
	let bloom_sec = insert_section(tree, parent, "Bloom", true);
	{
		let state_b = Arc::clone(state);
		let tasks_b = tasks.clone();
		let sw = tree.insert_child(
			bloom_sec,
			Switch::builder()
				.text("Bloom Aktif")
				.checked(pp.bloom_enabled)
				.on_changed(move |checked: bool| {
					{
						let mut guard = state_b.lock().unwrap();
						guard.scene.settings.post_process.bloom_enabled = checked;
						guard.dirty = true;
						let pp = PostProcessSettings::from(&guard.scene.settings.post_process);
						guard.vp_ctrl.update_post_process(pp);
					}
					let state_inner = Arc::clone(&state_b);
					tasks_b.push_tree(move |tree| {
						update_header_and_status(tree, &state_inner, None);
					});
				})
				.build(),
		);
		tree.set_anchor(sw, Some(Anchor::TopFill));
	}

	insert_pp_float(
		tree,
		bloom_sec,
		"Threshold",
		pp.bloom_threshold,
		0.0,
		10.0,
		0.05,
		Arc::clone(state),
		tasks.clone(),
		|p, v| p.bloom_threshold = v.max(0.0),
	);
	insert_pp_float(
		tree,
		bloom_sec,
		"Soft Knee",
		pp.bloom_soft_knee,
		0.0,
		1.0,
		0.05,
		Arc::clone(state),
		tasks.clone(),
		|p, v| p.bloom_soft_knee = v.clamp(0.0, 1.0),
	);
	insert_pp_float(
		tree,
		bloom_sec,
		"Intensity",
		pp.bloom_intensity,
		0.0,
		2.0,
		0.01,
		Arc::clone(state),
		tasks.clone(),
		|p, v| p.bloom_intensity = v.max(0.0),
	);
	insert_pp_float(
		tree,
		bloom_sec,
		"Radius",
		pp.bloom_radius,
		0.25,
		4.0,
		0.05,
		Arc::clone(state),
		tasks.clone(),
		|p, v| p.bloom_radius = v.clamp(0.25, 4.0),
	);

	// SSAO section
	let ssao_sec = insert_section(tree, parent, "SSAO (Ambient Occlusion)", true);
	{
		let state_a = Arc::clone(state);
		let tasks_a = tasks.clone();
		let sw = tree.insert_child(
			ssao_sec,
			Switch::builder()
				.text("SSAO Aktif")
				.checked(pp.ssao_enabled)
				.on_changed(move |checked: bool| {
					{
						let mut guard = state_a.lock().unwrap();
						guard.scene.settings.post_process.ssao_enabled = checked;
						guard.dirty = true;
						let pp = PostProcessSettings::from(&guard.scene.settings.post_process);
						guard.vp_ctrl.update_post_process(pp);
					}
					let state_inner = Arc::clone(&state_a);
					tasks_a.push_tree(move |tree| {
						update_header_and_status(tree, &state_inner, None);
					});
				})
				.build(),
		);
		tree.set_anchor(sw, Some(Anchor::TopFill));
	}
	insert_pp_float(
		tree,
		ssao_sec,
		"Radius",
		pp.ssao_radius,
		0.05,
		5.0,
		0.05,
		Arc::clone(state),
		tasks.clone(),
		|p, v| p.ssao_radius = v.max(0.01),
	);
	insert_pp_float(
		tree,
		ssao_sec,
		"Bias",
		pp.ssao_bias,
		0.001,
		0.2,
		0.005,
		Arc::clone(state),
		tasks.clone(),
		|p, v| p.ssao_bias = v.max(0.001),
	);
	insert_pp_float(
		tree,
		ssao_sec,
		"Intensity",
		pp.ssao_intensity,
		0.0,
		4.0,
		0.05,
		Arc::clone(state),
		tasks.clone(),
		|p, v| p.ssao_intensity = v.max(0.0),
	);

	// Color Grading & Vignette section
	let cg_sec = insert_section(tree, parent, "Color Grading & Vignette", false);
	insert_pp_float(
		tree,
		cg_sec,
		"Contrast",
		pp.contrast,
		0.0,
		3.0,
		0.05,
		Arc::clone(state),
		tasks.clone(),
		|p, v| p.contrast = v.max(0.0),
	);
	insert_pp_float(
		tree,
		cg_sec,
		"Saturation",
		pp.saturation,
		0.0,
		3.0,
		0.05,
		Arc::clone(state),
		tasks.clone(),
		|p, v| p.saturation = v.max(0.0),
	);
	insert_pp_float(
		tree,
		cg_sec,
		"Temperature",
		pp.temperature,
		-1.0,
		1.0,
		0.05,
		Arc::clone(state),
		tasks.clone(),
		|p, v| p.temperature = v.clamp(-1.0, 1.0),
	);
	insert_pp_float(
		tree,
		cg_sec,
		"Tint",
		pp.tint,
		-1.0,
		1.0,
		0.05,
		Arc::clone(state),
		tasks.clone(),
		|p, v| p.tint = v.clamp(-1.0, 1.0),
	);
	insert_pp_float(
		tree,
		cg_sec,
		"Vignette Intensity",
		pp.vignette_intensity,
		0.0,
		1.0,
		0.05,
		Arc::clone(state),
		tasks.clone(),
		|p, v| p.vignette_intensity = v.clamp(0.0, 1.0),
	);
	insert_pp_float(
		tree,
		cg_sec,
		"Vignette Smoothness",
		pp.vignette_smoothness,
		0.01,
		1.0,
		0.05,
		Arc::clone(state),
		tasks.clone(),
		|p, v| p.vignette_smoothness = v.clamp(0.01, 1.0),
	);

	{
		let state_rst = Arc::clone(state);
		let tasks_rst = tasks.clone();
		let btn = tree.insert_child(
			sec,
			Button::builder()
				.text("Post-Processing Varsayılana Sıfırla")
				.font_size(12.0)
				.variant(ButtonVariant::Outlined)
				.on_click(move || {
					{
						let mut guard = state_rst.lock().unwrap();
						guard.scene.settings.post_process = RawPostProcessSettings::default();
						guard.dirty = true;
						let pp = PostProcessSettings::from(&guard.scene.settings.post_process);
						guard.vp_ctrl.update_post_process(pp);
					}
					let state_inner = Arc::clone(&state_rst);
					let tasks_inner = tasks_rst.clone();
					tasks_rst.push_tree(move |tree| {
						update_header_and_status(tree, &state_inner, None);
						rebuild_inspector(tree, &state_inner, &tasks_inner);
					});
				})
				.build(),
		);
		tree.set_anchor(btn, Some(Anchor::TopFill));
	}

	build_scene_sky_section(tree, parent, state, tasks);
	super::fog::build_scene_fog_section(tree, parent, state, tasks);
}

const SKY_MODES: [(SkyMode, &str); 3] = [
	(SkyMode::Procedural, "Procedural (Atmosfer)"),
	(SkyMode::Hdri, "HDRI (.masset)"),
	(SkyMode::SolidColor, "Solid Color (Kapalı)"),
];

#[allow(clippy::too_many_arguments)]
fn insert_sky_float<F>(
	tree: &mut UiTree,
	parent: ObjectID,
	label: &str,
	value: f32,
	min: f32,
	max: f32,
	step: f32,
	state: Arc<Mutex<EditorState>>,
	tasks: TaskQueue,
	apply: F,
) where
	F: Fn(&mut RawSkySettings, f32) + Send + Sync + 'static,
{
	insert_label(tree, parent, label);
	let spin = tree.insert_child(
		parent,
		FloatSpinBox::builder()
			.value(value as f64)
			.min(min as f64)
			.max(max as f64)
			.step(step as f64)
			.decimals(2)
			.on_changed(move |v: f64| {
				{
					let mut guard = state.lock().unwrap();
					apply(&mut guard.scene.settings.sky, v as f32);
					guard.dirty = true;
					let sky = SkySettings::from(&guard.scene.settings.sky);
					guard.vp_ctrl.update_sky(sky);
				}
				let state_inner = Arc::clone(&state);
				tasks.push_tree(move |tree| {
					update_header_and_status(tree, &state_inner, None);
				});
			})
			.build(),
	);
	tree.set_anchor(spin, Some(Anchor::TopFill));
}

fn build_scene_sky_section(tree: &mut UiTree, parent: ObjectID, state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue) {
	let sky = state.lock().unwrap().scene.settings.sky.clone();
	let sec = insert_section(tree, parent, "Gökyüzü & IBL", true);

	let selected_mode = SKY_MODES.iter().position(|(m, _)| *m == sky.mode).unwrap_or(0);
	let mode_labels: Vec<&str> = SKY_MODES.iter().map(|(_, name)| *name).collect();
	{
		let state_m = Arc::clone(state);
		let tasks_m = tasks.clone();
		let cb_id = tree.insert_child(
			sec,
			ComboBox::builder()
				.title("Gökyüzü Modu")
				.items(mode_labels)
				.selected(selected_mode)
				.on_changed(move |sel: usize, _label: String| {
					{
						let mut guard = state_m.lock().unwrap();
						if let Some((mode, _)) = SKY_MODES.get(sel) {
							guard.scene.settings.sky.mode = *mode;
							guard.dirty = true;
							let sky = SkySettings::from(&guard.scene.settings.sky);
							guard.vp_ctrl.update_sky(sky);
						}
					}
					let state_inner = Arc::clone(&state_m);
					tasks_m.push_tree(move |tree| {
						update_header_and_status(tree, &state_inner, None);
					});
				})
				.build(),
		);
		tree.set_anchor(cb_id, Some(Anchor::TopFill));
	}

	insert_sky_float(
		tree,
		sec,
		"IBL Intensity",
		sky.ibl_intensity,
		0.0,
		10.0,
		0.05,
		Arc::clone(state),
		tasks.clone(),
		|s, v| s.ibl_intensity = v.max(0.0),
	);
	insert_sky_float(
		tree,
		sec,
		"Sky Intensity",
		sky.sky_intensity,
		0.0,
		10.0,
		0.05,
		Arc::clone(state),
		tasks.clone(),
		|s, v| s.sky_intensity = v.max(0.0),
	);
	insert_sky_float(
		tree,
		sec,
		"Rotation (°)",
		sky.rotation_deg,
		-360.0,
		360.0,
		5.0,
		Arc::clone(state),
		tasks.clone(),
		|s, v| s.rotation_deg = v,
	);

	{
		let state_s = Arc::clone(state);
		let tasks_s = tasks.clone();
		let sw = tree.insert_child(
			sec,
			Switch::builder()
				.text("Güneş Işığıyla Senkronize")
				.checked(sky.sync_with_directional_light)
				.on_changed(move |checked: bool| {
					{
						let mut guard = state_s.lock().unwrap();
						guard.scene.settings.sky.sync_with_directional_light = checked;
						guard.dirty = true;
						let sky = SkySettings::from(&guard.scene.settings.sky);
						guard.vp_ctrl.update_sky(sky);
					}
					let state_inner = Arc::clone(&state_s);
					tasks_s.push_tree(move |tree| {
						update_header_and_status(tree, &state_inner, None);
					});
				})
				.build(),
		);
		tree.set_anchor(sw, Some(Anchor::TopFill));
	}

	insert_sky_float(
		tree,
		sec,
		"Sun Elevation (°)",
		sky.sun_elevation_deg,
		-30.0,
		90.0,
		2.0,
		Arc::clone(state),
		tasks.clone(),
		|s, v| s.sun_elevation_deg = v.clamp(-30.0, 90.0),
	);
	insert_sky_float(
		tree,
		sec,
		"Sun Azimuth (°)",
		sky.sun_azimuth_deg,
		-180.0,
		180.0,
		5.0,
		Arc::clone(state),
		tasks.clone(),
		|s, v| s.sun_azimuth_deg = v,
	);
	insert_sky_float(
		tree,
		sec,
		"Sun Intensity",
		sky.sun_intensity,
		0.0,
		100.0,
		1.0,
		Arc::clone(state),
		tasks.clone(),
		|s, v| s.sun_intensity = v.max(0.0),
	);
	insert_sky_float(
		tree,
		sec,
		"Rayleigh Scale",
		sky.rayleigh_scale,
		0.05,
		4.0,
		0.05,
		Arc::clone(state),
		tasks.clone(),
		|s, v| s.rayleigh_scale = v.max(0.05),
	);
	insert_sky_float(
		tree,
		sec,
		"Mie Scale",
		sky.mie_scale,
		0.0,
		4.0,
		0.05,
		Arc::clone(state),
		tasks.clone(),
		|s, v| s.mie_scale = v.max(0.0),
	);

	{
		let state_h = Arc::clone(state);
		let tasks_h = tasks.clone();
		let edit_id = tree.insert_child(
			sec,
			Edit::builder()
				.title("HDRI Asset (.masset)")
				.text(sky.hdri_path)
				.on_changed(move |new_path: String| {
					{
						let mut guard = state_h.lock().unwrap();
						guard.scene.settings.sky.hdri_path = new_path;
						guard.dirty = true;
						let sky = SkySettings::from(&guard.scene.settings.sky);
						guard.vp_ctrl.update_sky(sky);
					}
					let state_inner = Arc::clone(&state_h);
					tasks_h.push_tree(move |tree| {
						update_header_and_status(tree, &state_inner, None);
					});
				})
				.build(),
		);
		tree.set_anchor(edit_id, Some(Anchor::TopFill));
	}

	{
		let state_rst = Arc::clone(state);
		let tasks_rst = tasks.clone();
		let btn = tree.insert_child(
			sec,
			Button::builder()
				.text("Gökyüzü & IBL Varsayılana Sıfırla")
				.font_size(12.0)
				.variant(ButtonVariant::Outlined)
				.on_click(move || {
					{
						let mut guard = state_rst.lock().unwrap();
						guard.scene.settings.sky = RawSkySettings::default();
						guard.dirty = true;
						let sky = SkySettings::from(&guard.scene.settings.sky);
						guard.vp_ctrl.update_sky(sky);
					}
					let state_inner = Arc::clone(&state_rst);
					let tasks_inner = tasks_rst.clone();
					tasks_rst.push_tree(move |tree| {
						update_header_and_status(tree, &state_inner, None);
						rebuild_inspector(tree, &state_inner, &tasks_inner);
					});
				})
				.build(),
		);
		tree.set_anchor(btn, Some(Anchor::TopFill));
	}
}
