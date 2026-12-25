// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın
//! The image tab: drawing pixels, for textures, sprites and their maps.


use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use mochi_files::msprite::SpriteSheet;
use mochi_nimbus::{ColorValue, Swatches, insert_color_picker};
use mochi_paint::{Area, Color, Pixels, Turn};
use nimbus::core::{Anchor, ObjectID, TaskQueue, UiTree};
use nimbus::math::Color as UiColor;
use nimbus::ui::{Button, ButtonVariant, Check, Flow, SplitView};

use crate::preview::{ImageView, Mark, Phase, Pointer};
use super::asset_tab::{FileEditor, open_tab, scroll_box};
use super::commands::refuse;
use super::inspector::fields::{insert_label, insert_section};
use super::inspector::reflect_ui::spin;
use super::prompt::{Prompt, open_prompt};
use super::state::{EditorState, clear_children};


type Editor = FileEditor<Pixels>;

static CLIPBOARD: Mutex<Option<Pixels>> = Mutex::new(None);

const SELECTION: UiColor = UiColor::new(0.3, 0.75, 1.0, 1.0);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tool {
	Pencil,
	Eraser,
	Line,
	Rect,
	Ellipse,
	Fill,
	Pick,
	Select,
}

const TOOLS: [(Tool, &str, &str); 8] = [
	(Tool::Pencil, "Pencil", "b"),
	(Tool::Eraser, "Eraser", "e"),
	(Tool::Line, "Line", "l"),
	(Tool::Rect, "Rectangle", "r"),
	(Tool::Ellipse, "Ellipse", "o"),
	(Tool::Fill, "Fill", "g"),
	(Tool::Pick, "Pick Color", "i"),
	(Tool::Select, "Select", "s"),
];

/// From the press of a button to its release.
struct Stroke {
	start: [i32; 2],
	last: [i32; 2],
	base: Pixels,
	color: Color,
	/// The selected part, when it is moved.
	lifted: Option<(Area, Pixels)>,
}

struct Brush {
	tool: Tool,
	color: Color,
	size: u32,
	filled: bool,
	/// Draws the same on the other side of the image, or of the cell of the sheet.
	mirror: bool,
	cell: Option<[u32; 2]>,
	selection: Option<Area>,
	stroke: Option<Stroke>,
	strokes: u32,
}

impl Brush {
	fn new(cell: Option<[u32; 2]>) -> Self {
		let color = [255, 255, 255, 255];
		Self { tool: Tool::Pencil, color, size: 1, filled: false, mirror: false, cell, selection: None, stroke: None, strokes: 0 }
	}

	fn mirrored(&self, pixels: &Pixels, [x, y]: [i32; 2]) -> [i32; 2] {
		let width = self.cell.map_or(pixels.width(), |c| c[0]) as i32;
		let start = x.div_euclid(width) * width;
		[start + width - 1 - (x - start), y]
	}

	/// The image while the pointer is at `to`.
	fn draw(&self, now: &Pixels, stroke: &Stroke, to: [i32; 2]) -> Pixels {
		let base = &stroke.base;
		if let Some((area, part)) = &stroke.lifted {
			let mut out = base.clone();
			out.rect(*area, true, [0; 4]);
			out.paste(part, [area.min[0] + to[0] - stroke.start[0], area.min[1] + to[1] - stroke.start[1]], true);
			return out;
		}
		let freehand = matches!(self.tool, Tool::Pencil | Tool::Eraser);
		let mut out = if freehand { now.clone() } else { base.clone() };
		let sides = if self.mirror { 2 } else { 1 };
		for side in 0..sides {
			let at = |p: [i32; 2]| if side == 1 { self.mirrored(base, p) } else { p };
			let (a, b, last) = (at(stroke.start), at(to), at(stroke.last));
			match self.tool {
				Tool::Pencil | Tool::Eraser => out.line(last, b, self.size, stroke.color),
				Tool::Line => out.line(a, b, self.size, stroke.color),
				Tool::Rect => out.rect(Area::new(a, b), self.filled, stroke.color),
				Tool::Ellipse => out.ellipse(Area::new(a, b), self.filled, stroke.color),
				Tool::Fill => out.fill(b, false, stroke.color),
				Tool::Pick | Tool::Select => {}
			}
		}
		if let Some(area) = self.selection {
			let inside = out.copy(area);
			out = base.clone();
			out.paste(&inside, area.min, false);
		}
		out
	}
}

pub fn open_pixel_tab(tree: &mut UiTree, state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue, path: PathBuf) {
	let pixels = match mochi_paint::load(&path) {
		Ok(pixels) => pixels,
		Err(e) => return refuse(state, tasks, format!("Cannot open {}: {e}", path.display())),
	};
	let Some(pane) = open_tab(tree, state, &path) else { return };
	let editor = Editor::new(state, tasks, pane, &path, pixels, mochi_paint::save_bytes);
	let previews = state.lock().unwrap().previews.clone();
	let sheet = sheet_with(&editor.project_dir(), &editor.rel());
	let brush = Arc::new(Mutex::new(Brush::new(sheet.as_ref().map(|s| s.grid.cell).filter(|c| !c.contains(&0)))));

	let split = tree.insert_child(pane, SplitView::horizontal(280.0));
	tree.set_anchor(split, Some(Anchor::Fill));
	// The callbacks of the view need its id, which it only has once it is in the tree.
	let view_id = Arc::new(Mutex::new(ObjectID::default()));
	let panel_id = Arc::new(Mutex::new(ObjectID::default()));
	let tab = PixelTab { editor: editor.clone(), brush, view: Arc::clone(&view_id), panel: Arc::clone(&panel_id) };
	let (on_pointer, on_key, on_command) = (tab.clone(), tab.clone(), tab.clone());
	let mut canvas = ImageView::new(0.0).checkered().drawing(move |p| on_pointer.pointer(p), move |key| on_key.key(key));
	canvas.set_grid(sheet.map(|s| [s.grid.cell, s.grid.margin, s.grid.spacing]));
	let view = tree.insert_child(split, canvas);
	*view_id.lock().unwrap() = view;
	*panel_id.lock().unwrap() = scroll_box(tree, split);

	editor.on_command(move |command| on_command.command(command));
	editor.on_change(move |tree, pixels, all| {
		previews.show_pixels(view, pixels.width(), pixels.height(), pixels.cells().as_flattened().to_vec(), true);
		if all {
			tab.show_panel(tree);
		}
	});
	editor.refresh();
}

/// The sprite sheet that shows this image, or lights with it.
fn sheet_with(project: &Path, rel: &str) -> Option<SpriteSheet> {
	let sheets = super::asset_browser::scan_project_assets(project, Some(mochi_nimbus::AssetKind::SpriteSheet), "");
	sheets.iter().find_map(|file| {
		let text = std::fs::read_to_string(project.join(file.vfs_uri.trim_start_matches("res://"))).ok()?;
		ron::from_str::<SpriteSheet>(&text).ok().filter(|s| s.files().contains(&rel))
	})
}

#[derive(Clone)]
struct PixelTab {
	editor: Editor,
	brush: Arc<Mutex<Brush>>,
	view: Arc<Mutex<ObjectID>>,
	panel: Arc<Mutex<ObjectID>>,
}

impl PixelTab {
	fn pointer(&self, p: Pointer) {
		let mut brush = self.brush.lock().unwrap();
		match p.phase {
			Phase::Down => {
				self.editor.take_commands();
				let base = self.editor.get();
				brush.strokes += 1;
				if brush.tool == Tool::Pick || p.ctrl {
					if let Some(color) = base.get(p.at) {
						brush.color = color;
						drop(brush);
						self.refresh_panel();
					}
					return;
				}
				let mut lifted = None;
				if brush.tool == Tool::Select {
					match brush.selection.filter(|a| a.contains(p.at)) {
						Some(area) => lifted = Some((area, base.copy(area))),
						None => brush.selection = None,
					}
				}
				let color = if brush.tool == Tool::Eraser || p.right { [0; 4] } else { brush.color };
				brush.stroke = Some(Stroke { start: p.at, last: p.at, base, color, lifted });
				self.apply(&mut brush, p.at);
			}
			Phase::Drag => self.apply(&mut brush, p.at),
			Phase::Up => {
				let Some(stroke) = brush.stroke.take() else { return };
				if brush.tool == Tool::Select
					&& let Some((area, _)) = stroke.lifted
				{
					let by = [p.at[0] - stroke.start[0], p.at[1] - stroke.start[1]];
					let moved = |c: [i32; 2]| [c[0] + by[0], c[1] + by[1]];
					brush.selection = Some(Area { min: moved(area.min), max: moved(area.max) });
				}
				self.show_marks(&brush, Some(p.at));
			}
			Phase::Hover => self.show_marks(&brush, Some(p.at)),
		}
	}

	fn apply(&self, brush: &mut Brush, to: [i32; 2]) {
		let Some(mut stroke) = brush.stroke.take() else { return };
		if brush.tool == Tool::Select && stroke.lifted.is_none() {
			if to != stroke.start {
				let all = stroke.base.all();
				let inside = |p: [i32; 2]| [p[0].clamp(0, all.max[0]), p[1].clamp(0, all.max[1])];
				brush.selection = Some(Area::new(inside(stroke.start), inside(to)));
			}
		} else {
			self.editor.edit(&format!("stroke {}", brush.strokes), |pixels| *pixels = brush.draw(pixels, &stroke, to));
		}
		stroke.last = to;
		self.show_marks(brush, Some(to));
		brush.stroke = Some(stroke);
	}

	fn show_marks(&self, brush: &Brush, at: Option<[i32; 2]>) {
		let rect = |a: &Area| {
			let [w, h] = a.size();
			[a.min[0] as f32, a.min[1] as f32, w as f32, h as f32]
		};
		let mut marks = Vec::new();
		if let Some(area) = &brush.selection {
			let [w, h] = area.size();
			marks.push(Mark::frame(rect(area), SELECTION).labelled(format!("{w} x {h}")));
		}
		if let Some([x, y]) = at.filter(|_| brush.tool != Tool::Select) {
			let size = if matches!(brush.tool, Tool::Pencil | Tool::Eraser | Tool::Line) { brush.size as i32 } else { 1 };
			let from = [x - (size - 1) / 2, y - (size - 1) / 2];
			marks.push(Mark::frame([from[0] as f32, from[1] as f32, size as f32, size as f32], UiColor::new(1.0, 1.0, 1.0, 0.8)));
		}
		let view = *self.view.lock().unwrap();
		self.editor.tasks.push_tree(move |tree| {
			if let Some(view) = tree.get_widget_mut::<ImageView>(view) {
				view.set_marks(marks);
			}
			tree.needs_redraw = true;
		});
	}

	fn key(&self, key: &str) -> bool {
		let mut brush = self.brush.lock().unwrap();
		if let Some((tool, ..)) = TOOLS.iter().find(|(_, _, k)| key.eq_ignore_ascii_case(k)) {
			brush.tool = *tool;
		} else {
			match key {
				"[" => brush.size = brush.size.saturating_sub(1).max(1),
				"]" => brush.size = (brush.size + 1).min(64),
				"m" | "M" => brush.mirror = !brush.mirror,
				_ => return false,
			}
		}
		drop(brush);
		self.refresh_panel();
		true
	}

	fn command(&self, command: &str) -> bool {
		let mut brush = self.brush.lock().unwrap();
		let selected = brush.selection.unwrap_or_else(|| self.editor.with(Pixels::all));
		match command {
			"EditCopy" => *CLIPBOARD.lock().unwrap() = Some(self.editor.with(|p| p.copy(selected))),
			"EditCut" => {
				*CLIPBOARD.lock().unwrap() = Some(self.editor.with(|p| p.copy(selected)));
				self.editor.edit("", |p| p.rect(selected, true, [0; 4]));
			}
			"EditPaste" => {
				let Some(part) = CLIPBOARD.lock().unwrap().clone() else { return true };
				let at = brush.selection.map_or([0, 0], |a| a.min);
				self.editor.edit("", |p| p.paste(&part, at, true));
				(brush.tool, brush.selection) = (Tool::Select, Some(Area { min: at, max: [at[0] + part.width() as i32 - 1, at[1] + part.height() as i32 - 1] }));
				self.show_marks(&brush, None);
				drop(brush);
				self.refresh_panel();
			}
			"EditDeleteEntity" => self.editor.edit("", |p| p.rect(selected, true, [0; 4])),
			"EditSelectAll" => {
				(brush.tool, brush.selection) = (Tool::Select, Some(self.editor.with(Pixels::all)));
				self.show_marks(&brush, None);
			}
			_ => return false,
		}
		true
	}

	fn refresh_panel(&self) {
		let this = self.clone();
		self.editor.tasks.push_tree(move |tree| this.show_panel(tree));
	}

	/// Changes the selected part, or the whole image.
	fn change(&self, change: impl Fn(&Pixels) -> Pixels) {
		let selection = self.brush.lock().unwrap().selection;
		self.editor.edit_all(|pixels| match selection {
			Some(area) => {
				let part = change(&pixels.copy(area));
				pixels.rect(area, true, [0; 4]);
				pixels.paste(&part, area.min, false);
			}
			None => *pixels = change(pixels),
		});
	}

	fn show_panel(&self, tree: &mut UiTree) {
		let panel = *self.panel.lock().unwrap();
		clear_children(tree, panel);
		let (tool, color, size, filled, mirror) = {
			let b = self.brush.lock().unwrap();
			(b.tool, b.color, b.size, b.filled, b.mirror)
		};
		let section = insert_section(tree, panel, "Tool", true);
		let names = TOOLS.map(|(_, name, key)| format!("{name} ({})", key.to_uppercase()));
		let this = self.clone();
		tool_buttons(tree, section, &names, TOOLS.iter().position(|(t, ..)| *t == tool), move |i| {
			this.brush.lock().unwrap().tool = TOOLS[i].0;
			this.refresh_panel();
		});
		let this = self.clone();
		spin(tree, section, "Brush Size ([ and ])", f64::from(size), (1.0, 64.0), 1.0, 0, move |v| this.brush.lock().unwrap().size = v as u32);
		let this = self.clone();
		let fill = Check::builder().text("Filled Shapes").checked(filled).on_changed(move |on: bool| this.brush.lock().unwrap().filled = on);
		tree.insert_child(section, fill.build());
		let this = self.clone();
		let both = Check::builder().text("Mirror (M)").checked(mirror).on_changed(move |on: bool| this.brush.lock().unwrap().mirror = on);
		tree.insert_child(section, both.build());

		let section = insert_section(tree, panel, "Color", true);
		let this = self.clone();
		let value = |c: Color| ColorValue::from_rgba(c.map(|v| f32::from(v) / 255.0));
		insert_color_picker(tree, section, "Color", value(color), true, false, move |c| {
			this.brush.lock().unwrap().color = c.to_rgba().map(|v| (v * 255.0).round() as u8);
		});
		let colors = self.editor.with(|p| mochi_paint::palette(p, 48));
		insert_label(tree, section, "In the image:");
		let (this, picked) = (self.clone(), colors.clone());
		let swatches = Swatches::new(colors.into_iter().map(value).collect(), move |_, i| {
			this.brush.lock().unwrap().color = picked[i];
			this.refresh_panel();
		});
		let swatches = tree.insert_child(section, swatches);
		tree.set_anchor(swatches, Some(Anchor::TopFill));

		let section = insert_section(tree, panel, "Change", true);
		insert_label(tree, section, "The selected part, or all of it.");
		let this = self.clone();
		tool_buttons(tree, section, &["Flip X", "Flip Y", "Turn", "Outline", "Swap Color"].map(String::from), None, move |i| {
			let color = this.brush.lock().unwrap().color;
			match i {
				0 => this.change(|p| p.turned(Turn::FlipX)),
				1 => this.change(|p| p.turned(Turn::FlipY)),
				2 => this.change(|p| p.turned(Turn::Clockwise)),
				3 => this.change(|p| {
					let mut out = p.clone();
					mochi_paint::outline(&mut out, color);
					out
				}),
				_ => this.swap_color(color),
			}
		});
		let this = self.clone();
		let normals = Button::builder().text("Create a Normal Map").variant(ButtonVariant::Outlined).on_click(move || this.create_normal_map());
		tree.insert_child(section, normals.build());

		let section = insert_section(tree, panel, "Size", false);
		let (w, h) = self.editor.with(|p| (p.width(), p.height()));
		let wanted = Arc::new(Mutex::new([w, h]));
		for (i, (label, value)) in [("Width", w), ("Height", h)].into_iter().enumerate() {
			let wanted = Arc::clone(&wanted);
			spin(tree, section, label, f64::from(value), (1.0, 8192.0), 1.0, 0, move |v| wanted.lock().unwrap()[i] = v as u32);
		}
		let editor = self.editor.clone();
		let resize = Button::builder().text("Resize").variant(ButtonVariant::Outlined).on_click(move || {
			let [w, h] = *wanted.lock().unwrap();
			editor.edit_all(|p| *p = p.resized(w, h, [0, 0]));
		});
		tree.insert_child(section, resize.build());
		tree.needs_layout = true;
		tree.needs_redraw = true;
	}

	/// Asks for the color that `color` replaces: the one under the next click would hide what the click does.
	fn swap_color(&self, color: Color) {
		let this = self.clone();
		self.editor.tasks.push_tree(move |tree| {
			let most = this.editor.with(|p| mochi_paint::palette(p, 1)).first().copied().unwrap_or_default();
			let prompt = Prompt {
				title: "Swap a Color".to_string(),
				message: "All pixels of this color get the one that is picked.".to_string(),
				input: Some(format!("#{:02x}{:02x}{:02x}{:02x}", most[0], most[1], most[2], most[3])),
				ok: "Swap",
			};
			let tasks = this.editor.tasks.clone();
			open_prompt(tree, &tasks, prompt, move |text| match mochi_paint::parse_color(&text) {
				Some(old) => this.editor.edit_all(|p| p.cells_mut().iter_mut().filter(|c| **c == old).for_each(|c| *c = color)),
				None => refuse(&this.editor.state, &this.editor.tasks, format!("'{text}' is not a color")),
			});
		});
	}

	fn create_normal_map(&self) {
		let cell = self.brush.lock().unwrap().cell;
		let map = self.editor.with(|p| mochi_paint::normal_map(p, cell, 1.0));
		let path = self.editor.path.with_file_name(format!("{}_n.png", self.editor.path.file_stem().unwrap_or_default().to_string_lossy()));
		let (state, tasks) = (self.editor.state.clone(), self.editor.tasks.clone());
		let write = move || {
			let done = mochi_paint::save_bytes(&map).and_then(|bytes| std::fs::write(&path, bytes).map_err(|e| e.to_string()));
			match done {
				Ok(()) => {
					let rel = state.lock().unwrap().path_of(&path);
					super::files::open_file(&state, &tasks, &rel);
					super::commands::push_refresh(&state, &tasks, "OK", format!("Created {rel}"));
				}
				Err(e) => refuse(&state, &tasks, format!("Cannot create the normal map: {e}")),
			}
		};
		let target = self.editor.path.with_file_name(format!("{}_n.png", self.editor.path.file_stem().unwrap_or_default().to_string_lossy()));
		if !target.exists() {
			return write();
		}
		let tasks = self.editor.tasks.clone();
		self.editor.tasks.push_tree(move |tree| {
			let message = format!("{} exists already.", target.file_name().unwrap_or_default().to_string_lossy());
			let prompt = Prompt { title: "Replace the Normal Map?".to_string(), message, input: None, ok: "Replace" };
			open_prompt(tree, &tasks, prompt, move |_| write());
		});
	}
}

/// Buttons in rows; the one of the tool in use is filled.
pub fn tool_buttons(tree: &mut UiTree, parent: ObjectID, names: &[String], active: Option<usize>, on_click: impl Fn(usize) + Send + Sync + 'static) {
	let flow = tree.insert_child(parent, Flow::builder().spacing(5.0).build());
	tree.set_anchor(flow, Some(Anchor::TopFill));
	let on_click = Arc::new(on_click);
	for (i, name) in names.iter().enumerate() {
		let on_click = Arc::clone(&on_click);
		let variant = if active == Some(i) { ButtonVariant::Filled } else { ButtonVariant::Outlined };
		tree.insert_child(flow, Button::builder().text(name).font_size(11.5).variant(variant).on_click(move || on_click(i)).build());
	}
}


#[cfg(test)]
mod tests {
	use super::*;

	const RED: Color = [255, 0, 0, 255];

	fn stroke(base: &Pixels, start: [i32; 2]) -> Stroke {
		Stroke { start, last: start, base: base.clone(), color: RED, lifted: None }
	}

	fn reds(p: &Pixels) -> Vec<usize> {
		p.cells().iter().enumerate().filter(|(_, c)| **c == RED).map(|(i, _)| i).collect()
	}

	#[test]
	fn a_brush_mirrors_inside_its_cell_and_stays_in_the_selection() {
		let empty = Pixels::new(8, 1);
		let mut brush = Brush::new(Some([4, 1]));
		brush.mirror = true;
		assert_eq!(reds(&brush.draw(&empty, &stroke(&empty, [4, 0]), [4, 0])), [4, 7]);
		brush.selection = Some(Area::new([0, 0], [4, 0]));
		assert_eq!(reds(&brush.draw(&empty, &stroke(&empty, [4, 0]), [4, 0])), [4]);
	}

	#[test]
	fn a_shape_follows_the_pointer_and_a_moved_part_leaves_nothing() {
		let empty = Pixels::new(4, 1);
		let mut brush = Brush::new(None);
		brush.tool = Tool::Line;
		let s = stroke(&empty, [0, 0]);
		let long = brush.draw(&empty, &s, [3, 0]);
		assert_eq!(reds(&brush.draw(&long, &s, [1, 0])), [0, 1]);
		let area = Area::new([0, 0], [1, 0]);
		let moved = Stroke { lifted: Some((area, long.copy(area))), ..stroke(&brush.draw(&long, &s, [1, 0]), [0, 0]) };
		assert_eq!(reds(&brush.draw(&long, &moved, [2, 0])), [2, 3]);
	}
}
