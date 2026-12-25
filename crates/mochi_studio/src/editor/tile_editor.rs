// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın
//! The tilemap tab: painting with the tiles of a sprite sheet.


use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use mochi_files::msprite::SpriteSheet;
use mochi_files::mtilemap::cell_of;
use mochi_nimbus::{AssetKind, FileDropFieldConfig, insert_file_drop_field};
use mochi_paint::{Area, Grid, Pixels};
use nimbus::core::{Anchor, ObjectID, TaskQueue, UiTree};
use nimbus::math::Color;
use nimbus::ui::{Button, ButtonVariant, Choice, SplitView};

use crate::preview::{ImageView, Mark, Phase, Pointer, Previews};
use super::asset_tab::{FileEditor, open_tab, scroll_box};
use super::commands::refuse;
use super::inspector::fields::{insert_label, insert_section};
use super::inspector::reflect_ui::spin;
use super::pixel_editor::tool_buttons;
use super::state::{EditorState, clear_children};


const ACCENT: Color = Color::new(0.3, 0.75, 1.0, 1.0);

#[derive(Clone, Debug, PartialEq)]
struct Map {
	sheet: String,
	cells: Grid<u32>,
}

fn to_file(map: &Map) -> Result<Vec<u8>, String> {
	Ok(mochi_paint::map_text(&map.sheet, &map.cells).into_bytes())
}

type Editor = FileEditor<Map>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tool {
	Paint,
	Erase,
	Rect,
	Line,
	Fill,
	Pick,
}

const TOOLS: [(Tool, &str, &str); 6] = [
	(Tool::Paint, "Paint", "b"),
	(Tool::Erase, "Erase", "e"),
	(Tool::Rect, "Rectangle", "u"),
	(Tool::Line, "Line", "l"),
	(Tool::Fill, "Fill", "g"),
	(Tool::Pick, "Pick", "i"),
];

struct Stroke {
	start: [i32; 2],
	last: [i32; 2],
	base: Grid<u32>,
	erase: bool,
}

struct Brush {
	tool: Tool,
	/// What is painted: one tile or a block of them.
	stamp: Grid<u32>,
	stroke: Option<Stroke>,
	strokes: u32,
}

impl Brush {
	/// The tile of the stamp for a cell, when the stamp is repeated from `origin`.
	fn tile(&self, [x, y]: [i32; 2], origin: [i32; 2]) -> u32 {
		let [w, h] = [self.stamp.width() as i32, self.stamp.height() as i32];
		self.stamp.get([(x - origin[0]).rem_euclid(w), (y - origin[1]).rem_euclid(h)]).unwrap_or(0)
	}

	fn draw(&self, now: &Grid<u32>, stroke: &Stroke, to: [i32; 2]) -> Grid<u32> {
		// Any value that is no cell: it marks where the stamp goes.
		const MARK: u32 = u32::MAX;
		let mut out = if matches!(self.tool, Tool::Paint | Tool::Erase) { now.clone() } else { stroke.base.clone() };
		if stroke.erase || self.tool == Tool::Erase {
			match self.tool {
				Tool::Rect => out.rect(Area::new(stroke.start, to), true, 0),
				Tool::Fill => out.fill(to, false, 0),
				_ => out.line(stroke.last, to, 1, 0),
			}
			return out;
		}
		let origin = match self.tool {
			Tool::Rect => Area::new(stroke.start, to).min,
			_ => stroke.start,
		};
		match self.tool {
			Tool::Paint => {
				let step = [self.stamp.width() as i32, self.stamp.height() as i32];
				let snap = |v: i32, o: i32, s: i32| o + (v - o).div_euclid(s) * s;
				let mut path = Grid::<u32>::new(out.width(), out.height());
				path.line(stroke.last, to, 1, MARK);
				path.set(to, MARK);
				let mut at = Vec::new();
				path.each(path.all(), |[x, y], c| {
					if *c == MARK {
						at.push([snap(x, origin[0], step[0]), snap(y, origin[1], step[1])]);
					}
				});
				at.dedup();
				at.into_iter().for_each(|at| out.paste(&self.stamp, at, true));
				return out;
			}
			Tool::Rect => out.rect(Area::new(stroke.start, to), true, MARK),
			Tool::Line => out.line(stroke.start, to, 1, MARK),
			Tool::Fill => out.fill(to, false, MARK),
			Tool::Erase | Tool::Pick => {}
		}
		out.each(out.all(), |at, cell| {
			if *cell == MARK {
				*cell = self.tile(at, origin);
			}
		});
		out
	}
}

/// The sheet of the map and the last picture drawn with it.
#[derive(Default)]
struct Picture {
	path: String,
	sheet: Option<(SpriteSheet, Pixels)>,
	shown: Option<(Grid<u32>, Pixels)>,
}

pub fn open_tile_tab(tree: &mut UiTree, state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue, path: PathBuf) {
	let text = std::fs::read_to_string(&path).map_err(|e| e.to_string());
	let (sheet, cells) = match text.and_then(|t| mochi_paint::load_map(&t)) {
		Ok(map) => map,
		Err(e) => return refuse(state, tasks, format!("Cannot open {}: {e}", path.display())),
	};
	let Some(pane) = open_tab(tree, state, &path) else { return };
	let editor = Editor::new(state, tasks, pane, &path, Map { sheet, cells }, to_file);
	let stamp = Grid::from_cells(1, 1, vec![cell_of(0)]).unwrap_or_else(|| Grid::new(1, 1));
	let tab = TileTab {
		editor: editor.clone(),
		previews: state.lock().unwrap().previews.clone(),
		brush: Arc::new(Mutex::new(Brush { tool: Tool::Paint, stamp, stroke: None, strokes: 0 })),
		picture: Arc::default(),
		ids: Arc::default(),
	};
	let split = tree.insert_child(pane, SplitView::horizontal(340.0));
	tree.set_anchor(split, Some(Anchor::Fill));
	let (on_pointer, on_key, on_tiles) = (tab.clone(), tab.clone(), tab.clone());
	let map = tree.insert_child(split, ImageView::new(0.0).checkered().drawing(move |p| on_pointer.pointer(p), move |k| on_key.key(k)));
	let side = tree.insert_child(split, SplitView::vertical(330.0));
	let on_key = tab.clone();
	let tiles = tree.insert_child(side, ImageView::new(0.0).checkered().drawing(move |p| on_tiles.pick_tiles(p), move |k| on_key.key(k)));
	let panel = scroll_box(tree, side);
	*tab.ids.lock().unwrap() = Some((map, tiles, panel));
	editor.on_change(move |tree, value, all| {
		tab.show_map(tree, value);
		if all {
			tab.show_panel(tree, value);
		}
	});
	editor.refresh();
}

#[derive(Clone)]
struct TileTab {
	editor: Editor,
	previews: Previews,
	brush: Arc<Mutex<Brush>>,
	picture: Arc<Mutex<Picture>>,
	/// The map, the sheet and the panel.
	ids: Arc<Mutex<Option<(ObjectID, ObjectID, ObjectID)>>>,
}

impl TileTab {
	/// Turns a pixel of the sheet or of the map into a cell.
	fn cell(&self, [x, y]: [i32; 2], on_sheet: bool) -> Option<[i32; 2]> {
		let picture = self.picture.lock().unwrap();
		let grid = picture.sheet.as_ref()?.0.grid;
		let part = |v: i32, i: usize| {
			let (margin, spacing) = if on_sheet { (grid.margin[i], grid.spacing[i]) } else { (0, 0) };
			(v - margin as i32).div_euclid((grid.cell[i] + spacing) as i32)
		};
		Some([part(x, 0), part(y, 1)])
	}

	fn pointer(&self, p: Pointer) {
		let Some(at) = self.cell(p.at, false) else { return };
		let mut brush = self.brush.lock().unwrap();
		match p.phase {
			Phase::Down => {
				self.editor.take_commands();
				let base = self.editor.with(|m| m.cells.clone());
				brush.strokes += 1;
				brush.stroke = Some(Stroke { start: at, last: at, base, erase: p.right });
				self.apply(&mut brush, at);
			}
			Phase::Drag => self.apply(&mut brush, at),
			Phase::Up => {
				let Some(stroke) = brush.stroke.take() else { return };
				if brush.tool == Tool::Pick {
					brush.stamp = stroke.base.copy(Area::new(stroke.start, at));
					brush.tool = Tool::Paint;
					drop(brush);
					self.refresh_panel();
					return;
				}
			}
			Phase::Hover => {}
		}
		let area = match (&brush.stroke, brush.tool) {
			(Some(s), Tool::Rect | Tool::Pick) => Area::new(s.start, at),
			(_, Tool::Paint) => Area { min: at, max: [at[0] + brush.stamp.width() as i32 - 1, at[1] + brush.stamp.height() as i32 - 1] },
			_ => Area::new(at, at),
		};
		self.mark(area, false);
	}

	fn apply(&self, brush: &mut Brush, to: [i32; 2]) {
		let Some(mut stroke) = brush.stroke.take() else { return };
		if brush.tool != Tool::Pick && (to != stroke.last || to == stroke.start) {
			self.editor.edit(&format!("stroke {}", brush.strokes), |map| map.cells = brush.draw(&map.cells, &stroke, to));
		}
		stroke.last = to;
		brush.stroke = Some(stroke);
	}

	/// Frames cells of the map or of the sheet.
	fn mark(&self, area: Area, on_sheet: bool) {
		let picture = self.picture.lock().unwrap();
		let (Some((sheet, _)), Some((map, tiles, _))) = (&picture.sheet, *self.ids.lock().unwrap()) else { return };
		let grid = sheet.grid;
		let [columns, rows] = area.size();
		let part = |i: usize, first: i32, count: u32| {
			let (margin, spacing) = if on_sheet { (grid.margin[i], grid.spacing[i]) } else { (0, 0) };
			let step = (grid.cell[i] + spacing) as f32;
			(margin as f32 + first as f32 * step, count as f32 * step - spacing as f32)
		};
		let ((x, w), (y, h)) = (part(0, area.min[0], columns), part(1, area.min[1], rows));
		let mark = Mark::frame([x, y, w, h], ACCENT);
		let mark = if on_sheet { mark } else { mark.labelled(format!("{}, {}", area.min[0], area.min[1])) };
		let view = if on_sheet { tiles } else { map };
		self.editor.tasks.push_tree(move |tree| {
			if let Some(view) = tree.get_widget_mut::<ImageView>(view) {
				view.set_marks(vec![mark]);
			}
			tree.needs_redraw = true;
		});
	}

	/// Takes the tiles between the press and the pointer as the stamp.
	fn pick_tiles(&self, p: Pointer) {
		if p.phase == Phase::Hover {
			return;
		}
		let Some(at) = self.cell(p.at, true) else { return };
		let Some([columns, rows]) = self.picture.lock().unwrap().sheet.as_ref().map(|(s, i)| s.grid.count(i.width(), i.height())) else { return };
		let at = [at[0].clamp(0, columns as i32 - 1), at[1].clamp(0, rows as i32 - 1)];
		let area = {
			let mut brush = self.brush.lock().unwrap();
			if p.phase == Phase::Down {
				brush.stroke = Some(Stroke { start: at, last: at, base: Grid::new(1, 1), erase: false });
			}
			let Some(start) = brush.stroke.as_ref().map(|s| s.start) else { return };
			let area = Area::new(start, at);
			let [w, h] = area.size();
			let mut stamp = Grid::new(w, h);
			stamp.each(stamp.all(), |[x, y], cell| *cell = cell_of(((area.min[1] + y) as u32) * columns + (area.min[0] + x) as u32));
			brush.stamp = stamp;
			if matches!(brush.tool, Tool::Erase | Tool::Pick) {
				brush.tool = Tool::Paint;
			}
			if p.phase == Phase::Up {
				brush.stroke = None;
				self.refresh_panel();
			}
			area
		};
		self.mark(area, true);
	}

	fn key(&self, key: &str) -> bool {
		let mut brush = self.brush.lock().unwrap();
		if let Some((tool, ..)) = TOOLS.iter().find(|(_, _, k)| key.eq_ignore_ascii_case(k)) {
			brush.tool = *tool;
		} else {
			match key {
				"x" | "X" => brush.stamp = mochi_paint::flip_cells(&brush.stamp, false),
				"y" | "Y" => brush.stamp = mochi_paint::flip_cells(&brush.stamp, true),
				"r" | "R" if self.square() => brush.stamp = mochi_paint::turn_cells(&brush.stamp),
				_ => return false,
			}
		}
		drop(brush);
		self.refresh_panel();
		true
	}

	fn square(&self) -> bool {
		self.picture.lock().unwrap().sheet.as_ref().is_some_and(|(s, _)| s.grid.cell[0] == s.grid.cell[1])
	}

	fn show_map(&self, tree: &mut UiTree, map: &Map) {
		let Some((view, tiles, _)) = *self.ids.lock().unwrap() else { return };
		let mut picture = self.picture.lock().unwrap();
		if picture.path != map.sheet {
			*picture = Picture { path: map.sheet.clone(), ..Default::default() };
			let project = self.editor.project_dir();
			let load = || -> Result<(SpriteSheet, Pixels), String> {
				let text = std::fs::read_to_string(project.join(&map.sheet)).map_err(|e| format!("{}: {e}", map.sheet))?;
				let sheet: SpriteSheet = ron::from_str(&text).map_err(|e| format!("{}: {e}", map.sheet))?;
				if sheet.grid.cell.contains(&0) {
					return Err(format!("{} has no grid", map.sheet));
				}
				let image = mochi_paint::load(&project.join(&sheet.texture))?;
				Ok((sheet, image))
			};
			match load() {
				Ok((sheet, image)) => {
					self.previews.show_pixels(tiles, image.width(), image.height(), image.cells().as_flattened().to_vec(), true);
					if let Some(view) = tree.get_widget_mut::<ImageView>(tiles) {
						view.set_grid(Some([sheet.grid.cell, sheet.grid.margin, sheet.grid.spacing]));
					}
					if let Some(view) = tree.get_widget_mut::<ImageView>(view) {
						view.set_grid(Some([sheet.grid.cell, [0; 2], [0; 2]]));
					}
					picture.sheet = Some((sheet, image));
				}
				Err(e) => {
					for id in [view, tiles] {
						if let Some(view) = tree.get_widget_mut::<ImageView>(id) {
							view.hint = "Pick a sprite sheet with a grid".to_string();
						}
					}
					if !map.sheet.is_empty() {
						refuse(&self.editor.state, &self.editor.tasks, e);
					}
				}
			}
		}
		let Picture { sheet: Some((sheet, image)), shown, .. } = &mut *picture else { return };
		let old = shown.take();
		let new = mochi_paint::compose(&map.cells, image, &sheet.grid, old.as_ref().map(|(c, p)| (c, p.clone())));
		self.previews.show_pixels(view, new.width(), new.height(), new.cells().as_flattened().to_vec(), true);
		*shown = Some((map.cells.clone(), new));
	}

	fn refresh_panel(&self) {
		let this = self.clone();
		self.editor.tasks.push_tree(move |tree| this.show_panel(tree, &this.editor.get()));
	}

	fn show_panel(&self, tree: &mut UiTree, map: &Map) {
		let Some((_, _, panel)) = *self.ids.lock().unwrap() else { return };
		clear_children(tree, panel);
		let (tool, stamp) = {
			let brush = self.brush.lock().unwrap();
			(brush.tool, [brush.stamp.width(), brush.stamp.height()])
		};
		let section = insert_section(tree, panel, "Tool", true);
		let names = TOOLS.map(|(_, name, key)| format!("{name} ({})", key.to_uppercase()));
		let this = self.clone();
		tool_buttons(tree, section, &names, TOOLS.iter().position(|(t, ..)| *t == tool), move |i| _ = this.key(TOOLS[i].2));
		insert_label(tree, section, &format!("Stamp: {} x {} tiles. The right button erases.", stamp[0], stamp[1]));
		let mut turns = vec!["Flip X (X)".to_string(), "Flip Y (Y)".to_string()];
		if self.square() {
			turns.push("Turn (R)".to_string());
		}
		let this = self.clone();
		tool_buttons(tree, section, &turns, None, move |i| _ = this.key(["x", "y", "r"][i]));

		let section = insert_section(tree, panel, "Map", true);
		let project = self.editor.project_dir();
		let config = FileDropFieldConfig { label: "Sprite Sheet", expected_kind: AssetKind::SpriteSheet, current_path: &map.sheet, project_dir: Some(&project) };
		let editor = self.editor.clone();
		insert_file_drop_field(tree, section, config, move |sheet| editor.edit("", |m| m.sheet = sheet));
		let size = Arc::new(Mutex::new([map.cells.width(), map.cells.height()]));
		for (i, (label, value)) in [("Columns", map.cells.width()), ("Rows", map.cells.height())].into_iter().enumerate() {
			let size = Arc::clone(&size);
			spin(tree, section, label, f64::from(value), (1.0, 1024.0), 1.0, 0, move |v| size.lock().unwrap()[i] = v as u32);
		}
		insert_label(tree, section, "The corner that stays when the size changes:");
		let bottom = Arc::new(Mutex::new(false));
		let stays = Arc::clone(&bottom);
		tree.insert_child(section, Choice::builder().tabs(["Top Left", "Bottom Left"]).on_changed(move |i: i32, _: String| *stays.lock().unwrap() = i == 1).build());
		let editor = self.editor.clone();
		let resize = Button::builder().text("Resize").variant(ButtonVariant::Outlined).on_click(move || {
			let ([w, h], bottom) = (*size.lock().unwrap(), *bottom.lock().unwrap());
			editor.edit_all(|m| {
				let down = if bottom { h as i32 - m.cells.height() as i32 } else { 0 };
				m.cells = m.cells.resized(w, h, [0, down]);
			});
		});
		tree.insert_child(section, resize.build());
		tree.needs_layout = true;
		tree.needs_redraw = true;
	}
}


#[cfg(test)]
mod tests {
	use super::*;

	fn brush(tool: Tool) -> Brush {
		Brush { tool, stamp: Grid::from_cells(2, 1, vec![1, 2]).unwrap(), stroke: None, strokes: 0 }
	}

	fn drawn(tool: Tool, erase: bool, base: Vec<u32>, from: i32, to: i32) -> Vec<u32> {
		let base = Grid::from_cells(5, 1, base).unwrap();
		let stroke = Stroke { start: [from, 0], last: [from, 0], base: base.clone(), erase };
		brush(tool).draw(&base, &stroke, [to, 0]).cells().to_vec()
	}

	#[test]
	fn a_stamp_repeats_without_gaps() {
		assert_eq!(drawn(Tool::Paint, false, vec![0; 5], 1, 3), [0, 1, 2, 1, 2]);
		assert_eq!(drawn(Tool::Rect, false, vec![0; 5], 4, 2), [0, 0, 1, 2, 1]);
		assert_eq!(drawn(Tool::Fill, false, vec![0, 0, 7, 0, 0], 0, 0), [1, 2, 7, 0, 0]);
	}

	#[test]
	fn erasing_works_with_every_tool() {
		for tool in [Tool::Erase, Tool::Paint, Tool::Rect, Tool::Line] {
			assert_eq!(drawn(tool, true, vec![7; 5], 1, 3), [7, 0, 0, 0, 7], "{tool:?}");
		}
	}
}
