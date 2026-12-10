// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use std::sync::{Arc, Mutex};

use mochi_files::mscene::FogSettings;
use nimbus::core::{Anchor, ObjectID, PropertyValue, TaskQueue, UiTree};
use nimbus::ext::inspector::Vec3Edit;
use nimbus::ui::{Button, ButtonVariant, FloatSpinBox, Switch};

use super::super::state::EditorState;
use super::super::viewport::update_header_and_status;
use super::fields::{insert_label, insert_section};
use super::rebuild_inspector;


fn edit_fog(state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue, edit: impl FnOnce(&mut FogSettings)) {
	{
		let mut guard = state.lock().unwrap();
		edit(&mut guard.scene.settings.fog);
		guard.dirty = true;
		let fog = guard.scene.settings.fog;
		guard.vp_ctrl.update_fog(fog);
	}
	let state_inner = Arc::clone(state);
	tasks.push_tree(move |tree| {
		update_header_and_status(tree, &state_inner, None);
	});
}

#[allow(clippy::too_many_arguments)]
fn insert_fog_float<F>(
	tree: &mut UiTree,
	parent: ObjectID,
	label: &str,
	value: f32,
	min: f32,
	max: f32,
	step: f32,
	decimals: usize,
	state: &Arc<Mutex<EditorState>>,
	tasks: &TaskQueue,
	apply: F,
) where
	F: Fn(&mut FogSettings, f32) + Send + Sync + 'static,
{
	insert_label(tree, parent, label);
	let state = Arc::clone(state);
	let tasks = tasks.clone();
	let spin = tree.insert_child(
		parent,
		FloatSpinBox::builder()
			.value(value as f64)
			.min(min as f64)
			.max(max as f64)
			.step(step as f64)
			.decimals(decimals)
			.on_changed(move |v: f64| edit_fog(&state, &tasks, |f| apply(f, v as f32)))
			.build(),
	);
	tree.set_anchor(spin, Some(Anchor::TopFill));
}

fn insert_fog_switch<F>(
	tree: &mut UiTree,
	parent: ObjectID,
	label: &str,
	checked: bool,
	state: &Arc<Mutex<EditorState>>,
	tasks: &TaskQueue,
	apply: F,
) where
	F: Fn(&mut FogSettings, bool) + Send + Sync + 'static,
{
	let state = Arc::clone(state);
	let tasks = tasks.clone();
	let sw = tree.insert_child(
		parent,
		Switch::builder()
			.text(label)
			.checked(checked)
			.on_changed(move |v: bool| edit_fog(&state, &tasks, |f| apply(f, v)))
			.build(),
	);
	tree.set_anchor(sw, Some(Anchor::TopFill));
}

pub fn build_scene_fog_section(tree: &mut UiTree, parent: ObjectID, state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue) {
	let fog = state.lock().unwrap().scene.settings.fog;
	let sec = insert_section(tree, parent, "Yükseklik Sisi (Height Fog)", false);

	insert_fog_switch(tree, sec, "Sis Aktif", fog.enabled, state, tasks, |f, v| f.enabled = v);

	insert_label(tree, sec, "Renk (Linear RGB)");
	{
		let state_c = Arc::clone(state);
		let tasks_c = tasks.clone();
		let mut edit = Vec3Edit::new(fog.color)
			.with_step(0.01)
			.with_on_changed(move |args: &[PropertyValue]| {
				let (Some(r), Some(g), Some(b)) = (
					args.first().and_then(|v| v.as_f32()),
					args.get(1).and_then(|v| v.as_f32()),
					args.get(2).and_then(|v| v.as_f32()),
				) else {
					return;
				};
				edit_fog(&state_c, &tasks_c, |f| f.color = [r.max(0.0), g.max(0.0), b.max(0.0)]);
			});
		edit.default_values = FogSettings::default().color;
		edit.min = Some(0.0);
		let id = tree.insert_child(sec, edit);
		tree.set_anchor(id, Some(Anchor::TopFill));
	}

	insert_fog_float(tree, sec, "Yoğunluk", fog.density, 0.0, 1.0, 0.002, 4, state, tasks, |f, v| {
		f.density = v.max(0.0)
	});
	insert_fog_float(
		tree,
		sec,
		"Yükseklik Azalması",
		fog.height_falloff,
		0.0,
		5.0,
		0.01,
		3,
		state,
		tasks,
		|f, v| f.height_falloff = v.max(0.0),
	);
	insert_fog_float(
		tree,
		sec,
		"Taban Yüksekliği",
		fog.base_height,
		-1000.0,
		1000.0,
		0.5,
		2,
		state,
		tasks,
		|f, v| f.base_height = v,
	);
	insert_fog_float(
		tree,
		sec,
		"Başlangıç Mesafesi",
		fog.start_distance,
		0.0,
		10000.0,
		1.0,
		1,
		state,
		tasks,
		|f, v| f.start_distance = v.max(0.0),
	);
	insert_fog_float(
		tree,
		sec,
		"Maks. Opaklık",
		fog.max_opacity,
		0.0,
		1.0,
		0.05,
		2,
		state,
		tasks,
		|f, v| f.max_opacity = v.clamp(0.0, 1.0),
	);
	insert_fog_switch(tree, sec, "Gökyüzü Rengini Kullan", fog.use_sky_color, state, tasks, |f, v| {
		f.use_sky_color = v
	});
	insert_fog_float(
		tree,
		sec,
		"Güneş Saçılımı",
		fog.sun_scattering,
		0.0,
		4.0,
		0.05,
		2,
		state,
		tasks,
		|f, v| f.sun_scattering = v.max(0.0),
	);

	{
		let state_rst = Arc::clone(state);
		let tasks_rst = tasks.clone();
		let btn = tree.insert_child(
			sec,
			Button::builder()
				.text("Sisi Varsayılana Sıfırla")
				.font_size(12.0)
				.variant(ButtonVariant::Outlined)
				.on_click(move || {
					edit_fog(&state_rst, &tasks_rst, |f| *f = FogSettings::default());
					let state_inner = Arc::clone(&state_rst);
					let tasks_inner = tasks_rst.clone();
					tasks_rst.push_tree(move |tree| {
						rebuild_inspector(tree, &state_inner, &tasks_inner);
					});
				})
				.build(),
		);
		tree.set_anchor(btn, Some(Anchor::TopFill));
	}
}
