// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use std::sync::{Arc, Mutex};

use mochi_files::mscene::{PostProcessSettings, Tonemapper};
use mochi_files::mscene_raw::RawPostProcessSettings;
use nimbus::core::{Anchor, ObjectID, TaskQueue, UiTree};
use nimbus::ui::{ComboBox, FloatSpinBox, Switch};

use super::super::state::EditorState;
use super::super::viewport::update_header_and_status;
use super::fields::{insert_label, insert_section};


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

pub fn build_scene_post_process_section(
	tree: &mut UiTree,
	parent: ObjectID,
	state: &Arc<Mutex<EditorState>>,
	tasks: &TaskQueue,
) {
	let pp = state.lock().unwrap().scene.settings.post_process;
	let sec = insert_section(tree, parent, "HDR & Post-Processing", true);

	// Tonemapper selector
	let selected_tm = TONEMAPPERS
		.iter()
		.position(|(t, _)| *t == pp.tonemapper)
		.unwrap_or(0);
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
}
