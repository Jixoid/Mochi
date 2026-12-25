// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın
//! Drawing pixel images and tilemaps for agents. Every change gives back a picture of the result.


use std::path::Path;

use mochi_files::msprite::SpriteSheet;
use mochi_files::mtilemap::{cell_of, tile_of};
use mochi_mcp::{ToolOutput, ToolResult};
use mochi_paint::{Area, Color, Grid, Pixels, Turn};
use serde_json::{Value, json};

use crate::files::base64_encode;
use crate::programs::file;


const MAX_IMAGE: u32 = 4096;
const MAX_MAP: u32 = 1024;
/// Small images are enlarged up to this many pixels, so that single pixels can be seen.
const PICTURE: u32 = 768;
/// How many pixels or tiles are given back as text.
const MAX_TEXT_CELLS: u64 = 16_384;
const LETTERS: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789#%&*+=";


fn point(op: &Value, name: &str) -> Result<[i32; 2], String> {
	let numbers = op.get(name).and_then(Value::as_array).filter(|a| a.len() == 2);
	let number = |i: usize| numbers.and_then(|n| n[i].as_i64()).and_then(|v| i32::try_from(v).ok());
	number(0).zip(number(1)).map(|(x, y)| [x, y]).ok_or(format!("`{name}` must be [x, y] in whole numbers"))
}

fn size(args: &Value, name: &str, most: u32) -> Result<Option<[u32; 2]>, String> {
	if args.get(name).is_none_or(Value::is_null) {
		return Ok(None);
	}
	let [w, h] = point(args, name)?;
	let fits = |v: i32| u32::try_from(v).ok().filter(|v| (1..=most).contains(v));
	fits(w).zip(fits(h)).map(|(w, h)| Some([w, h])).ok_or(format!("`{name}` must be from 1 to {most}"))
}

fn area(op: &Value, all: Area) -> Result<Area, String> {
	match (op.get("from"), op.get("to")) {
		(None, None) => Ok(all),
		_ => Ok(Area::new(point(op, "from")?, point(op, "to")?)),
	}
}

/// Does the steps in order. `value` reads what is painted from a step, and `rows` its block of cells.
fn draw<T: Copy + PartialEq + Default>(
	grid: &mut Grid<T>,
	ops: &Value,
	value: impl Fn(&Value) -> Result<T, String>,
	rows: impl Fn(&Value) -> Result<Grid<T>, String>,
	other: impl Fn(&mut Grid<T>, &str, &Value) -> Result<bool, String>,
) -> Result<(), String> {
	let ops = ops.as_array().ok_or("`steps` must be a list")?;
	for (i, op) in ops.iter().enumerate() {
		let name = op.get("do").and_then(Value::as_str).unwrap_or_default();
		let filled = op.get("filled").and_then(Value::as_bool).unwrap_or(true);
		let mut step = || -> Result<(), String> {
			match name {
				"rows" => grid.paste(&rows(op)?, point(op, "at")?, true),
				"dot" => grid.set(point(op, "at")?, value(op)?),
				"line" => grid.line(point(op, "from")?, point(op, "to")?, 1, value(op)?),
				"rect" => grid.rect(Area::new(point(op, "from")?, point(op, "to")?), filled, value(op)?),
				"ellipse" => grid.ellipse(Area::new(point(op, "from")?, point(op, "to")?), filled, value(op)?),
				"fill" => grid.fill(point(op, "at")?, false, value(op)?),
				"clear" => grid.rect(area(op, grid.all())?, true, T::default()),
				"copy" => {
					let part = grid.copy(area(op, grid.all())?);
					grid.paste(&part, point(op, "at")?, true);
				}
				_ => {
					if !other(grid, name, op)? {
						return Err(format!("there is no `{name}`"));
					}
				}
			}
			Ok(())
		};
		step().map_err(|e| format!("Step {i}: {e}"))?;
	}
	Ok(())
}

fn color(op: &Value) -> Result<Color, String> {
	let text = op.get("color").and_then(Value::as_str).ok_or("needs a `color`")?;
	mochi_paint::parse_color(text).ok_or(format!("`{text}` is not a color such as #ff8800"))
}

fn lines(op: &Value) -> Result<Vec<&str>, String> {
	let rows = op.get("rows").and_then(Value::as_array).ok_or("needs `rows`")?;
	rows.iter().map(|r| r.as_str().ok_or("`rows` must be texts".to_string())).collect()
}

fn pixel_rows(op: &Value, palette: &Value) -> Result<Pixels, String> {
	let lines = lines(op)?;
	let (w, h) = (lines.iter().map(|l| l.chars().count()).max().unwrap_or(0), lines.len());
	if w == 0 || w > MAX_IMAGE as usize || h > MAX_IMAGE as usize {
		return Err("`rows` are empty or too long".into());
	}
	let mut out = Pixels::new(w as u32, h as u32);
	for (y, line) in lines.iter().enumerate() {
		for (x, letter) in line.chars().enumerate().filter(|(_, c)| !matches!(c, '.' | ' ')) {
			let name = letter.to_string();
			let text = palette.get(&name).and_then(Value::as_str).ok_or(format!("`{name}` is not in the palette"))?;
			let color = mochi_paint::parse_color(text).ok_or(format!("`{text}` is not a color such as #ff8800"))?;
			out.set([x as i32, y as i32], color);
		}
	}
	Ok(out)
}

fn turn(name: &str) -> Option<Turn> {
	Some(match name {
		"flip_x" => Turn::FlipX,
		"flip_y" => Turn::FlipY,
		"turn" => Turn::Clockwise,
		_ => return None,
	})
}

fn write(path: &Path, rel: &str, bytes: &[u8]) -> Result<(), String> {
	if let Some(dir) = path.parent() {
		std::fs::create_dir_all(dir).map_err(|e| format!("Cannot make the folder of `{rel}`: {e}"))?;
	}
	std::fs::write(path, bytes).map_err(|e| format!("Cannot write `{rel}`: {e}"))
}

/// A PNG of pixels as base64, enlarged by a whole number.
fn picture(pixels: &Pixels) -> Option<String> {
	let scale = (PICTURE / pixels.width().max(pixels.height()).max(1)).max(1);
	let mut large = Pixels::new(pixels.width() * scale, pixels.height() * scale);
	large.each(large.all(), |[x, y], c| *c = pixels.get([x / scale as i32, y / scale as i32]).unwrap_or_default());
	mochi_paint::save_bytes(&large).ok().map(|png| base64_encode(&png))
}

fn image_path(path: &str) -> Result<(), String> {
	match path.to_ascii_lowercase().ends_with(".png") {
		true => Ok(()),
		false => Err(format!("`{path}` is not a .png file")),
	}
}

pub(crate) fn read_image(project: &Path, rel: &str) -> ToolResult {
	let pixels = mochi_paint::load(&file(project, rel)?)?;
	let mut value = json!({ "path": rel, "size": [pixels.width(), pixels.height()] });
	let colors = mochi_paint::palette(&pixels, LETTERS.len() + 1);
	if colors.len() <= LETTERS.len() && u64::from(pixels.width()) * u64::from(pixels.height()) <= MAX_TEXT_CELLS {
		let named: Vec<(char, Color)> = LETTERS.chars().zip(colors).collect();
		let letter = |c: &Color| named.iter().find(|(_, n)| n == c).map_or('.', |(l, _)| *l);
		let rows: Vec<String> = pixels.cells().chunks(pixels.width() as usize).map(|r| r.iter().map(letter).collect()).collect();
		let palette: serde_json::Map<_, _> =
			named.iter().map(|(l, [r, g, b, a])| (l.to_string(), json!(format!("#{r:02x}{g:02x}{b:02x}{a:02x}")))).collect();
		value["palette"] = palette.into();
		value["rows"] = json!(rows);
	}
	Ok(ToolOutput { value, png: picture(&pixels) })
}

pub(crate) fn draw_image(project: &Path, rel: &str, args: &Value) -> ToolResult {
	image_path(rel)?;
	let path = file(project, rel)?;
	let size = size(args, "size", MAX_IMAGE)?;
	let mut pixels = match (path.exists(), size) {
		(true, None) => mochi_paint::load(&path)?,
		(true, Some([w, h])) => mochi_paint::load(&path)?.resized(w, h, [0, 0]),
		(false, Some([w, h])) => Pixels::new(w, h),
		(false, None) => return Err(format!("`{rel}` does not exist; give a `size` to make it")),
	};
	let palette = args.get("palette").cloned().unwrap_or_default();
	let named = |op: &Value| match op.get("color").and_then(Value::as_str).and_then(|c| palette.get(c)) {
		Some(color_text) => color(&json!({ "color": color_text })),
		None => color(op),
	};
	draw(&mut pixels, &args["steps"], named, |op| pixel_rows(op, &palette), |pixels, name, op| {
		if name == "outline" {
			mochi_paint::outline(pixels, named(op)?);
			return Ok(true);
		}
		let Some(turn) = turn(name) else { return Ok(false) };
		let area = area(op, pixels.all())?;
		let part = pixels.copy(area).turned(turn);
		pixels.rect(area, true, Color::default());
		pixels.paste(&part, area.min, true);
		Ok(true)
	})?;
	write(&path, rel, &mochi_paint::save_bytes(&pixels)?)?;
	Ok(ToolOutput { value: json!({ "path": rel, "size": [pixels.width(), pixels.height()] }), png: picture(&pixels) })
}

pub(crate) fn make_normal_map(project: &Path, rel: &str, args: &Value) -> ToolResult {
	let pixels = mochi_paint::load(&file(project, rel)?)?;
	let to = match args.get("to").and_then(Value::as_str) {
		Some(to) => to.to_string(),
		None => format!("{}_n.png", rel.rsplit_once('.').map_or(rel, |(stem, _)| stem)),
	};
	image_path(&to)?;
	let strength = args.get("strength").and_then(Value::as_f64).unwrap_or(1.0) as f32;
	let map = mochi_paint::normal_map(&pixels, size(args, "cell", MAX_IMAGE)?, strength);
	write(&file(project, &to)?, &to, &mochi_paint::save_bytes(&map)?)?;
	Ok(ToolOutput { value: json!({ "path": to }), png: picture(&map) })
}

/// The map as it looks in the game.
fn map_picture(project: &Path, sheet: &str, cells: &Grid<u32>) -> Result<String, String> {
	let text = std::fs::read_to_string(file(project, sheet)?).map_err(|e| format!("Cannot read `{sheet}`: {e}"))?;
	let sheet_file: SpriteSheet = ron::from_str(&text).map_err(|e| format!("`{sheet}`: {e}"))?;
	let grid = sheet_file.grid;
	if grid.cell.contains(&0) {
		return Err(format!("`{sheet}` has no grid"));
	}
	let fits = |cells: u32, cell: u32| cells.checked_mul(cell).is_some_and(|v| v <= MAX_IMAGE);
	if !fits(cells.width(), grid.cell[0]) || !fits(cells.height(), grid.cell[1]) {
		return Err("the map is too large for a picture".into());
	}
	let image = mochi_paint::load(&file(project, &sheet_file.texture)?)?;
	picture(&mochi_paint::compose(cells, &image, &grid, None)).ok_or("the picture cannot be made".into())
}

fn map_output(project: &Path, rel: &str, sheet: &str, cells: &Grid<u32>, with_rows: bool) -> ToolOutput {
	let mut value = json!({ "path": rel, "sheet": sheet, "size": [cells.width(), cells.height()] });
	if with_rows && cells.cells().len() as u64 <= MAX_TEXT_CELLS {
		let name = |c: &u32| tile_of(*c).map_or(".".to_string(), |t| t.to_string());
		let rows = cells.cells().chunks(cells.width() as usize);
		value["rows"] = json!(rows.map(|r| r.iter().map(name).collect::<Vec<_>>().join(" ")).collect::<Vec<_>>());
	}
	let png = map_picture(project, sheet, cells);
	if let Err(e) = &png {
		value["no_picture"] = json!(e);
	}
	ToolOutput { value, png: png.ok() }
}

pub(crate) fn read_tilemap(project: &Path, rel: &str) -> ToolResult {
	let text = std::fs::read_to_string(file(project, rel)?).map_err(|e| format!("Cannot read `{rel}`: {e}"))?;
	let (sheet, cells) = mochi_paint::load_map(&text)?;
	Ok(map_output(project, rel, &sheet, &cells, true))
}

fn tile_number(text: &str) -> Result<u32, String> {
	let number = text.parse::<u32>().ok().filter(|t| *t < 1 << 24);
	number.map(cell_of).ok_or(format!("`{text}` is not a tile number"))
}

fn tile(op: &Value) -> Result<u32, String> {
	match op.get("tile") {
		Some(Value::Null) => Ok(0),
		Some(t) => tile_number(&t.to_string()),
		None => Err("needs a `tile`: its number, or null for none".into()),
	}
}

fn tile_rows(op: &Value) -> Result<Grid<u32>, String> {
	let parse = |line: &&str| line.split_whitespace().map(|t| if t == "." { Ok(0) } else { tile_number(t) }).collect::<Result<Vec<_>, _>>();
	let mut rows = lines(op)?.iter().map(parse).collect::<Result<Vec<_>, _>>()?;
	let (w, h) = (rows.iter().map(Vec::len).max().unwrap_or(0), rows.len());
	rows.iter_mut().for_each(|r| r.resize(w, 0));
	Grid::from_cells(w as u32, h as u32, rows.concat()).filter(|g| g.width() > 0).ok_or("`rows` are empty".into())
}

pub(crate) fn paint_tilemap(project: &Path, rel: &str, args: &Value) -> ToolResult {
	if !rel.ends_with(".mtilemap.ron") {
		return Err(format!("`{rel}` is not a .mtilemap.ron file"));
	}
	let path = file(project, rel)?;
	let size = size(args, "size", MAX_MAP)?;
	let sheet_arg = args.get("sheet").and_then(Value::as_str);
	let (sheet, mut cells) = match (path.exists(), size, sheet_arg) {
		(true, ..) => {
			let text = std::fs::read_to_string(&path).map_err(|e| format!("Cannot read `{rel}`: {e}"))?;
			let (sheet, cells) = mochi_paint::load_map(&text)?;
			let cells = size.map_or(cells.clone(), |[w, h]| cells.resized(w, h, [0, 0]));
			(sheet_arg.map_or(sheet, String::from), cells)
		}
		(false, Some([w, h]), Some(sheet)) => (sheet.to_string(), Grid::new(w, h)),
		_ => return Err(format!("`{rel}` does not exist; give a `size` and a `sheet` to make it")),
	};
	draw(&mut cells, &args["steps"], tile, tile_rows, |cells, name, op| {
		let Some(turn) = turn(name) else { return Ok(false) };
		let area = area(op, cells.all())?;
		let part = cells.copy(area);
		let part = match turn {
			Turn::Clockwise => mochi_paint::turn_cells(&part),
			_ => mochi_paint::flip_cells(&part, turn == Turn::FlipY),
		};
		cells.rect(area, true, 0);
		cells.paste(&part, area.min, true);
		Ok(true)
	})?;
	write(&path, rel, mochi_paint::map_text(&sheet, &cells).as_bytes())?;
	Ok(map_output(project, rel, &sheet, &cells, false))
}


#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn agents_draw_an_image_a_sheet_and_a_map() {
		let dir = std::env::temp_dir().join(format!("mochi-paint-tools-{}", std::process::id()));
		std::fs::create_dir_all(&dir).unwrap();
		let steps = json!([{ "do": "rows", "at": [0, 0], "rows": ["RR..", "RR.."] }, { "do": "rect", "from": [2, 0], "to": [3, 1], "color": "#0000ff" }]);
		let args = json!({ "size": [4, 2], "palette": { "R": "#ff0000" }, "steps": steps });
		assert!(draw_image(&dir, "a.png", &args).unwrap().png.is_some());
		let read = read_image(&dir, "a.png").unwrap().value;
		let rows = read["rows"][0].as_str().unwrap();
		assert_eq!((rows.len(), rows[..1] == rows[1..2], rows[1..2] == rows[2..3]), (4, true, false));
		assert_eq!(make_normal_map(&dir, "a.png", &json!({})).unwrap().value["path"], "a_n.png");

		std::fs::write(dir.join("a.msprite.ron"), "(texture: \"a.png\", grid: (cell: (2, 2)))").unwrap();
		let steps = json!([{ "do": "line", "from": [0, 1], "to": [2, 1], "tile": 1 }, { "do": "rows", "at": [0, 0], "rows": [". 0"] }]);
		let args = json!({ "size": [3, 2], "sheet": "a.msprite.ron", "steps": steps });
		let painted = paint_tilemap(&dir, "m.mtilemap.ron", &args).unwrap();
		assert!(painted.png.is_some(), "{}", painted.value);
		assert_eq!(read_tilemap(&dir, "m.mtilemap.ron").unwrap().value["rows"], json!([". 0 .", "1 1 1"]));

		let before = std::fs::read(dir.join("a.png")).unwrap();
		let bad = json!({ "steps": [{ "do": "clear" }, { "do": "dance" }] });
		assert!(draw_image(&dir, "a.png", &bad).unwrap_err().contains("Step 1"));
		assert_eq!(std::fs::read(dir.join("a.png")).unwrap(), before);
		assert!(draw_image(&dir, "../b.png", &args).is_err());
		let _ = std::fs::remove_dir_all(&dir);
	}
}
