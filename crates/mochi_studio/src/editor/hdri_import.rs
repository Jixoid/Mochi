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

use mochi_files::mscene::{SkyMode, SkySettings};
use nimbus::core::{Anchor, ObjectID, TaskQueue, UiTree};
use nimbus::math::Color;
use nimbus::theme::{DColor, MonetRole};
use nimbus::ui::{Button, ButtonVariant, Dialog, HBox, Spacer, Text, VBox};

use super::console::push_console_log;
use super::inspector::rebuild_inspector;
use super::state::EditorState;
use super::viewport::update_header_and_status;


/// Creates `<stem>.masset.ron` next to the `.hdr` and returns the cooked asset path the sky references
pub fn ensure_hdri_asset(project_dir: &Path, hdr_rel: &str) -> Result<String, String> {
	let hdr_rel = hdr_rel.trim_start_matches('/');
	let hdr_path = project_dir.join(hdr_rel);
	let file_name = hdr_path
		.file_name()
		.and_then(|n| n.to_str())
		.ok_or_else(|| format!("Geçersiz HDR yolu: {hdr_rel}"))?;
	let stem = hdr_path.file_stem().and_then(|s| s.to_str()).unwrap_or("sky");

	let rel_dir = Path::new(hdr_rel)
		.parent()
		.map(|p| p.to_string_lossy().replace('\\', "/"))
		.unwrap_or_default();
	let asset_rel = if rel_dir.is_empty() {
		format!("{stem}.masset")
	} else {
		format!("{rel_dir}/{stem}.masset")
	};

	let ron_path = project_dir.join(format!("{asset_rel}.ron"));
	if !ron_path.exists() {
		let src = format!("RawAsset(\n\tname: \"{stem}\",\n\tsource: Hdri(\"{file_name}\"),\n)\n");
		std::fs::write(&ron_path, src).map_err(|e| format!("{} yazılamadı: {e}", ron_path.display()))?;
	}
	Ok(asset_rel)
}

fn apply_hdri(state: &Arc<Mutex<EditorState>>, hdr_rel: &str) -> Result<String, String> {
	let mut guard = state.lock().unwrap();
	let asset_rel = ensure_hdri_asset(&guard.entry.project_dir, hdr_rel)?;
	guard.record_undo(format!("HDRI Uygula: {asset_rel}"));
	guard.scene.settings.sky.mode = SkyMode::Hdri;
	guard.scene.settings.sky.hdri_path = asset_rel.clone();
	guard.dirty = true;
	let sky = SkySettings::from(&guard.scene.settings.sky);
	guard.vp_ctrl.update_sky(sky);
	Ok(asset_rel)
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
			.title("HDRI Gökyüzü")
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
			.text(format!(
				"'{hdr_rel}' için bir HDRI asset'i (.masset.ron) oluşturulup sahnenin gökyüzüne ve IBL'ine uygulansın mı?"
			))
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
				.text("İptal")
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
				.text("Oluştur ve Uygula")
				.on_click(move || {
					let result = apply_hdri(&state, &hdr_rel);
					on_done();
					let st = Arc::clone(&state);
					let tk = tasks.clone();
					tasks.push_tree(move |tree| match result {
						Ok(asset) => {
							let msg = format!("HDRI gökyüzü uygulandı: {asset}");
							super::asset_browser::populate_asset_browser(tree, &st);
							rebuild_inspector(tree, &st, &tk);
							update_header_and_status(tree, &st, Some(msg.clone()));
							push_console_log(tree, &st, "INFO", &msg);
						}
						Err(err) => push_console_log(tree, &st, "ERROR", &err),
					});
				})
				.build(),
		);
	}

	tree.needs_layout = true;
	tree.needs_redraw = true;
}


#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn hdri_asset_is_created_next_to_the_hdr_and_reused() {
		let dir = std::env::temp_dir().join(format!("mochi_hdri_import_{}", std::process::id()));
		std::fs::create_dir_all(dir.join("textures")).unwrap();
		std::fs::write(dir.join("textures/studio.hdr"), b"").unwrap();

		let asset = ensure_hdri_asset(&dir, "textures/studio.hdr").unwrap();
		assert_eq!(asset, "textures/studio.masset");
		let ron = std::fs::read_to_string(dir.join("textures/studio.masset.ron")).unwrap();
		assert!(ron.contains("Hdri(\"studio.hdr\")"));

		std::fs::write(dir.join("textures/studio.masset.ron"), "custom").unwrap();
		assert_eq!(ensure_hdri_asset(&dir, "textures/studio.hdr").unwrap(), "textures/studio.masset");
		assert_eq!(std::fs::read_to_string(dir.join("textures/studio.masset.ron")).unwrap(), "custom");

		let _ = std::fs::remove_dir_all(&dir);
	}
}
