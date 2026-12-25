// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın
//! The sprite sheet tab: its grid, the clips that play in it, and what its tiles are.


use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use mochi_files::msprite::{SpriteClip, SpriteSheet, SpriteTile, TileShape};
use mochi_nimbus::{AssetKind, FileDropFieldConfig, insert_file_drop_field};
use nimbus::core::{Anchor, ObjectID, TaskQueue, UiTree};
use nimbus::math::Color;
use nimbus::ui::{Button, ButtonVariant, Check, ComboBox, Edit, HBox, SplitView};

use crate::preview::{Film, ImageView, Mark, Phase, Pointer, Previews};
use super::asset_tab::{FileEditor, open_tab, ron_file, scroll_box};
use super::commands::refuse;
use super::inspector::fields::{insert_label, insert_section};
use super::inspector::reflect_ui::spin;
use super::pixel_editor::tool_buttons;
use super::state::{EditorState, clear_children};


type Editor = FileEditor<SpriteSheet>;

const FRAME: Color = Color::new(1.0, 0.65, 0.2, 1.0);
const SOLID: Color = Color::new(0.3, 0.9, 0.45, 0.35);
const ONE_WAY: Color = Color::new(0.3, 0.7, 1.0, 0.45);

/// What a click on the sheet does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Mode {
	/// Adds the cell to the clip; the right button takes it out.
	#[default]
	Frames,
	/// Places the picked point of the clip.
	Points,
	/// Picks a tile.
	Tiles,
}

#[derive(Default)]
struct Picked {
	mode: Mode,
	clip: usize,
	point: String,
	tile: Option<u32>,
	/// Of the image, in pixels.
	size: [u32; 2],
	texture: String,
}

#[derive(Clone)]
struct SheetTab {
	editor: Editor,
	previews: Previews,
	picked: Arc<Mutex<Picked>>,
	/// The sheet, the playing clip and the panel.
	ids: Arc<Mutex<Option<[ObjectID; 3]>>>,
}

pub fn open_sheet_tab(tree: &mut UiTree, state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue, path: PathBuf) {
	let text = std::fs::read_to_string(&path).map_err(|e| e.to_string());
	let sheet: SpriteSheet = match text.and_then(|t| ron::from_str(&t).map_err(|e| e.to_string())) {
		Ok(sheet) => sheet,
		Err(e) => return refuse(state, tasks, format!("Cannot open {}: {e}", path.display())),
	};
	let Some(pane) = open_tab(tree, state, &path) else { return };
	let mode = if sheet.clips.is_empty() && !sheet.tiles.is_empty() { Mode::Tiles } else { Mode::Frames };
	let editor = Editor::new(state, tasks, pane, &path, sheet, |sheet| {
		if !sheet.texture.is_empty() {
			sheet.validate()?;
		}
		ron_file(sheet)
	});
	let tab = SheetTab {
		editor: editor.clone(),
		previews: state.lock().unwrap().previews.clone(),
		picked: Arc::new(Mutex::new(Picked { mode, ..Default::default() })),
		ids: Arc::default(),
	};
	let split = tree.insert_child(pane, SplitView::horizontal(340.0));
	tree.set_anchor(split, Some(Anchor::Fill));
	let on_pointer = tab.clone();
	let view = tree.insert_child(split, ImageView::new(0.0).checkered().drawing(move |p| on_pointer.pointer(p), |_| false));
	let side = tree.insert_child(split, SplitView::vertical(480.0));
	let film = tree.insert_child(side, ImageView::new(0.0));
	let panel = scroll_box(tree, side);
	*tab.ids.lock().unwrap() = Some([view, film, panel]);
	editor.on_change(move |tree, sheet, all| {
		tab.show_sheet(tree, sheet);
		if all {
			tab.show_panel(tree, sheet);
		}
	});
	editor.refresh();
}

/// The cell under a pixel, and the pixel in it.
fn cell_at(sheet: &SpriteSheet, size: [u32; 2], at: [i32; 2]) -> Option<(u32, [f32; 2])> {
	let grid = &sheet.grid;
	let count = grid.count(size[0], size[1]);
	let mut cell = [0u32; 2];
	let mut inside = [0.0f32; 2];
	for i in 0..2 {
		let from = at[i] - grid.margin[i] as i32;
		let step = (grid.cell[i] + grid.spacing[i]) as i32;
		if step == 0 || from < 0 || (from / step) as u32 >= count[i] || from % step >= grid.cell[i] as i32 {
			return None;
		}
		(cell[i], inside[i]) = ((from / step) as u32, (from % step) as f32);
	}
	Some((cell[1] * count[0] + cell[0], inside))
}

fn cell_rect(sheet: &SpriteSheet, size: [u32; 2], cell: u32) -> [f32; 4] {
	let grid = &sheet.grid;
	let columns = grid.count(size[0], size[1])[0].max(1);
	let at = [cell % columns, cell / columns];
	let from = [0, 1].map(|i| (grid.margin[i] + at[i] * (grid.cell[i] + grid.spacing[i])) as f32);
	[from[0], from[1], grid.cell[0] as f32, grid.cell[1] as f32]
}

/// Numbers in a text; `2-5` means 2, 3, 4 and 5.
fn parse_numbers(text: &str) -> Option<Vec<u32>> {
	let mut out = Vec::new();
	for word in text.split([',', ' ', ';']).filter(|w| !w.is_empty()) {
		match word.split_once('-') {
			Some((a, b)) => {
				let (a, b): (u32, u32) = (a.parse().ok()?, b.parse().ok()?);
				if b.abs_diff(a) > 4096 {
					return None;
				}
				if a <= b { out.extend(a..=b) } else { out.extend((b..=a).rev()) }
			}
			None => out.push(word.parse().ok()?),
		}
	}
	Some(out)
}

fn join(numbers: &[u32]) -> String {
	numbers.iter().map(u32::to_string).collect::<Vec<_>>().join(", ")
}

/// Keeps what belongs to single frames valid when their number changes.
fn set_frames(clip: &mut SpriteClip, frames: Vec<u32>) {
	let count = frames.len();
	for points in clip.points.values_mut().filter(|p| p.len() > 1) {
		let last = points.last().copied().unwrap_or_default();
		points.resize(count.max(1), last);
	}
	for at in clip.events.values_mut() {
		at.retain(|&f| (f as usize) < count);
	}
	clip.events.retain(|_, at| !at.is_empty());
	clip.frames = frames;
}

impl SheetTab {
	fn pointer(&self, p: Pointer) {
		if p.phase != Phase::Down {
			return;
		}
		self.editor.take_commands();
		let (mode, clip, point, size) = {
			let picked = self.picked.lock().unwrap();
			(picked.mode, picked.clip, picked.point.clone(), picked.size)
		};
		let Some((cell, inside)) = self.editor.with(|s| cell_at(s, size, p.at)) else { return };
		match mode {
			Mode::Frames => self.editor.edit_all(|sheet| {
				if sheet.clips.is_empty() {
					sheet.clips.push(SpriteClip { name: "idle".to_string(), ..Default::default() });
				}
				let Some(clip) = sheet.clips.get_mut(clip) else { return };
				let mut frames = clip.frames.clone();
				if !p.right {
					frames.push(cell);
				} else if let Some(i) = frames.iter().rposition(|f| *f == cell) {
					frames.remove(i);
				}
				clip.regions.clear();
				set_frames(clip, frames);
			}),
			Mode::Points if !point.is_empty() => self.editor.edit_all(|sheet| {
				let Some(clip) = sheet.clips.get_mut(clip) else { return };
				let count = clip.frames.len();
				let Some(places) = clip.points.get_mut(&point).filter(|_| clip.frames.contains(&cell)) else { return };
				if places.len() != count {
					let first = places.first().copied().unwrap_or_default();
					places.clear();
					places.resize(count, first);
				}
				for (place, _) in places.iter_mut().zip(&clip.frames).filter(|(_, f)| **f == cell) {
					*place = inside;
				}
			}),
			Mode::Points => {}
			Mode::Tiles => {
				self.picked.lock().unwrap().tile = Some(cell);
				self.editor.refresh();
			}
		}
	}

	fn show_sheet(&self, tree: &mut UiTree, sheet: &SpriteSheet) {
		let Some([view, film, _]) = *self.ids.lock().unwrap() else { return };
		let mut picked = self.picked.lock().unwrap();
		if picked.texture != sheet.texture {
			let path = self.editor.project_dir().join(&sheet.texture);
			picked.texture.clone_from(&sheet.texture);
			picked.size = image::image_dimensions(&path).map_or([0, 0], |(w, h)| [w, h]);
			for id in [view, film] {
				self.previews.show_image(id, path.clone(), true);
			}
		}
		let size = picked.size;
		let clip = sheet.clips.get(picked.clip);
		let marks = match picked.mode {
			Mode::Frames => clip.map(|c| frame_marks(sheet, size, c)).unwrap_or_default(),
			Mode::Points => clip.map(|c| point_marks(sheet, size, c, &picked.point)).unwrap_or_default(),
			Mode::Tiles => tile_marks(sheet, size, picked.tile),
		};
		if let Some(view) = tree.get_widget_mut::<ImageView>(view) {
			view.hint = "Pick an image for the sheet".to_string();
			view.set_grid(Some([sheet.grid.cell, sheet.grid.margin, sheet.grid.spacing]));
			view.set_marks(marks);
		}
		let regions = clip.and_then(|c| sheet.clip_regions(c, size[0], size[1]).ok()).filter(|r| !r.is_empty());
		if let Some(film) = tree.get_widget_mut::<ImageView>(film) {
			let started = film.film.as_ref().map_or_else(Instant::now, |f| f.started);
			film.film = regions.zip(clip).map(|(frames, c)| Film { frames, fps: c.fps, looping: c.looping, started });
		}
		tree.needs_redraw = true;
	}

	fn pick(&self, change: impl FnOnce(&mut Picked)) {
		change(&mut self.picked.lock().unwrap());
		self.editor.refresh();
	}

	fn show_panel(&self, tree: &mut UiTree, sheet: &SpriteSheet) {
		let Some([_, _, panel]) = *self.ids.lock().unwrap() else { return };
		clear_children(tree, panel);
		let (mode, clip, point, tile) = {
			let p = self.picked.lock().unwrap();
			(p.mode, p.clip, p.point.clone(), p.tile)
		};
		insert_label(tree, panel, "A click on the sheet:");
		let this = self.clone();
		let names = ["Adds a Frame", "Places a Point", "Picks a Tile"].map(String::from);
		let modes = [Mode::Frames, Mode::Points, Mode::Tiles];
		tool_buttons(tree, panel, &names, modes.iter().position(|m| *m == mode), move |i| this.pick(|p| p.mode = modes[i]));
		if mode == Mode::Tiles {
			self.tile_fields(tree, panel, sheet, tile);
		} else {
			self.clip_fields(tree, panel, sheet, clip, &point);
		}
		self.image_fields(tree, panel, sheet);
		tree.needs_layout = true;
		tree.needs_redraw = true;
	}

	/// Changes the picked clip.
	fn edit_clip(&self, field: &str, change: impl FnOnce(&mut SpriteClip)) {
		let i = self.picked.lock().unwrap().clip;
		self.editor.edit(field, |s| {
			if let Some(clip) = s.clips.get_mut(i) {
				change(clip);
			}
		});
	}

	fn clip_fields(&self, tree: &mut UiTree, panel: ObjectID, sheet: &SpriteSheet, index: usize, point: &str) {
		let section = insert_section(tree, panel, "Clips", true);
		if !sheet.clips.is_empty() {
			let this = self.clone();
			let list = ComboBox::builder()
				.title("Clip")
				.items(sheet.clips.iter().map(|c| c.name.clone()).collect::<Vec<_>>())
				.selected(index.min(sheet.clips.len() - 1))
				.on_changed(move |i: usize, _: String| this.pick(|p| p.clip = i));
			let list = tree.insert_child(section, list.build());
			tree.set_anchor(list, Some(Anchor::TopFill));
		}
		let this = self.clone();
		tool_buttons(tree, section, &["New", "Duplicate", "Remove"].map(String::from), None, move |i| {
			let at = this.picked.lock().unwrap().clip;
			let mut picked = at;
			this.editor.edit_all(|s| match i {
				2 if at < s.clips.len() => {
					s.clips.remove(at);
					picked = at.saturating_sub(1);
				}
				2 => {}
				_ => {
					let mut clip = s.clips.get(at).filter(|_| i == 1).cloned().unwrap_or_default();
					let stem = if i == 1 { clip.name.clone() } else { "clip".to_string() };
					clip.name = (1..).map(|n| format!("{stem}{n}")).find(|n| s.clips.iter().all(|c| c.name != *n)).unwrap_or(stem);
					s.clips.push(clip);
					picked = s.clips.len() - 1;
				}
			});
			this.pick(|p| p.clip = picked);
		});
		let Some(clip) = sheet.clips.get(index) else { return };

		let this = self.clone();
		text_field(tree, section, "Name", &clip.name, move |name| this.edit_clip("clip name", |c| c.name = name));
		let this = self.clone();
		text_field(tree, section, "Frames, such as 0-3, 5", &join(&clip.frames), move |text| {
			if let Some(frames) = parse_numbers(&text) {
				this.edit_clip("frames", |c| set_frames(c, frames));
			}
		});
		let this = self.clone();
		spin(tree, section, "Frames per Second", f64::from(clip.fps), (0.1, 120.0), 1.0, 1, move |v| this.edit_clip("fps", |c| c.fps = v as f32));
		let this = self.clone();
		let looping = Check::builder().text("Loop").checked(clip.looping).on_changed(move |on: bool| this.edit_clip("", |c| c.looping = on));
		tree.insert_child(section, looping.build());

		let section = insert_section(tree, panel, "Events for Scripts", !clip.events.is_empty());
		for (name, at) in &clip.events {
			let row = tree.insert_child(section, HBox::builder().spacing(4.0).color(Color::TRANSPARENT).build());
			tree.set_anchor(row, Some(Anchor::TopFill));
			let (this, key) = (self.clone(), name.clone());
			text_field(tree, row, &format!("{name}: frames of the clip"), &join(at), move |text| {
				if let Some(at) = parse_numbers(&text) {
					this.edit_clip("event", |c| {
						let count = c.frame_count() as u32;
						c.events.insert(key.clone(), at.into_iter().filter(|f| *f < count).collect());
					});
				}
			});
			let (this, key) = (self.clone(), name.clone());
			small_button(tree, row, "x", move || {
				this.edit_clip("", |c| _ = c.events.remove(&key));
				this.editor.refresh();
			});
		}
		let this = self.clone();
		text_enter(tree, section, "New event: name + Enter", move |name| {
			this.edit_clip("", |c| _ = c.events.entry(name).or_insert_with(|| vec![0]));
			this.editor.refresh();
		});

		let section = insert_section(tree, panel, "Points", !clip.points.is_empty());
		insert_label(tree, section, "Named pixels, such as a hand. Pick one and click on the frames.");
		let names: Vec<String> = clip.points.keys().cloned().collect();
		let (this, all) = (self.clone(), names.clone());
		tool_buttons(tree, section, &names, names.iter().position(|n| n == point), move |i| {
			this.pick(|p| (p.mode, p.point) = (Mode::Points, all[i].clone()));
		});
		let this = self.clone();
		text_enter(tree, section, "New point: name + Enter", move |name| {
			this.edit_clip("", |c| _ = c.points.entry(name.clone()).or_insert_with(|| vec![[0.0, 0.0]]));
			this.pick(|p| (p.mode, p.point) = (Mode::Points, name));
		});
		if clip.points.contains_key(point) {
			let (this, name) = (self.clone(), point.to_string());
			small_button(tree, section, &format!("Remove {point}"), move || {
				this.edit_clip("", |c| _ = c.points.remove(&name));
				this.editor.refresh();
			});
		}
	}

	fn tile_fields(&self, tree: &mut UiTree, panel: ObjectID, sheet: &SpriteSheet, tile: Option<u32>) {
		let section = insert_section(tree, panel, "Tile", true);
		let Some(id) = tile else { return insert_label(tree, section, "Click on a tile of the sheet.") };
		let value = sheet.tiles.get(&id).cloned().unwrap_or_default();
		insert_label(tree, section, &format!("Tile {id}. What characters and bodies meet in a tilemap:"));
		let [w, h] = sheet.grid.cell;
		let edit = {
			let this = self.clone();
			move |all: bool, change: &dyn Fn(&mut SpriteTile)| {
				let apply = |s: &mut SpriteSheet| {
					let mut tile = s.tiles.get(&id).cloned().unwrap_or_default();
					change(&mut tile);
					if tile == SpriteTile::default() { _ = s.tiles.remove(&id) } else { _ = s.tiles.insert(id, tile) }
				};
				if all { this.editor.edit_all(apply) } else { this.editor.edit("tile", apply) }
			}
		};
		let slope = |a, b, c| TileShape::Polygon(vec![a, b, c]);
		let (r, d) = (w as f32, h as f32);
		let shapes = [
			("Empty", TileShape::Empty),
			("Full", TileShape::Full),
			("Box", TileShape::Box([0, 0, w, h.div_ceil(2)])),
			("Slope Up", slope([0.0, d], [r, 0.0], [r, d])),
			("Slope Down", slope([0.0, 0.0], [r, d], [0.0, d])),
		];
		let current = shapes.iter().position(|(_, s)| *s == value.shape || matches!((s, &value.shape), (TileShape::Box(_), TileShape::Box(_))));
		let set = edit.clone();
		tool_buttons(tree, section, &shapes.each_ref().map(|(n, _)| n.to_string()), current, move |i| set(true, &|t| t.shape = shapes[i].1.clone()));
		if let TileShape::Box(b) = value.shape {
			for (i, label) in ["Left", "Top", "Width", "Height"].into_iter().enumerate() {
				let set = edit.clone();
				let most = [w, h, w, h][i];
				spin(tree, section, label, f64::from(b[i]), (0.0, f64::from(most)), 1.0, 0, move |v| {
					set(false, &|t| {
						if let TileShape::Box(b) = &mut t.shape {
							b[i] = v as u32;
							(b[0], b[1]) = (b[0].min(w - 1), b[1].min(h - 1));
							(b[2], b[3]) = (b[2].clamp(1, w - b[0]), b[3].clamp(1, h - b[1]));
						}
					});
				});
			}
		}
		if let TileShape::Polygon(points) = &value.shape {
			let text = points.iter().map(|p| format!("{} {}", p[0], p[1])).collect::<Vec<_>>().join(", ");
			let set = edit.clone();
			text_field(tree, section, "Corners in pixels: x y, x y, ...", &text, move |text| {
				let corner = |c: &str| {
					let mut numbers = c.split_whitespace().map(str::parse::<f32>);
					Some([numbers.next()?.ok()?, numbers.next()?.ok()?])
				};
				if let Some(points) = text.split(',').map(corner).collect::<Option<Vec<_>>>().filter(|p| p.len() > 2) {
					set(false, &|t| t.shape = TileShape::Polygon(points.clone()));
				}
			});
		}
		let set = edit.clone();
		let one_way = Check::builder().text("One Way: jumped through from below").checked(value.one_way);
		tree.insert_child(section, one_way.on_changed(move |on: bool| set(false, &|t| t.one_way = on)).build());
		text_field(tree, section, "Tags for scripts: ladder, wood", &value.tags.join(", "), move |text| {
			let tags: Vec<String> = text.split(',').map(str::trim).filter(|t| !t.is_empty()).map(String::from).collect();
			edit(false, &|t| t.tags.clone_from(&tags));
		});
	}

	fn image_fields(&self, tree: &mut UiTree, panel: ObjectID, sheet: &SpriteSheet) {
		let section = insert_section(tree, panel, "Grid", sheet.grid.cell.contains(&0));
		type Pair = fn(&mut SpriteSheet) -> &mut [u32; 2];
		let pairs: [(&str, &str, Pair); 3] =
			[("Cell Width", "Cell Height", |s| &mut s.grid.cell), ("Margin X", "Margin Y", |s| &mut s.grid.margin), ("Spacing X", "Spacing Y", |s| &mut s.grid.spacing)];
		for (x, y, pair) in pairs {
			let row = tree.insert_child(section, HBox::builder().spacing(4.0).color(Color::TRANSPARENT).build());
			tree.set_anchor(row, Some(Anchor::TopFill));
			let now = *pair(&mut sheet.clone());
			for (i, label) in [x, y].into_iter().enumerate() {
				let editor = self.editor.clone();
				let field = nimbus::ui::FloatSpinBox::builder().title(label).value(f64::from(now[i])).range(0.0, 4096.0).step(1.0).decimals(0);
				let field = tree.insert_child(row, field.on_changed(move |v: f64| editor.edit(label, |s| pair(s)[i] = v as u32)).build());
				tree.set_anchor(field, Some(Anchor::Fill));
			}
		}
		let section = insert_section(tree, panel, "Images", sheet.texture.is_empty());
		let project = self.editor.project_dir();
		type Slot = fn(&mut SpriteSheet) -> &mut String;
		let slots: [(&str, Slot); 4] = [
			("Image", |s| &mut s.texture),
			("Normal Map", |s| &mut s.normal_map),
			("Surface Map", |s| &mut s.surface_map),
			("Emissive Map", |s| &mut s.emissive_map),
		];
		for (label, slot) in slots {
			let current = slot(&mut sheet.clone()).clone();
			let config = FileDropFieldConfig { label, expected_kind: AssetKind::Texture, current_path: &current, project_dir: Some(&project) };
			let editor = self.editor.clone();
			insert_file_drop_field(tree, section, config, move |path| editor.edit("", |s| *slot(s) = path));
		}
		if !sheet.texture.is_empty() {
			let (editor, texture) = (self.editor.clone(), sheet.texture.clone());
			small_button(tree, section, "Draw on the Image", move || super::files::open_file(&editor.state, &editor.tasks, &texture));
		}
	}
}

pub fn text_field(tree: &mut UiTree, parent: ObjectID, title: &str, text: &str, on_changed: impl Fn(String) + Send + Sync + 'static) {
	let id = tree.insert_child(parent, Edit::builder().title(title).text(text).on_changed(on_changed).build());
	tree.set_anchor(id, Some(if parent_is_row(tree, parent) { Anchor::Fill } else { Anchor::TopFill }));
}

fn parent_is_row(tree: &UiTree, parent: ObjectID) -> bool {
	tree.get_widget::<HBox>(parent).is_some()
}

/// A field that gives its text when Enter is pressed.
pub fn text_enter(tree: &mut UiTree, parent: ObjectID, hint: &str, on_enter: impl Fn(String) + Send + Sync + 'static) {
	let field = Edit::builder().placeholder(hint).on_enter(move |text: String| {
		let text = text.trim();
		if !text.is_empty() {
			on_enter(text.to_string());
		}
	});
	let id = tree.insert_child(parent, field.build());
	tree.set_anchor(id, Some(Anchor::TopFill));
}

pub fn small_button(tree: &mut UiTree, parent: ObjectID, text: &str, on_click: impl Fn() + Send + Sync + 'static) {
	tree.insert_child(parent, Button::builder().text(text).font_size(11.5).variant(ButtonVariant::Outlined).on_click(on_click).build());
}

fn frame_marks(sheet: &SpriteSheet, size: [u32; 2], clip: &SpriteClip) -> Vec<Mark> {
	let mut marks: Vec<(u32, String)> = Vec::new();
	for (i, &cell) in clip.frames.iter().enumerate() {
		match marks.iter_mut().find(|(c, _)| *c == cell) {
			Some((_, label)) => *label += &format!(", {i}"),
			None => marks.push((cell, i.to_string())),
		}
	}
	marks.into_iter().map(|(cell, label)| Mark::frame(cell_rect(sheet, size, cell), FRAME).labelled(label)).collect()
}

fn point_marks(sheet: &SpriteSheet, size: [u32; 2], clip: &SpriteClip, picked: &str) -> Vec<Mark> {
	let mut marks = frame_marks(sheet, size, clip);
	for (name, places) in &clip.points {
		let color = if name == picked { Color::new(0.3, 1.0, 1.0, 0.9) } else { Color::new(1.0, 1.0, 1.0, 0.5) };
		for (i, &cell) in clip.frames.iter().enumerate() {
			let Some([x, y]) = places.get(i).or(places.first()) else { continue };
			let [cx, cy, ..] = cell_rect(sheet, size, cell);
			marks.push(Mark::area([cx + x, cy + y, 1.0, 1.0], color));
		}
	}
	marks
}

fn tile_marks(sheet: &SpriteSheet, size: [u32; 2], picked: Option<u32>) -> Vec<Mark> {
	let mut marks = Vec::new();
	for (&id, tile) in &sheet.tiles {
		let [x, y, w, h] = cell_rect(sheet, size, id);
		let color = if tile.one_way { ONE_WAY } else { SOLID };
		match &tile.shape {
			TileShape::Empty => {}
			TileShape::Full => marks.push(Mark::area([x, y, w, h], color)),
			TileShape::Box([bx, by, bw, bh]) => marks.push(Mark::area([x + *bx as f32, y + *by as f32, *bw as f32, *bh as f32], color)),
			TileShape::Polygon(points) => {
				for row in 0..h as u32 {
					let middle = row as f32 + 0.5;
					let cut = points.iter().zip(points.iter().cycle().skip(1)).filter(|(a, b)| (a[1] <= middle) != (b[1] <= middle));
					let at: Vec<f32> = cut.map(|(a, b)| a[0] + (middle - a[1]) / (b[1] - a[1]) * (b[0] - a[0])).collect();
					if let [a, b] = at[..] {
						marks.push(Mark::area([x + a.min(b), y + row as f32, (a - b).abs(), 1.0], color));
					}
				}
			}
		}
	}
	marks.extend(picked.map(|id| Mark::frame(cell_rect(sheet, size, id), FRAME).labelled(id.to_string())));
	marks
}


#[cfg(test)]
mod tests {
	use super::*;
	use mochi_files::msprite::SpriteGrid;

	#[test]
	fn cells_are_found_between_margins_and_spacing() {
		let sheet = SpriteSheet { grid: SpriteGrid { cell: [8, 8], margin: [2, 0], spacing: [1, 0] }, ..Default::default() };
		let size = [28, 16];
		assert_eq!(cell_at(&sheet, size, [1, 0]), None);
		assert_eq!(cell_at(&sheet, size, [2, 0]), Some((0, [0.0, 0.0])));
		assert_eq!(cell_at(&sheet, size, [10, 0]), None);
		assert_eq!(cell_at(&sheet, size, [12, 9]), Some((4, [1.0, 1.0])));
		assert_eq!(cell_rect(&sheet, size, 4), [11.0, 8.0, 8.0, 8.0]);
	}

	#[test]
	fn frame_numbers_may_be_ranges() {
		assert_eq!(parse_numbers("0-3, 5 2-1"), Some(vec![0, 1, 2, 3, 5, 2, 1]));
		assert_eq!((parse_numbers("a"), parse_numbers("0-99999")), (None, None));
	}

	#[test]
	fn a_clip_stays_valid_when_frames_are_taken_out() {
		let mut clip = SpriteClip { name: "walk".into(), frames: vec![0, 1, 2], ..Default::default() };
		clip.points.insert("hand".into(), vec![[1.0, 1.0]; 3]);
		clip.events.insert("step".into(), vec![0, 2]);
		set_frames(&mut clip, vec![0, 1]);
		let grid = SpriteGrid { cell: [8, 8], ..Default::default() };
		SpriteSheet { texture: "a.png".into(), grid, clips: vec![clip], ..Default::default() }.validate().unwrap();
	}
}
