// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::sync::{Arc, Mutex};

use mochi_files::manimgraph::{AnimGraphDesc, AnimLayerBlend, AnimParamKind};
use mochi_files::mscene_raw::{RawComponent, RawEntity};
use nimbus::core::{ObjectID, TaskQueue, UiTree};

use super::super::state::EditorState;
use super::fields::{insert_file_drop_field, insert_label, insert_remove_component_button, insert_section};


pub(super) fn build_animator_section(
	tree: &mut UiTree,
	parent: ObjectID,
	entity: &RawEntity,
	state: &Arc<Mutex<EditorState>>,
	tasks: &TaskQueue,
) {
	let Some(graph) = entity.components.iter().find_map(|c| match c {
		RawComponent::Animator { graph } => Some(graph.clone()),
		_ => None,
	}) else {
		return;
	};
	let sec = insert_section(tree, parent, "Animator", true);

	insert_file_drop_field(
		tree,
		sec,
		"Animasyon Grafiği (.manimgraph.ron)",
		mochi_nimbus::AssetKind::Other,
		graph.clone(),
		false,
		Arc::clone(state),
		tasks.clone(),
		|e, _, _, path| {
			for c in &mut e.components {
				if let RawComponent::Animator { graph } = c {
					*graph = path.clone();
				}
			}
		},
	);

	if graph.is_empty() {
		insert_label(tree, sec, "Grafik seçilmedi.");
	} else {
		let project_dir = state.lock().unwrap().entry.project_dir.clone();
		for line in graph_summary(&project_dir.join(&graph)) {
			insert_label(tree, sec, &line);
		}
	}
	insert_label(tree, sec, "Animator, bu nesnenin skinned mesh'lerinde Animation Player'ın yerini alır.");

	insert_remove_component_button(tree, sec, "Animator", false, Arc::clone(state), tasks.clone(), |e| {
		e.components.retain(|c| !matches!(c, RawComponent::Animator { .. }));
	});
}


/// One line per parameter group and layer, or the validation error.
fn graph_summary(path: &std::path::Path) -> Vec<String> {
	let src = match std::fs::read_to_string(path) {
		Ok(s) => s,
		Err(e) => return vec![format!("Okunamadı: {e}")],
	};
	let desc = match AnimGraphDesc::from_ron_str(&src) {
		Ok(d) => d,
		Err(e) => return vec![format!("Hata: {e}")],
	};

	let mut lines = Vec::new();
	if !desc.parameters.is_empty() {
		let params: Vec<String> = desc
			.parameters
			.iter()
			.map(|p| {
				let kind = match p.kind {
					AnimParamKind::Float(_) => "Float",
					AnimParamKind::Int(_) => "Int",
					AnimParamKind::Bool(_) => "Bool",
					AnimParamKind::Trigger => "Trigger",
				};
				format!("{} ({kind})", p.name)
			})
			.collect();
		lines.push(format!("Parametreler: {}", params.join(", ")));
	}
	for (i, layer) in desc.layers.iter().enumerate() {
		let entry = if layer.entry.is_empty() { &layer.states[0].name } else { &layer.entry };
		let states: Vec<String> = layer
			.states
			.iter()
			.map(|s| if &s.name == entry { format!("{}*", s.name) } else { s.name.clone() })
			.collect();
		let blend = match layer.blend {
			AnimLayerBlend::Override => "",
			AnimLayerBlend::Additive => ", additive",
		};
		lines.push(format!(
			"Katman {i} \"{}\" (ağırlık {:.2}{blend}): {}",
			layer.name,
			layer.weight,
			states.join(", ")
		));
	}
	lines
}
