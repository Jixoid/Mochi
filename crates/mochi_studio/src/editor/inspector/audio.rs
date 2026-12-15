// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::sync::{Arc, Mutex};

use mochi_files::mscene::{AudioAttenuation, AudioListenerDesc, AudioSourceDesc};
use mochi_files::mscene_raw::{RawComponent, RawEntity};
use nimbus::core::{ObjectID, TaskQueue, UiTree};

use super::super::state::EditorState;
use super::fields::{
	insert_combo_field, insert_file_drop_field, insert_float_field, insert_label, insert_remove_component_button, insert_section,
	insert_switch_field,
};


pub(super) fn build_audio_sections(
	tree: &mut UiTree,
	parent: ObjectID,
	entity: &RawEntity,
	state: &Arc<Mutex<EditorState>>,
	tasks: &TaskQueue,
) {
	if let Some(d) = entity.components.iter().find_map(RawComponent::to_audio_source_desc) {
		build_audio_source_section(tree, parent, &d, state, tasks);
	}
	if let Some(d) = entity.components.iter().find_map(RawComponent::to_audio_listener_desc) {
		build_audio_listener_section(tree, parent, &d, state, tasks);
	}
}


fn build_audio_source_section(
	tree: &mut UiTree,
	parent: ObjectID,
	d: &AudioSourceDesc,
	state: &Arc<Mutex<EditorState>>,
	tasks: &TaskQueue,
) {
	let sec = insert_section(tree, parent, "Ses Kaynağı", true);

	insert_file_drop_field(
		tree,
		sec,
		"Klip (.wav / .ogg / .flac / .mp3)",
		mochi_nimbus::AssetKind::Audio,
		d.clip.clone(),
		false,
		Arc::clone(state),
		tasks.clone(),
		|e, _, _, path| edit_source(e, |d| d.clip = path),
	);
	if d.clip.is_empty() {
		insert_label(tree, sec, "Klip seçilmedi: kaynak sessiz.");
	}

	let mut buses: Vec<String> = {
		let guard = state.lock().unwrap();
		guard
			.project_config
			.audio
			.resolve()
			.buses
			.into_iter()
			.map(|b| b.name)
			.collect()
	};
	if !buses.contains(&d.bus) {
		buses.push(d.bus.clone());
	}
	let bus_refs: Vec<&str> = buses.iter().map(String::as_str).collect();
	let selected = buses.iter().position(|b| *b == d.bus).unwrap_or(0);
	insert_combo_field(
		tree,
		sec,
		"Bus",
		&bus_refs,
		selected,
		false,
		Arc::clone(state),
		tasks.clone(),
		|e, _, _, label| edit_source(e, |d| d.bus = label),
	);

	let float = |tree: &mut UiTree, label: &str, value: f32, range: (f64, f64, f64), suffix: &str, set: fn(&mut AudioSourceDesc, f32)| {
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
			move |e, _, _, v| edit_source(e, |d| set(d, v)),
		);
	};
	let switch = |tree: &mut UiTree, label: &str, value: bool, set: fn(&mut AudioSourceDesc, bool)| {
		insert_switch_field(tree, sec, label, value, Arc::clone(state), tasks.clone(), move |e, _, _, v| {
			edit_source(e, |d| set(d, v))
		});
	};

	float(tree, "Ses Seviyesi", d.volume, (0.0, 4.0, 0.05), "", |d, v| d.volume = v.clamp(0.0, 4.0));
	float(tree, "Perde (Pitch)", d.pitch, (0.05, 8.0, 0.05), "", |d, v| d.pitch = v.clamp(0.05, 8.0));
	switch(tree, "Otomatik Başlat", d.autoplay, |d, v| d.autoplay = v);
	switch(tree, "Döngü", d.looping, |d, v| d.looping = v);
	switch(tree, "Akış (Streaming)", d.stream, |d, v| d.stream = v);
	switch(tree, "3D Konumsal", d.spatial, |d, v| d.spatial = v);

	let names: Vec<&str> = AudioAttenuation::ALL.iter().map(|a| a.name()).collect();
	insert_combo_field(
		tree,
		sec,
		"Mesafe Zayıflaması",
		&names,
		AudioAttenuation::ALL.iter().position(|a| *a == d.attenuation).unwrap_or(0),
		false,
		Arc::clone(state),
		tasks.clone(),
		|e, _, _, label| {
			if let Some(a) = AudioAttenuation::ALL.into_iter().find(|a| a.name() == label) {
				edit_source(e, |d| d.attenuation = a);
			}
		},
	);
	float(tree, "Min. Mesafe", d.min_distance, (0.0, 1000.0, 0.1), " m", |d, v| {
		d.min_distance = v.max(0.0);
		d.max_distance = d.max_distance.max(d.min_distance);
	});
	float(tree, "Maks. Mesafe", d.max_distance, (0.1, 10000.0, 1.0), " m", |d, v| {
		d.max_distance = v.max(d.min_distance);
	});
	float(tree, "Doppler", d.doppler, (0.0, 4.0, 0.1), "", |d, v| d.doppler = v.clamp(0.0, 4.0));

	insert_remove_component_button(tree, sec, "Ses Kaynağı", false, Arc::clone(state), tasks.clone(), |e| {
		e.components.retain(|c| !matches!(c, RawComponent::AudioSource { .. }));
	});
}


fn build_audio_listener_section(
	tree: &mut UiTree,
	parent: ObjectID,
	d: &AudioListenerDesc,
	state: &Arc<Mutex<EditorState>>,
	tasks: &TaskQueue,
) {
	let sec = insert_section(tree, parent, "Ses Dinleyici", true);
	insert_switch_field(tree, sec, "Aktif", d.active, Arc::clone(state), tasks.clone(), |e, _, _, v| {
		for c in &mut e.components {
			if let Some(mut d) = c.to_audio_listener_desc() {
				d.active = v;
				*c = RawComponent::from_audio_listener_desc(&d);
			}
		}
	});
	insert_label(tree, sec, "Aktif dinleyici yoksa aktif kamera dinler.");
	insert_remove_component_button(tree, sec, "Ses Dinleyici", false, Arc::clone(state), tasks.clone(), |e| {
		e.components.retain(|c| !matches!(c, RawComponent::AudioListener { .. }));
	});
}


fn edit_source(e: &mut RawEntity, f: impl FnOnce(&mut AudioSourceDesc)) {
	for c in &mut e.components {
		if let Some(mut d) = c.to_audio_source_desc() {
			f(&mut d);
			*c = RawComponent::from_audio_source_desc(&d);
			return;
		}
	}
}
