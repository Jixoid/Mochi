// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use nimbus::core::{Anchor, ObjectID, UiTree};
use nimbus::ui::{Button, ButtonVariant, Card, HBox, Spacer, Text};

use crate::dnd::AssetKind;


pub struct AssetSlotConfig<'a> {
	pub label: &'a str,
	pub expected_kind: AssetKind,
	pub current_path: Option<&'a str>,
}

pub fn insert_asset_slot<FPing, FClear>(
	tree: &mut UiTree,
	parent: ObjectID,
	cfg: AssetSlotConfig<'_>,
	on_ping: FPing,
	on_clear: FClear,
) -> ObjectID
where
	FPing: Fn(String) + Send + Sync + 'static,
	FClear: Fn() + Send + Sync + 'static,
{
	let card_id = tree.insert_child(parent, Card::builder().paddings(6.0).build());
	tree.set_anchor(card_id, Some(Anchor::TopFill));

	let row = tree.insert_child(card_id, HBox::builder().spacing(6.0).build());
	tree.set_anchor(row, Some(Anchor::TopFill));

	let badge_text = format!("[{}]", cfg.expected_kind.badge());
	tree.insert_child(row, Text::builder().text(badge_text).font_size(11.0).build());

	let display = match cfg.current_path {
		Some(p) if !p.trim().is_empty() => format!("{}: {p}", cfg.label),
		_ => format!("{}: (Boş)", cfg.label),
	};
	tree.insert_child(row, Text::builder().text(display).font_size(12.0).build());
	let spacer_id = tree.insert_child(row, Spacer::default());
	tree.set_anchor(spacer_id, Some(Anchor::Fill));

	if let Some(path) = cfg.current_path.filter(|s| !s.trim().is_empty()) {
		let path_owned = path.to_string();
		let ping_btn = Button::builder()
			.text("Bul")
			.variant(ButtonVariant::Tonal)
			.on_click(move || on_ping(path_owned.clone()))
			.build();
		tree.insert_child(row, ping_btn);

		let clear_btn = Button::builder()
			.text("×")
			.variant(ButtonVariant::Outlined)
			.on_click(on_clear)
			.build();
		tree.insert_child(row, clear_btn);
	}

	card_id
}
