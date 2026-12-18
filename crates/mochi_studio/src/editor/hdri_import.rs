// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::sync::{Arc, Mutex};

use mochi::rendering::{SkyMode, SkySettings};
use nimbus::core::{Anchor, ObjectID, TaskQueue, UiTree};
use nimbus::math::Color;
use nimbus::theme::{DColor, MonetRole};
use nimbus::ui::{Button, ButtonVariant, Dialog, HBox, Spacer, Text, VBox};

use super::console::push_console_log;
use super::inspector::rebuild_inspector;
use super::state::EditorState;
use super::viewport::update_header_and_status;


fn apply_hdri(state: &Arc<Mutex<EditorState>>, hdr_rel: &str) -> Result<String, String> {
	let hdr_rel = hdr_rel.trim_start_matches('/').to_string();
	let mut guard = state.lock().unwrap();
	if guard.editing_prefab() {
		return Err("Open a scene to apply an HDRI sky: prefabs have no scene settings".into());
	}
	guard.record_undo(format!("Apply HDRI: {hdr_rel}"));
	let path = hdr_rel.clone();
	guard.edit_environment(|sky: &mut SkySettings| {
		sky.mode = SkyMode::Hdri;
		sky.hdri_path = path;
	})?;
	Ok(hdr_rel)
}

pub fn open_hdri_import_dialog(tree: &mut UiTree, state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue, hdr_rel: String) {
	let Some(&root_id) = tree.roots.first() else {
		return;
	};

	let dialog_id_slot: Arc<Mutex<Option<ObjectID>>> = Arc::new(Mutex::new(None));
	let close_dialog = {
		let tasks = tasks.clone();
		let slot = Arc::clone(&dialog_id_slot);
		Arc::new(move || {
			if let Some(id) = slot.lock().unwrap().take() {
				tasks.push_tree(move |tree| {
					tree.remove(id);
					tree.needs_layout = true;
					tree.needs_redraw = true;
				});
			}
		})
	};

	let dlg = {
		let on_close = Arc::clone(&close_dialog);
		Dialog::builder()
			.title("HDRI Sky")
			.open(true)
			.closable(true)
			.close_on_backdrop(true)
			.width(460.0)
			.spacing(12.0)
			.padding(18.0)
			.on_close(move || on_close())
			.build()
	};
	let dlg_id = tree.insert_overlay(root_id, dlg);
	*dialog_id_slot.lock().unwrap() = Some(dlg_id);

	let body = tree.insert_child(dlg_id, VBox::builder().spacing(12.0).color(Color::TRANSPARENT).build());
	tree.set_anchor(body, Some(Anchor::TopFill));
	let msg = tree.insert_child(
		body,
		Text::builder()
			.text(format!("Use '{hdr_rel}' as the scene sky and image-based lighting?"))
			.font_size(13.0)
			.color(DColor::from(MonetRole::OnSurface))
			.build(),
	);
	tree.set_anchor(msg, Some(Anchor::TopFill));

	let actions = tree.insert_child(body, HBox::builder().spacing(8.0).color(Color::TRANSPARENT).build());
	tree.set_anchor(actions, Some(Anchor::TopFill));
	let spacer = tree.insert_child(actions, Spacer::default());
	tree.set_anchor(spacer, Some(Anchor::Fill));

	{
		let on_cancel = Arc::clone(&close_dialog);
		tree.insert_child(
			actions,
			Button::builder()
				.text("Cancel")
				.variant(ButtonVariant::Outlined)
				.on_click(move || on_cancel())
				.build(),
		);
	}
	{
		let on_done = Arc::clone(&close_dialog);
		let state = Arc::clone(state);
		let tasks = tasks.clone();
		tree.insert_child(
			actions,
			Button::builder()
				.text("Apply")
				.on_click(move || {
					let result = apply_hdri(&state, &hdr_rel);
					on_done();
					let st = Arc::clone(&state);
					let tk = tasks.clone();
					tasks.push_tree(move |tree| {
						let (level, msg) = match result {
							Ok(hdri) => ("INFO", format!("Applied HDRI sky: {hdri}")),
							Err(e) => ("ERROR", e),
						};
						rebuild_inspector(tree, &st, &tk);
						update_header_and_status(tree, &st, Some(msg.clone()));
						push_console_log(tree, &st, level, &msg);
					});
				})
				.build(),
		);
	}

	tree.needs_layout = true;
	tree.needs_redraw = true;
}

