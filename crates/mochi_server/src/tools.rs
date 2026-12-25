// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::path::Path;

use mochi_ecs::{Component, ComponentInfo, LocalTransform, Name};
use mochi_editor::scene_doc::new_entity;
use mochi_editor::{
	ActorKind, Found, Lock, Node, NodeSource, SceneDoc, SessionId, Tx, find, holds_scene_settings, is_scene_setting, node_ref, registry,
};
use mochi_files::document::EntityDocument;
use mochi_math::Vec3;
use mochi_mcp::{Tool, ToolResult};
use mochi_reflect::{FieldInfo, TypeInfo, Value as RValue, text};
use serde_json::{Value, json};

use crate::{Host, paint, programs};
use crate::wire::SceneKey;


const MAX_ASSETS: usize = 1000;


pub(crate) fn tools() -> Vec<Tool> {
	let entity = json!({ "type": "string", "description": "Entity reference from list_entities, or a name or path of names (`Corridor/Lamp`) that only one entity has" });
	let scene = json!({ "type": "string", "description": "Scene path in the project; default: the current scene" });
	let project = json!({ "type": "string", "description": "Project name, when the server hosts several" });
	let vec3 = json!({ "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3 });
	let pair = json!({ "type": "array", "items": { "type": "integer" }, "minItems": 2, "maxItems": 2 });
	let steps = json!({ "type": "array", "items": { "type": "object", "properties": { "do": { "type": "string" } }, "required": ["do"] } });
	let new_entity = json!({
		"name": { "type": "string" },
		"parent": entity,
		"position": vec3,
		"rotation": vec3,
		"scale": vec3,
		"components": { "type": "object", "additionalProperties": { "type": "string" } },
	});
	let object = |mut props: Value, required: &[&str], on_scene: bool| {
		if on_scene {
			props["scene"] = scene.clone();
			props["project"] = project.clone();
		}
		json!({ "type": "object", "properties": props, "required": required })
	};
	let tool = |name, description, input_schema, read_only| Tool {
		name,
		description,
		input_schema,
		read_only,
	};
	vec![
		tool(
			"list_projects",
			"The projects this server hosts.",
			object(json!({}), &[], false),
			true,
		),
		tool(
			"list_scenes",
			"Scenes open on the server (who is in them, unsaved changes) and the scene and prefab files of a project.",
			object(json!({ "project": project }), &[], false),
			true,
		),
		tool(
			"open_scene",
			"Opens a scene or prefab file and makes it the current scene of this session.",
			object(json!({}), &["scene"], true),
			false,
		),
		tool(
			"scene_info",
			"The current scene: path, unsaved changes, entity count, who is in it, what is locked.",
			object(json!({}), &[], true),
			true,
		),
		tool(
			"list_entities",
			"The scene's entity tree: reference, name, kind, component names and children of each entity.",
			object(json!({}), &[], true),
			true,
		),
		tool(
			"get_entity",
			"One entity's components as text values (by default only what differs from the defaults; `full` gives every field) and who is editing which.",
			object(json!({ "entity": entity, "full": { "type": "boolean" } }), &["entity"], true),
			true,
		),
		tool(
			"get_selection",
			"What the people in the scene have selected.",
			object(json!({}), &[], true),
			true,
		),
		tool(
			"list_components",
			"Every component type an entity can hold; scene settings may only be on the scene's Environment entity.",
			object(json!({}), &[], false),
			true,
		),
		tool(
			"describe_component",
			"A component type's fields with their types, and its default value as text.",
			object(json!({ "component": { "type": "string" } }), &["component"], false),
			true,
		),
		tool(
			"list_assets",
			"Project files (relative paths, without target/ and hidden folders), optionally below `dir` and containing `query`.",
			object(
				json!({ "project": project, "dir": { "type": "string" }, "query": { "type": "string" } }),
				&[],
				false,
			),
			true,
		),
		tool(
			"read_file",
			"A text file of the project, such as a script, shader or material.",
			object(json!({ "project": project, "path": { "type": "string" } }), &["path"], false),
			true,
		),
		tool(
			"write_file",
			"Writes a text file of the project, such as a script, shader or material (not a scene that is open). Only in a Studio on the user's machine.",
			object(
				json!({ "project": project, "path": { "type": "string" }, "content": { "type": "string" } }),
				&["path", "content"],
				false,
			),
			false,
		),
		tool(
			"read_image",
			"A picture of a project image, enlarged. Small ones with few colors also come as text: `rows` of letters, with the color of each in `palette` (`.` is clear).",
			object(json!({ "project": project, "path": { "type": "string" } }), &["path"], false),
			true,
		),
		tool(
			"draw_image",
			"Draws on a .png, or makes it when `size` is given, and gives a picture of the result. All steps are done, or none. Steps: `rows` (at, rows: texts with a letter of `palette` per pixel, `.` keeps what is there), `dot` (at), `line` (from, to), `rect` and `ellipse` (from, to, filled), `fill` (at), `clear`, `flip_x`, `flip_y`, `turn` (from, to; default all), `copy` (from, to, at), `outline`. Those that paint need a `color`: #rrggbb, #rrggbbaa or a letter of the palette. [0, 0] is the top left pixel. Only in a Studio on the user's machine.",
			object(
				json!({ "project": project, "path": { "type": "string" }, "size": pair, "palette": { "type": "object", "additionalProperties": { "type": "string" } }, "steps": steps }),
				&["path", "steps"],
				false,
			),
			false,
		),
		tool(
			"make_normal_map",
			"Makes a normal map from the shape and shades of a sprite image, so that lights give it depth. `cell` is the cell size of a sheet, `to` the new file (default: `<image>_n.png`). Only in a Studio on the user's machine.",
			object(
				json!({ "project": project, "path": { "type": "string" }, "to": { "type": "string" }, "cell": pair, "strength": { "type": "number" } }),
				&["path"],
				false,
			),
			false,
		),
		tool(
			"read_tilemap",
			"A tilemap: its sprite sheet, its rows of tile numbers (`.` is none; flips are not shown) and a picture.",
			object(json!({ "project": project, "path": { "type": "string" } }), &["path"], false),
			true,
		),
		tool(
			"paint_tilemap",
			"Paints on a .mtilemap.ron, or makes it when `size` and `sheet` are given, and gives a picture of the result. All steps are done, or none. The steps are those of draw_image without `outline`, with a `tile` (its number in the sheet from 0, or null for none) in place of a color; `rows` hold tile numbers with spaces between them. Only in a Studio on the user's machine.",
			object(
				json!({ "project": project, "path": { "type": "string" }, "size": pair, "sheet": { "type": "string" }, "steps": steps }),
				&["path", "steps"],
				false,
			),
			false,
		),
		tool(
			"compile",
			"Compiles what changed in the project and gives the errors of scripts, shaders and scenes. Only in a Studio on the user's machine.",
			object(json!({ "project": project, "force": { "type": "boolean" } }), &[], false),
			false,
		),
		tool(
			"run_game",
			"Compiles and runs the game in a window of its own for `frames` frames of 1/60 s (default 60), then gives a picture of the last one and what the game logged. It runs the saved files: save_scene first. Only in a Studio on the user's machine.",
			object(
				json!({ "project": project, "scene": { "type": "string", "description": "Default: the start scene" }, "frames": { "type": "integer", "minimum": 1 } }),
				&[],
				false,
			),
			false,
		),
		tool(
			"read_activity",
			"The latest things done on the server (edits, saves, people coming and going), oldest first.",
			object(json!({ "limit": { "type": "integer", "minimum": 1 } }), &[], false),
			true,
		),
		tool(
			"create_entity",
			"Adds an entity to the scene, or as a child of `parent`. `rotation` is in degrees. `components` maps component names to text values (fields left out keep their defaults). Returns its reference.",
			object(new_entity.clone(), &[], true),
			false,
		),
		tool(
			"create_entities",
			"Adds many entities in one step, each given like in create_entity; a `parent` may name one before it in the list. Adds all or none.",
			object(
				json!({ "entities": { "type": "array", "items": { "type": "object", "properties": new_entity } } }),
				&["entities"],
				true,
			),
			false,
		),
		tool(
			"delete_entity",
			"Deletes an entity with its children.",
			object(json!({ "entity": entity }), &["entity"], true),
			false,
		),
		tool(
			"set_component",
			"Sets a component on an entity (adding it when missing). `value` is text such as `(intensity: 4.0, color: (1.0, 0.5, 0.2))`; only the given fields change unless `replace` is true.",
			object(
				json!({
					"entity": entity,
					"component": { "type": "string" },
					"value": { "type": "string" },
					"replace": { "type": "boolean" },
				}),
				&["entity", "component", "value"],
				true,
			),
			false,
		),
		tool(
			"remove_component",
			"Removes a component from an entity.",
			object(
				json!({ "entity": entity, "component": { "type": "string" } }),
				&["entity", "component"],
				true,
			),
			false,
		),
		tool(
			"set_transform",
			"Moves, rotates (Euler angles in degrees) or scales an entity relative to its parent; parts left out stay.",
			object(
				json!({ "entity": entity, "position": vec3, "rotation": vec3, "scale": vec3 }),
				&["entity"],
				true,
			),
			false,
		),
		tool(
			"rename_entity",
			"Renames an entity.",
			object(json!({ "entity": entity, "name": { "type": "string" } }), &["entity", "name"], true),
			false,
		),
		tool(
			"select_entity",
			"Shows the others which entity you are working on (or none when `entity` is left out).",
			object(json!({ "entity": entity }), &[], true),
			false,
		),
		tool("save_scene", "Saves the scene to its file.", object(json!({}), &[], true), false),
		tool("undo", "Undoes your last edit in the scene.", object(json!({}), &[], true), false),
		tool("redo", "Redoes your last undone edit.", object(json!({}), &[], true), false),
	]
}


pub(crate) fn call(host: &Host, session: SessionId, name: &str, args: &Value) -> ToolResult {
	let project = |host: &Host| match opt_str(args, "project") {
		Some(p) => Ok(p.to_string()),
		None => host.only_project(),
	};
	match name {
		"read_file" => programs::read_file(host.project_dir(&project(host)?)?, str_arg(args, "path")?),
		"write_file" => {
			host.allow_programs(session)?;
			let project = project(host)?;
			let path = str_arg(args, "path")?;
			if host.open_scenes().iter().any(|(k, ..)| k.project == project && k.path == path) {
				return Err(format!("`{path}` is open; change it with the scene tools"));
			}
			programs::write_file(host.project_dir(&project)?, path, str_arg(args, "content")?)
		}
		"read_image" => paint::read_image(host.project_dir(&project(host)?)?, str_arg(args, "path")?),
		"read_tilemap" => paint::read_tilemap(host.project_dir(&project(host)?)?, str_arg(args, "path")?),
		"draw_image" | "make_normal_map" | "paint_tilemap" => {
			host.allow_programs(session)?;
			let draw = match name {
				"draw_image" => paint::draw_image,
				"make_normal_map" => paint::make_normal_map,
				_ => paint::paint_tilemap,
			};
			draw(host.project_dir(&project(host)?)?, str_arg(args, "path")?, args)
		}
		"compile" => {
			host.allow_programs(session)?;
			programs::compile(host.project_dir(&project(host)?)?, flag(args, "force"))
		}
		"run_game" => {
			host.allow_programs(session)?;
			let frames = args.get("frames").and_then(Value::as_u64).unwrap_or(60);
			programs::run_game(host.project_dir(&project(host)?)?, opt_str(args, "scene"), frames)
		}
		_ => call_editor(host, session, name, args).map(Into::into),
	}
}

fn call_editor(host: &Host, session: SessionId, name: &str, args: &Value) -> Result<Value, String> {
	let scene = |host: &Host| host.resolve(session, opt_str(args, "project"), opt_str(args, "scene"));
	match name {
		"list_projects" => Ok(json!({ "projects": host.projects() })),
		"list_scenes" => list_scenes(host, opt_str(args, "project")),
		"open_scene" => {
			let key = scene(host)?;
			host.set_current(session, &key);
			scene_info(host, &key)
		}
		"scene_info" => scene_info(host, &scene(host)?),
		"list_entities" => host.read(&scene(host)?, |s| list_entities(s.doc_mut()))?,
		"get_entity" => {
			let key = scene(host)?;
			host.read(&key, |s| {
				let locks = s.locks();
				get_entity(s.doc_mut(), args, &locks)
			})?
		}
		"get_selection" => {
			let key = scene(host)?;
			let people = host.read(&key, |s| s.presence())?;
			let selections: Vec<Value> = people
				.iter()
				.filter(|p| p.actor.session != session)
				.map(|p| json!({ "who": p.actor.label(), "person": p.actor.kind == ActorKind::Human, "entity": p.entity }))
				.collect();
			Ok(json!({ "selections": selections }))
		}
		"list_components" => list_components(),
		"describe_component" => describe_component(str_arg(args, "component")?),
		"list_assets" => {
			let project = match opt_str(args, "project") {
				Some(p) => p.to_string(),
				None => host.only_project()?,
			};
			let files = list_files(host.project_dir(&project)?, opt_str(args, "dir"), opt_str(args, "query"))?;
			Ok(json!({ "files": files.0, "truncated": files.1 }))
		}
		"read_activity" => {
			let limit = args.get("limit").and_then(Value::as_u64).unwrap_or(50) as usize;
			Ok(json!({ "lines": host.activity(limit) }))
		}
		"create_entity" => {
			let key = scene(host)?;
			let created = host.edit(session, &key, "Add Entity", |tx| create_entity(tx, args))?;
			Ok(created)
		}
		"create_entities" => {
			let key = scene(host)?;
			let list = args.get("entities").and_then(Value::as_array).ok_or("`entities` (a list) is required")?;
			let created = host.edit(session, &key, &format!("Add {} Entities", list.len()), |tx| {
				list
					.iter()
					.enumerate()
					.map(|(i, one)| create_entity(tx, one).map_err(|e| format!("entity {i}: {e}; nothing was added")))
					.collect::<Result<Vec<_>, String>>()
			})?;
			Ok(json!({ "created": created }))
		}
		"delete_entity" => {
			let key = scene(host)?;
			let name = host.edit(session, &key, "Delete Entity", |tx| {
				let found = find(tx.doc(), str_arg(args, "entity")?)?;
				tx.remove_node(&found.source)
			})?;
			Ok(json!({ "deleted": name }))
		}
		"set_component" => {
			let key = scene(host)?;
			let component = str_arg(args, "component")?;
			let value = parse_value(str_arg(args, "value")?)?;
			let replace = flag(args, "replace");
			let full = host.edit(session, &key, &format!("Set {component}"), |tx| {
				let found = find(tx.doc(), str_arg(args, "entity")?)?;
				write_component(tx, &found, component, &value, replace)
			})?;
			Ok(json!({ "component": component, "value": value_text(&full) }))
		}
		"remove_component" => {
			let key = scene(host)?;
			let component = str_arg(args, "component")?;
			host.edit(session, &key, &format!("Remove {component}"), |tx| {
				let found = find(tx.doc(), str_arg(args, "entity")?)?;
				let info = check_component(tx.doc(), &found, component)?;
				if tx.doc().node_component(&found.source, component).is_none() {
					return Err(format!("The entity has no `{component}`"));
				}
				tx.remove_node_component(&found.source, info.name())
			})?;
			Ok(json!({ "removed": component }))
		}
		"set_transform" => {
			let key = scene(host)?;
			let patch = transform_patch(args)?;
			if patch.is_empty() {
				return Err("Give `position`, `rotation` or `scale`".into());
			}
			let full = host.edit(session, &key, "Move Entity", |tx| {
				let found = find(tx.doc(), str_arg(args, "entity")?)?;
				write_component(tx, &found, LocalTransform::NAME, &RValue::Struct(patch), false)
			})?;
			Ok(json!({ "transform": value_text(&full) }))
		}
		"rename_entity" => {
			let key = scene(host)?;
			let new_name = str_arg(args, "name")?;
			host.edit(session, &key, "Rename Entity", |tx| {
				let found = find(tx.doc(), str_arg(args, "entity")?)?;
				write_component(tx, &found, Name::NAME, &RValue::String(new_name.to_string()), true)
			})?;
			Ok(json!({ "renamed": new_name }))
		}
		"select_entity" => {
			let key = scene(host)?;
			let entity = match opt_str(args, "entity") {
				Some(r) => Some(host.read(&key, |s| find(s.doc_mut(), r).map(|_| r.to_string()))??),
				None => None,
			};
			host.select(session, &key, entity.clone())?;
			Ok(json!({ "entity": entity }))
		}
		"save_scene" => {
			let key = scene(host)?;
			host.save(session, &key)?;
			Ok(Value::String(format!("Saved {}", key.path)))
		}
		"undo" | "redo" => {
			let key = scene(host)?;
			Ok(Value::String(host.undo(session, &key, name == "redo")?))
		}
		other => Err(format!("Unknown tool `{other}`")),
	}
}


/// The fields of a transform that the arguments give.
fn transform_patch(args: &Value) -> Result<Vec<(String, RValue)>, String> {
	let mut patch = Vec::new();
	if let Some(p) = opt_vec3(args, "position")? {
		patch.push(("translation".to_string(), RValue::Vec3(p)));
	}
	if let Some(r) = opt_vec3(args, "rotation")? {
		patch.push(("rotation".to_string(), RValue::Vec4(euler_deg_to_quat(r))));
	}
	if let Some(s) = opt_vec3(args, "scale")? {
		patch.push(("scale".to_string(), RValue::Vec3(s)));
	}
	Ok(patch)
}

fn flag(args: &Value, key: &str) -> bool {
	args.get(key).and_then(Value::as_bool).unwrap_or(false)
}

fn str_arg<'a>(args: &'a Value, key: &str) -> Result<&'a str, String> {
	args
		.get(key)
		.and_then(Value::as_str)
		.ok_or_else(|| format!("`{key}` (a string) is required"))
}

fn opt_str<'a>(args: &'a Value, key: &str) -> Option<&'a str> {
	args.get(key).and_then(Value::as_str)
}

fn opt_vec3(args: &Value, key: &str) -> Result<Option<[f32; 3]>, String> {
	let Some(v) = args.get(key).filter(|v| !v.is_null()) else {
		return Ok(None);
	};
	let items = v
		.as_array()
		.filter(|a| a.len() == 3)
		.ok_or_else(|| format!("`{key}` must be three numbers"))?;
	let mut out = [0.0; 3];
	for (o, item) in out.iter_mut().zip(items) {
		*o = item.as_f64().ok_or_else(|| format!("`{key}` must be three numbers"))? as f32;
	}
	Ok(Some(out))
}

fn parse_value(src: &str) -> Result<RValue, String> {
	text::from_text(src).map_err(|e| format!("Cannot read the value: {e}"))
}

fn value_text(value: &RValue) -> String {
	text::to_text(value)
}

/// XYZ Euler angles in degrees to a quaternion `(x, y, z, w)`, the inspector's convention.
fn euler_deg_to_quat(euler_deg: [f32; 3]) -> [f32; 4] {
	let (sr, cr) = (euler_deg[0].to_radians() * 0.5).sin_cos();
	let (sp, cp) = (euler_deg[1].to_radians() * 0.5).sin_cos();
	let (sy, cy) = (euler_deg[2].to_radians() * 0.5).sin_cos();
	let q = [
		sr * cp * cy - cr * sp * sy,
		cr * sp * cy + sr * cp * sy,
		cr * cp * sy - sr * sp * cy,
		cr * cp * cy + sr * sp * sy,
	];
	let len = q.iter().map(|c| c * c).sum::<f32>().sqrt().max(1e-6);
	q.map(|c| c / len)
}


fn scene_info(host: &Host, key: &SceneKey) -> Result<Value, String> {
	host.read(key, |s| {
		let people: Vec<Value> = s
			.presence()
			.iter()
			.map(|p| json!({ "who": p.actor.label(), "person": p.actor.kind == ActorKind::Human, "selected": p.entity }))
			.collect();
		let locks: Vec<Value> = s
			.locks()
			.iter()
			.map(|l| json!({ "entity": l.key.entity, "component": l.key.component, "by": l.holder.label() }))
			.collect();
		json!({
			"project": key.project,
			"scene": key.path,
			"prefab": s.doc().is_prefab(),
			"unsaved_changes": s.dirty(),
			"version": s.version(),
			"entities": s.doc().flatten().len(),
			"people": people,
			"locks": locks,
		})
	})
}

fn list_scenes(host: &Host, project: Option<&str>) -> Result<Value, String> {
	let open: Vec<Value> = host
		.open_scenes()
		.into_iter()
		.map(|(k, dirty, people)| json!({ "project": k.project, "scene": k.path, "unsaved_changes": dirty, "people": people }))
		.collect();
	let project = match project {
		Some(p) => p.to_string(),
		None => host.only_project()?,
	};
	let (files, _) = list_files(host.project_dir(&project)?, None, None)?;
	let scenes: Vec<String> = files
		.into_iter()
		.filter(|f| f.ends_with(".mscene.ron") || f.ends_with(".mprefab.ron"))
		.collect();
	Ok(json!({ "open": open, "project": project, "files": scenes }))
}


fn node_json(doc: &SceneDoc, node: &Node, index: usize) -> Value {
	let mut out = json!({
		"ref": node_ref(doc, &node.source),
		"name": display_name(&node.entity, index),
		"components": node.entity.components.iter().map(|(n, _)| n).collect::<Vec<_>>(),
	});
	if let Some(prefab) = &node.entity.prefab {
		out["prefab"] = json!(prefab);
	}
	if node.source == NodeSource::ReadOnly {
		out["read_only"] = json!(true);
	}
	if !node.children.is_empty() {
		out["children"] = node.children.iter().enumerate().map(|(i, c)| node_json(doc, c, i)).collect();
	}
	out
}

fn display_name(entity: &EntityDocument, index: usize) -> String {
	match entity.name() {
		Some(name) if !name.trim().is_empty() => name.to_string(),
		_ => format!("Entity #{index}"),
	}
}

fn list_entities(doc: &mut SceneDoc) -> Result<Value, String> {
	let nodes = doc.view();
	let entities: Vec<Value> = nodes.iter().enumerate().map(|(i, n)| node_json(doc, n, i)).collect();
	Ok(json!({ "scene": doc.path(), "entities": entities }))
}


fn node_at(doc: &mut SceneDoc, found: &Found) -> Result<Node, String> {
	doc.node_at(found.root, &found.positions).ok_or_else(|| "The entity is gone".into())
}

fn get_entity(doc: &mut SceneDoc, args: &Value, locks: &[Lock]) -> Result<Value, String> {
	let found = find(doc, str_arg(args, "entity")?)?;
	let full = flag(args, "full");
	let node = node_at(doc, &found)?;
	let mut components = serde_json::Map::new();
	for (name, value) in &node.entity.components {
		let shown = match registry().get(name) {
			Some(info) if full => info.complete(value).unwrap_or_else(|_| value.clone()),
			Some(info) => value.minimal(&info.default_value()),
			None => value.clone(),
		};
		components.insert(name.clone(), Value::String(value_text(&shown)));
	}
	let mut out = json!({
		"ref": node_ref(doc, &node.source),
		"name": display_name(&node.entity, 0),
		"components": components,
		"children": node.children.iter().map(|c| node_ref(doc, &c.source)).collect::<Vec<_>>(),
	});
	if let Some(prefab) = &node.entity.prefab {
		out["prefab"] = json!(prefab);
	}
	if !node.overridden.is_empty() {
		out["overridden"] = json!(node.overridden);
	}
	if node.source == NodeSource::ReadOnly {
		out["read_only"] = json!(true);
	}
	if let Some(id) = node.entity.id {
		let held: Vec<Value> = locks
			.iter()
			.filter(|l| l.key.entity == id)
			.map(|l| json!({ "component": l.key.component, "by": l.holder.label() }))
			.collect();
		if !held.is_empty() {
			out["being_edited"] = json!(held);
		}
	}
	Ok(out)
}


fn list_components() -> Result<Value, String> {
	let mut names: Vec<Value> = registry()
		.iter()
		.map(|info| json!({ "name": info.name(), "scene_setting": is_scene_setting(info.name()) }))
		.collect();
	names.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
	Ok(json!({ "components": names }))
}

fn type_text(ty: &TypeInfo) -> String {
	match ty {
		TypeInfo::Bool => "bool".into(),
		TypeInfo::Int { min, max } if *min == i64::MIN && *max == i64::MAX => "int".into(),
		TypeInfo::Int { min, max } => format!("int {min}..={max}"),
		TypeInfo::Float => "float".into(),
		TypeInfo::String => "string".into(),
		TypeInfo::Vec2 => "(x, y)".into(),
		TypeInfo::Vec3 => "(x, y, z)".into(),
		TypeInfo::Vec4 => "(x, y, z, w)".into(),
		TypeInfo::Quat => "quaternion (x, y, z, w)".into(),
		TypeInfo::Color => "color (r, g, b, a)".into(),
		TypeInfo::Entity => "Entity(id)".into(),
		TypeInfo::Enum(e) => e
			.variants
			.iter()
			.map(|v| match v.fields.is_empty() {
				true => v.name.to_string(),
				false => format!("{}({})", v.name, fields_text(&v.fields)),
			})
			.collect::<Vec<_>>()
			.join(" | "),
		TypeInfo::Struct(s) => format!("({})", fields_text(&s.fields)),
		TypeInfo::List(inner) => format!("[{}]", type_text(inner)),
		TypeInfo::Option(inner) => format!("None | {}", type_text(inner)),
	}
}

fn fields_text(fields: &[FieldInfo]) -> String {
	fields
		.iter()
		.map(|f| format!("{}: {}", f.name, type_text(&f.ty)))
		.collect::<Vec<_>>()
		.join(", ")
}

fn describe_component(name: &str) -> Result<Value, String> {
	let info = registry()
		.get(name)
		.ok_or_else(|| format!("No component `{name}`; list_components names them"))?;
	let fields = match info.type_info() {
		TypeInfo::Struct(s) => s
			.fields
			.iter()
			.filter(|f| !f.attrs.hidden)
			.map(|f| {
				let mut field = json!({ "name": f.name, "type": type_text(&f.ty) });
				if let Some(doc) = f.attrs.doc {
					field["doc"] = json!(doc);
				}
				if let Some((lo, hi)) = f.attrs.range {
					field["range"] = json!([lo, hi]);
				}
				if let Some(ext) = f.attrs.asset {
					field["asset"] = json!(if ext.is_empty() { "any project file" } else { ext });
				}
				field
			})
			.collect(),
		other => json!([{ "name": "(value)", "type": type_text(&other) }]),
	};
	Ok(json!({
		"component": info.name(),
		"scene_setting": is_scene_setting(info.name()),
		"fields": fields,
		"default": value_text(&info.default_value()),
	}))
}


/// Project files below `dir` containing `query`; true when cut at [`MAX_ASSETS`].
fn list_files(project_dir: &Path, dir: Option<&str>, query: Option<&str>) -> Result<(Vec<String>, bool), String> {
	let start = match dir {
		Some(d) if d.contains("..") => return Err("`dir` must stay inside the project".into()),
		Some(d) => project_dir.join(d.trim_matches('/')),
		None => project_dir.to_path_buf(),
	};
	let needle = query.map(str::to_lowercase);
	let mut files = Vec::new();
	let mut stack = vec![start.clone()];
	while let Some(folder) = stack.pop() {
		let entries = match std::fs::read_dir(&folder) {
			Ok(entries) => entries,
			Err(e) if folder == start => return Err(format!("Cannot list `{}`: {e}", folder.display())),
			Err(_) => continue,
		};
		for entry in entries.flatten() {
			let path = entry.path();
			if entry.file_name().to_string_lossy().starts_with('.') {
				continue;
			}
			let rel = path.strip_prefix(project_dir).unwrap_or(&path).to_string_lossy().replace('\\', "/");
			if path.is_dir() {
				if rel != "target" {
					stack.push(path);
				}
			} else if needle.as_ref().is_none_or(|n| rel.to_lowercase().contains(n)) {
				if files.len() >= MAX_ASSETS {
					files.sort();
					return Ok((files, true));
				}
				files.push(rel);
			}
		}
	}
	files.sort();
	Ok((files, false))
}


/// Checks that `component` may go on the node.
fn check_component(doc: &mut SceneDoc, found: &Found, component: &str) -> Result<&'static ComponentInfo, String> {
	let info = registry()
		.get(component)
		.ok_or_else(|| format!("No component `{component}`; list_components names them"))?;
	if found.source == NodeSource::ReadOnly {
		return Err("The entity belongs to a nested prefab; edit it in its own prefab".into());
	}
	if is_scene_setting(component) && !node_at(doc, found).is_ok_and(|n| holds_scene_settings(&n.entity)) {
		return Err(format!(
			"`{component}` is a scene setting; set it on the scene's Environment entity"
		));
	}
	Ok(info)
}

/// Patches (or with `replace`, replaces) a node's component the way the inspector does.
fn write_component(tx: &mut Tx, found: &Found, component: &str, value: &RValue, replace: bool) -> Result<RValue, String> {
	let info = check_component(tx.doc(), found, component)?;
	let given = if replace {
		value.clone()
	} else {
		let saved = tx
			.doc()
			.node_component(&found.source, component)
			.unwrap_or_else(|| info.default_value());
		info.complete(&saved).map_err(|e| format!("{e:?}"))?.patched(value)
	};
	let full = info.complete(&given).map_err(|e| format!("Invalid `{component}` value: {e:?}"))?;
	tx.set_node_component(&found.source, info.name(), full.clone())?;
	Ok(full)
}


fn create_entity(tx: &mut Tx, args: &Value) -> Result<Value, String> {
	let parent = match opt_str(args, "parent") {
		Some(reference) => match find(tx.doc(), reference)?.source {
			NodeSource::Own(path) => Some(path),
			_ => return Err("Children can only be added to the scene's own entities, not inside a prefab instance".into()),
		},
		None => None,
	};
	let index = tx.doc().entities.len() + 1;
	let name = opt_str(args, "name").map_or_else(|| format!("Entity_{index:02}"), str::to_string);
	let mut entity = new_entity(name.clone(), Vec3::ZERO, Vec::new());
	let transform = registry().get(LocalTransform::NAME).ok_or("No transform component")?;
	let full = transform
		.complete(&transform.default_value().patched(&RValue::Struct(transform_patch(args)?)))
		.map_err(|e| format!("Invalid transform: {e:?}"))?;
	entity.set_component(transform.name(), full.minimal(&transform.default_value()));
	if let Some(map) = args.get("components").and_then(Value::as_object) {
		for (component, value) in map {
			let info = registry()
				.get(component)
				.ok_or_else(|| format!("No component `{component}`; list_components names them"))?;
			let src = value.as_str().ok_or_else(|| format!("The value of `{component}` must be text"))?;
			let full = info
				.complete(&parse_value(src)?)
				.map_err(|e| format!("Invalid `{component}` value: {e:?}"))?;
			entity.set_component(info.name(), full.minimal(&info.default_value()));
		}
	}
	let path = tx.insert_entity(parent.as_deref(), entity)?;
	let reference = node_ref(tx.doc(), &NodeSource::Own(path));
	Ok(json!({ "ref": reference, "name": name }))
}
