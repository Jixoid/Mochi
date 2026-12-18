// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::sync::{Arc, Mutex};

use mochi::audio::{BusDesc, BusEffect, EffectDesc, FilterKind, MASTER_BUS};
use mochi::project::ProjectConfig;
use nimbus::core::{Anchor, ObjectID, TaskQueue, UiTree};
use nimbus::math::Color;
use nimbus::theme::{DColor, MonetRole};
use nimbus::ui::{Button, ButtonVariant, ComboBox, Edit, FloatSpinBox, HBox, Switch, Text, VBox};

use super::state::clear_children;


const ADD_EFFECT_PLACEHOLDER: &str = "+ Add Effect…";


/// Bus layout editor for Project Settings; edits `draft.audio` and rebuilds itself on structural changes.
pub(super) fn build_audio_bus_section(tree: &mut UiTree, body: ObjectID, draft: &Arc<Mutex<ProjectConfig>>, tasks: &TaskQueue) {
	{
		let mut cfg = draft.lock().unwrap();
		cfg.audio.buses = cfg.audio.resolve().buses;
	}
	let container = tree.insert_child(body, VBox::builder().spacing(10.0).color(Color::TRANSPARENT).build());
	tree.set_anchor(container, Some(Anchor::TopFill));
	rebuild(tree, container, draft, tasks);
}


fn schedule_rebuild(container: ObjectID, draft: &Arc<Mutex<ProjectConfig>>, tasks: &TaskQueue) {
	let draft = Arc::clone(draft);
	let tasks_inner = tasks.clone();
	tasks.push_tree(move |tree| {
		rebuild(tree, container, &draft, &tasks_inner);
		tree.needs_layout = true;
		tree.needs_redraw = true;
	});
}

/// Applies `f` to the draft's bus list, then rebuilds the editor.
fn structural_edit(
	container: ObjectID,
	draft: &Arc<Mutex<ProjectConfig>>,
	tasks: &TaskQueue,
	f: impl FnOnce(&mut Vec<BusDesc>),
) {
	f(&mut draft.lock().unwrap().audio.buses);
	schedule_rebuild(container, draft, tasks);
}


fn rebuild(tree: &mut UiTree, container: ObjectID, draft: &Arc<Mutex<ProjectConfig>>, tasks: &TaskQueue) {
	clear_children(tree, container);
	let buses = draft.lock().unwrap().audio.buses.clone();

	for (i, bus) in buses.iter().enumerate() {
		build_bus_card(tree, container, i, bus, &buses, draft, tasks);
	}

	let draft_add = Arc::clone(draft);
	let tasks_add = tasks.clone();
	let add_id = tree.insert_child(
		container,
		Button::builder()
			.text("+ Add Bus")
			.variant(ButtonVariant::Outlined)
			.on_click(move || {
				structural_edit(container, &draft_add, &tasks_add, |buses| {
					let mut n = buses.len();
					let name = loop {
						let candidate = format!("Bus{n}");
						if !buses.iter().any(|b| b.name == candidate) {
							break candidate;
						}
						n += 1;
					};
					buses.push(BusDesc::new(name));
				});
			})
			.build(),
	);
	tree.set_anchor(add_id, Some(Anchor::TopFill));
}


fn build_bus_card(
	tree: &mut UiTree,
	container: ObjectID,
	i: usize,
	bus: &BusDesc,
	buses: &[BusDesc],
	draft: &Arc<Mutex<ProjectConfig>>,
	tasks: &TaskQueue,
) {
	let is_master = bus.name == MASTER_BUS;
	let card = tree.insert_child(
		container,
		VBox::builder()
			.spacing(6.0)
			.paddings(10.0)
			.color(DColor::from(MonetRole::SurfaceContainer))
			.build(),
	);
	tree.set_anchor(card, Some(Anchor::TopFill));

	let row = tree.insert_child(card, HBox::builder().spacing(8.0).color(Color::TRANSPARENT).build());
	tree.set_anchor(row, Some(Anchor::TopFill));

	if is_master {
		let id = tree.insert_child(
			row,
			Text::builder()
				.text(MASTER_BUS)
				.font_size(13.0)
				.color(DColor::from(MonetRole::Primary))
				.build(),
		);
		tree.set_anchor(id, Some(Anchor::Fill));
	} else {
		let draft_name = Arc::clone(draft);
		let id = tree.insert_child(
			row,
			Edit::builder()
				.title("Bus Name")
				.text(bus.name.clone())
				.on_changed(move |val: String| {
					let mut cfg = draft_name.lock().unwrap();
					let buses = &mut cfg.audio.buses;
					let new = val.trim().to_string();
					if new.is_empty() || new == MASTER_BUS || buses.iter().enumerate().any(|(j, b)| j != i && b.name == new) {
						return;
					}
					let old = std::mem::replace(&mut buses[i].name, new.clone());
					for b in buses.iter_mut() {
						if b.parent.as_deref() == Some(old.as_str()) {
							b.parent = Some(new.clone());
						}
					}
				})
				.build(),
		);
		tree.set_anchor(id, Some(Anchor::Fill));

		let parents: Vec<String> = buses.iter().filter(|b| b.name != bus.name).map(|b| b.name.clone()).collect();
		let current_parent = bus.parent.clone().unwrap_or_else(|| MASTER_BUS.to_string());
		let draft_parent = Arc::clone(draft);
		let id = tree.insert_child(
			row,
			ComboBox::builder()
				.title("Output")
				.items(parents.iter().map(String::as_str))
				.selected(parents.iter().position(|p| *p == current_parent).unwrap_or(0))
				.on_changed(move |_: usize, label: String| {
					if let Some(b) = draft_parent.lock().unwrap().audio.buses.get_mut(i) {
						b.parent = (label != MASTER_BUS).then_some(label);
					}
				})
				.build(),
		);
		tree.set_anchor(id, Some(Anchor::Fill));

		let draft_rm = Arc::clone(draft);
		let tasks_rm = tasks.clone();
		tree.insert_child(
			row,
			Button::builder()
				.text("Delete")
				.variant(ButtonVariant::Outlined)
				.on_click(move || {
					structural_edit(container, &draft_rm, &tasks_rm, |buses| {
						if i < buses.len() {
							let removed = buses.remove(i);
							for b in buses.iter_mut() {
								if b.parent.as_deref() == Some(removed.name.as_str()) {
									b.parent = None;
								}
							}
						}
					});
				})
				.build(),
		);
	}

	let row = tree.insert_child(card, HBox::builder().spacing(8.0).color(Color::TRANSPARENT).build());
	tree.set_anchor(row, Some(Anchor::TopFill));
	{
		let draft_vol = Arc::clone(draft);
		let id = tree.insert_child(
			row,
			FloatSpinBox::builder()
				.title("Volume")
				.value(bus.volume_db as f64)
				.range(-80.0, 24.0)
				.step(0.5)
				.decimals(1)
				.suffix(" dB")
				.on_changed(move |v: f64| {
					if let Some(b) = draft_vol.lock().unwrap().audio.buses.get_mut(i) {
						b.volume_db = v as f32;
					}
				})
				.build(),
		);
		tree.set_anchor(id, Some(Anchor::Fill));

		let draft_mute = Arc::clone(draft);
		tree.insert_child(
			row,
			Switch::builder()
				.text("Mute")
				.checked(bus.mute)
				.on_changed(move |v: bool| {
					if let Some(b) = draft_mute.lock().unwrap().audio.buses.get_mut(i) {
						b.mute = v;
					}
				})
				.build(),
		);
	}

	for (e, effect) in bus.effects.iter().enumerate() {
		build_effect(tree, card, container, i, e, effect, draft, tasks);
	}

	let items: Vec<&str> = std::iter::once(ADD_EFFECT_PLACEHOLDER)
		.chain(EffectDesc::KIND_NAMES)
		.collect();
	let draft_fx = Arc::clone(draft);
	let tasks_fx = tasks.clone();
	let id = tree.insert_child(
		card,
		ComboBox::builder()
			.title("Effects")
			.items(items)
			.selected(0)
			.on_changed(move |_: usize, label: String| {
				if let Some(effect) = EffectDesc::default_for(&label) {
					structural_edit(container, &draft_fx, &tasks_fx, |buses| {
						if let Some(b) = buses.get_mut(i) {
							b.effects.push(BusEffect::new(effect));
						}
					});
				}
			})
			.build(),
	);
	tree.set_anchor(id, Some(Anchor::TopFill));
}


fn edit_effect(draft: &Arc<Mutex<ProjectConfig>>, bus: usize, effect: usize, f: impl FnOnce(&mut BusEffect)) {
	if let Some(e) = draft
		.lock()
		.unwrap()
		.audio
		.buses
		.get_mut(bus)
		.and_then(|b| b.effects.get_mut(effect))
	{
		f(e);
	}
}

#[allow(clippy::too_many_arguments)]
fn build_effect(
	tree: &mut UiTree,
	card: ObjectID,
	container: ObjectID,
	bus: usize,
	index: usize,
	effect: &BusEffect,
	draft: &Arc<Mutex<ProjectConfig>>,
	tasks: &TaskQueue,
) {
	let fx = tree.insert_child(
		card,
		VBox::builder()
			.spacing(4.0)
			.paddings(8.0)
			.color(DColor::from(MonetRole::SurfaceContainerHigh))
			.build(),
	);
	tree.set_anchor(fx, Some(Anchor::TopFill));

	let header = tree.insert_child(fx, HBox::builder().spacing(8.0).color(Color::TRANSPARENT).build());
	tree.set_anchor(header, Some(Anchor::TopFill));
	let title = tree.insert_child(
		header,
		Text::builder()
			.text(format!("{}. {}", index + 1, effect.effect.kind_name()))
			.font_size(12.5)
			.build(),
	);
	tree.set_anchor(title, Some(Anchor::Fill));

	let draft_en = Arc::clone(draft);
	tree.insert_child(
		header,
		Switch::builder()
			.text("Enabled")
			.checked(effect.enabled)
			.on_changed(move |v: bool| edit_effect(&draft_en, bus, index, |e| e.enabled = v))
			.build(),
	);

	let draft_rm = Arc::clone(draft);
	let tasks_rm = tasks.clone();
	tree.insert_child(
		header,
		Button::builder()
			.text("Remove")
			.variant(ButtonVariant::Outlined)
			.on_click(move || {
				structural_edit(container, &draft_rm, &tasks_rm, |buses| {
					if let Some(b) = buses.get_mut(bus)
						&& index < b.effects.len()
					{
						b.effects.remove(index);
					}
				});
			})
			.build(),
	);

	if let EffectDesc::Filter { kind, .. } = effect.effect {
		let draft_kind = Arc::clone(draft);
		let id = tree.insert_child(
			fx,
			ComboBox::builder()
				.title("Filter Type")
				.items(FilterKind::ALL.iter().map(|k| k.name()))
				.selected(kind.index())
				.on_changed(move |idx: usize, _: String| {
					edit_effect(&draft_kind, bus, index, |e| {
						e.effect.set_param("kind", idx as f32);
					});
				})
				.build(),
		);
		tree.set_anchor(id, Some(Anchor::TopFill));
	}

	for p in effect.effect.params() {
		let draft_p = Arc::clone(draft);
		let name = p.name.clone();
		let mut builder = FloatSpinBox::builder()
			.title(p.name.as_str())
			.value(p.value as f64)
			.range(p.min as f64, p.max as f64)
			.step(p.step as f64)
			.decimals(2)
			.on_changed(move |v: f64| {
				edit_effect(&draft_p, bus, index, |e| {
					e.effect.set_param(&name, v as f32);
				});
			});
		if !p.suffix.is_empty() {
			builder = builder.suffix(p.suffix);
		}
		let id = tree.insert_child(fx, builder.build());
		tree.set_anchor(id, Some(Anchor::TopFill));
	}
}
