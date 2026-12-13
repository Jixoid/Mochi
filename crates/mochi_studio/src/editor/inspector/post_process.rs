// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use std::sync::{Arc, Mutex};

use mochi_files::mscene::{CustomPostProcessStageDesc, PostProcessInjection, PostProcessSettings, SkyMode, SkySettings, Tonemapper};
use mochi_files::mscene_raw::{RawPostProcessSettings, RawSkySettings};
use nimbus::core::{Anchor, ObjectID, TaskQueue, UiTree};
use nimbus::ui::{Button, ButtonVariant, ComboBox, Edit, FloatSpinBox, HBox, Switch};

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
	let pp = state.lock().unwrap().scene.settings.post_process.clone();
	let sec = insert_section(tree, parent, "HDR & Tonemapping", true);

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
				.text("Otomatik Pozlama")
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

	// Bloom section
	let bloom_sec = insert_section(tree, parent, "Bloom", false);
	{
		let state_b = Arc::clone(state);
		let tasks_b = tasks.clone();
		let sw = tree.insert_child(
			bloom_sec,
			Switch::builder()
				.text("Aktif")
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
	let ssao_sec = insert_section(tree, parent, "Ambient Occlusion", false);
	{
		let state_a = Arc::clone(state);
		let tasks_a = tasks.clone();
		let sw = tree.insert_child(
			ssao_sec,
			Switch::builder()
				.text("Aktif")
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

	// Motion Blur section (root)
	let mb_sec = insert_section(tree, parent, "Motion Blur", false);
	{
		let state_mb = Arc::clone(state);
		let tasks_mb = tasks.clone();
		let sw = tree.insert_child(
			mb_sec,
			Switch::builder()
				.text("Motion Blur Enabled")
				.checked(pp.motion_blur_enabled)
				.on_changed(move |checked: bool| {
					{
						let mut guard = state_mb.lock().unwrap();
						guard.scene.settings.post_process.motion_blur_enabled = checked;
						guard.dirty = true;
						let pp = PostProcessSettings::from(&guard.scene.settings.post_process);
						guard.vp_ctrl.update_post_process(pp);
					}
					let state_inner = Arc::clone(&state_mb);
					tasks_mb.push_tree(move |tree| {
						update_header_and_status(tree, &state_inner, None);
					});
				})
				.build(),
		);
		tree.set_anchor(sw, Some(Anchor::TopFill));
	}
	insert_pp_float(
		tree,
		mb_sec,
		"Motion Blur Intensity",
		pp.motion_blur_intensity,
		0.0,
		2.0,
		0.05,
		Arc::clone(state),
		tasks.clone(),
		|p, v| p.motion_blur_intensity = v.max(0.0),
	);

	// Depth of Field section (root)
	let dof_sec = insert_section(tree, parent, "Depth of Field", false);
	{
		let state_dof = Arc::clone(state);
		let tasks_dof = tasks.clone();
		let sw = tree.insert_child(
			dof_sec,
			Switch::builder()
				.text("DOF Enabled")
				.checked(pp.dof_enabled)
				.on_changed(move |checked: bool| {
					{
						let mut guard = state_dof.lock().unwrap();
						guard.scene.settings.post_process.dof_enabled = checked;
						guard.dirty = true;
						let pp = PostProcessSettings::from(&guard.scene.settings.post_process);
						guard.vp_ctrl.update_post_process(pp);
					}
					let state_inner = Arc::clone(&state_dof);
					tasks_dof.push_tree(move |tree| {
						update_header_and_status(tree, &state_inner, None);
					});
				})
				.build(),
		);
		tree.set_anchor(sw, Some(Anchor::TopFill));
	}
	insert_pp_float(
		tree,
		dof_sec,
		"Focus Distance",
		pp.dof_focus_distance,
		0.2,
		200.0,
		0.5,
		Arc::clone(state),
		tasks.clone(),
		|p, v| p.dof_focus_distance = v.max(0.1),
	);
	insert_pp_float(
		tree,
		dof_sec,
		"Aperture",
		pp.dof_aperture,
		0.0,
		2.0,
		0.02,
		Arc::clone(state),
		tasks.clone(),
		|p, v| p.dof_aperture = v.max(0.0),
	);
	insert_pp_float(
		tree,
		dof_sec,
		"Max Blur (px)",
		pp.dof_max_blur,
		0.0,
		32.0,
		0.5,
		Arc::clone(state),
		tasks.clone(),
		|p, v| p.dof_max_blur = v.max(0.0),
	);

	// Custom Post-Process Stages section (root)
	build_custom_post_process_stages_section(tree, parent, &pp, state, tasks);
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

pub fn build_scene_sky_section(tree: &mut UiTree, parent: ObjectID, state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue) {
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

const INJECTION_POINTS: [(PostProcessInjection, &str); 2] = [
	(PostProcessInjection::BeforeTonemap, "BeforeTonemap (HDR)"),
	(PostProcessInjection::AfterTonemap, "AfterTonemap (LDR)"),
];

fn apply_pp_edit<F>(state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue, rebuild: bool, edit: F)
where
	F: FnOnce(&mut RawPostProcessSettings),
{
	{
		let mut guard = state.lock().unwrap();
		edit(&mut guard.scene.settings.post_process);
		guard.dirty = true;
		let pp = PostProcessSettings::from(&guard.scene.settings.post_process);
		guard.vp_ctrl.update_post_process(pp);
	}
	let state_inner = Arc::clone(state);
	let tasks_inner = tasks.clone();
	tasks.push_tree(move |tree| {
		update_header_and_status(tree, &state_inner, None);
		if rebuild {
			rebuild_inspector(tree, &state_inner, &tasks_inner);
		}
	});
}

fn build_custom_post_process_stages_section(
	tree: &mut UiTree,
	parent: ObjectID,
	pp: &RawPostProcessSettings,
	state: &Arc<Mutex<EditorState>>,
	tasks: &TaskQueue,
) {
	let sec = insert_section(tree, parent, &format!("Custom Stages ({})", pp.custom_stages.len()), false);

	{
		let state_add = Arc::clone(state);
		let tasks_add = tasks.clone();
		let btn = tree.insert_child(
			sec,
			Button::builder()
				.text("+ Add Custom Stage")
				.font_size(12.0)
				.variant(ButtonVariant::Outlined)
				.on_click(move || {
					apply_pp_edit(&state_add, &tasks_add, true, |p| {
						let idx = p.custom_stages.len() + 1;
						p.custom_stages.push(CustomPostProcessStageDesc {
							name: format!("Custom Stage {idx}"),
							..Default::default()
						});
					});
				})
				.build(),
		);
		tree.set_anchor(btn, Some(Anchor::TopFill));
	}

	let stage_count = pp.custom_stages.len();
	for (idx, stage) in pp.custom_stages.iter().enumerate() {
		let item_sec = insert_section(tree, sec, &format!("#{idx}: {}", stage.name), false);

		{
			let state_sw = Arc::clone(state);
			let tasks_sw = tasks.clone();
			let sw = tree.insert_child(
				item_sec,
				Switch::builder()
					.text("Enabled")
					.checked(stage.enabled)
					.on_changed(move |checked: bool| {
						apply_pp_edit(&state_sw, &tasks_sw, false, |p| {
							if let Some(s) = p.custom_stages.get_mut(idx) {
								s.enabled = checked;
							}
						});
					})
					.build(),
			);
			tree.set_anchor(sw, Some(Anchor::TopFill));
		}

		insert_label(tree, item_sec, "Stage Name");
		{
			let state_n = Arc::clone(state);
			let tasks_n = tasks.clone();
			let ed = tree.insert_child(
				item_sec,
				Edit::builder()
					.text(&stage.name)
					.on_changed(move |val: String| {
						apply_pp_edit(&state_n, &tasks_n, false, |p| {
							if let Some(s) = p.custom_stages.get_mut(idx) {
								s.name = val;
							}
						});
					})
					.build(),
			);
			tree.set_anchor(ed, Some(Anchor::TopFill));
		}

		let sel_inj = INJECTION_POINTS.iter().position(|(i, _)| *i == stage.injection).unwrap_or(0);
		let inj_labels: Vec<&str> = INJECTION_POINTS.iter().map(|(_, lbl)| *lbl).collect();
		{
			let state_inj = Arc::clone(state);
			let tasks_inj = tasks.clone();
			let cb = tree.insert_child(
				item_sec,
				ComboBox::builder()
					.title("Injection")
					.items(inj_labels)
					.selected(sel_inj)
					.on_changed(move |sel: usize, _: String| {
						if let Some((inj, _)) = INJECTION_POINTS.get(sel) {
							apply_pp_edit(&state_inj, &tasks_inj, false, |p| {
								if let Some(s) = p.custom_stages.get_mut(idx) {
									s.injection = *inj;
								}
							});
						}
					})
					.build(),
			);
			tree.set_anchor(cb, Some(Anchor::TopFill));
		}

		insert_label(tree, item_sec, "Shader Asset (.masset / .masset.ron)");
		{
			let state_sh = Arc::clone(state);
			let tasks_sh = tasks.clone();
			let ed = tree.insert_child(
				item_sec,
				Edit::builder()
					.text(&stage.shader_asset)
					.on_changed(move |val: String| {
						apply_pp_edit(&state_sh, &tasks_sh, false, |p| {
							if let Some(s) = p.custom_stages.get_mut(idx) {
								s.shader_asset = val;
							}
						});
					})
					.build(),
			);
			tree.set_anchor(ed, Some(Anchor::TopFill));
		}

		for param_idx in 0..4 {
			insert_pp_float(
				tree,
				item_sec,
				&format!("Param {param_idx}"),
				stage.params[param_idx],
				-100.0,
				100.0,
				0.05,
				Arc::clone(state),
				tasks.clone(),
				move |p, v| {
					if let Some(s) = p.custom_stages.get_mut(idx) {
						s.params[param_idx] = v;
					}
				},
			);
		}

		let row = tree.insert_child(item_sec, HBox::builder().spacing(4.0).build());
		tree.set_anchor(row, Some(Anchor::TopFill));

		if idx > 0 {
			let state_up = Arc::clone(state);
			let tasks_up = tasks.clone();
			tree.insert_child(
				row,
				Button::builder()
					.text("Up")
					.font_size(11.0)
					.variant(ButtonVariant::Outlined)
					.on_click(move || {
						apply_pp_edit(&state_up, &tasks_up, true, |p| {
							if idx > 0 && idx < p.custom_stages.len() {
								p.custom_stages.swap(idx - 1, idx);
							}
						});
					})
					.build(),
			);
		}

		if idx + 1 < stage_count {
			let state_dn = Arc::clone(state);
			let tasks_dn = tasks.clone();
			tree.insert_child(
				row,
				Button::builder()
					.text("Down")
					.font_size(11.0)
					.variant(ButtonVariant::Outlined)
					.on_click(move || {
						apply_pp_edit(&state_dn, &tasks_dn, true, |p| {
							if idx + 1 < p.custom_stages.len() {
								p.custom_stages.swap(idx, idx + 1);
							}
						});
					})
					.build(),
			);
		}

		let state_rm = Arc::clone(state);
		let tasks_rm = tasks.clone();
		tree.insert_child(
			row,
			Button::builder()
				.text("Remove")
				.font_size(11.0)
				.variant(ButtonVariant::Outlined)
				.on_click(move || {
					apply_pp_edit(&state_rm, &tasks_rm, true, |p| {
						if idx < p.custom_stages.len() {
							p.custom_stages.remove(idx);
						}
					});
				})
				.build(),
		);
	}
}
