// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın
//! Project files in the File System panel: opening, creating, copying and deleting them.


use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use mochi::ecs::Component;
use mochi::math::Vec3;
use mochi::reflect::Reflect;
use mochi::rendering::{MeshSource, Model, Sprite, SpriteAnimator, Tilemap};
use mochi_editor::scene_doc::{component, new_entity};
use mochi_files::document::EntityDocument;
use mochi_nimbus::AssetKind;
use mochi_files::msprite::SpriteSheet;
use nimbus::core::{Anchor, TaskQueue, UiTree};
use nimbus::ext::inspector::{Prompt, open_prompt};
use nimbus::math::{Color, Vec2};
use nimbus::ui::{Button, ButtonVariant, ContextMenu, PopupItem, VBox};

use crate::preview::{ImageView, Shape, Subject};
use super::asset_browser::{refresh_after, reveal_in_file_manager};
use super::commands::{open_scene_in_viewport_tab, push_refresh, refuse};
use super::scene::NodeSource;
use super::selection::menu_item;
use super::inspector::fields::{insert_label, insert_section};
use super::state::{EditorState, clear_children, scene_title};


/// A kind of file that Studio can create: folder, extension and first content.
struct Template {
	id: &'static str,
	title: &'static str,
	dir: &'static str,
	ext: &'static str,
	content: &'static str,
}

const TEMPLATES: &[Template] = &[
	Template { id: "NewScene", title: "Scene", dir: "scenes", ext: ".mscene.ron", content: include_str!("../../templates/scene.mscene.ron") },
	Template { id: "NewScript", title: "Script", dir: "scripts", ext: ".qw", content: include_str!("../../templates/script.qw") },
	Template { id: "NewMaterial", title: "Material", dir: "materials", ext: ".mmaterial.ron", content: "(\n\tbase_color: (0.8, 0.8, 0.8, 1.0),\n\troughness: 0.6,\n\tmetallic: 0.0,\n)\n" },
	Template { id: "NewShader", title: "Surface Shader", dir: "shaders", ext: ".qw", content: include_str!("../../templates/surface.qw") },
	Template { id: "NewSheet", title: "Sprite Sheet", dir: "sprites", ext: ".msprite.ron", content: "SpriteSheet(\n\ttexture: \"\",\n\tgrid: (cell: (16, 16)),\n)\n" },
	Template { id: "NewGraph", title: "Animation Graph", dir: "anims", ext: ".manimgraph.ron", content: "AnimGraph(\n\tlayers: [\n\t\t(name: \"Base\", states: [(name: \"Idle\", motion: Clip(\"Idle\"))]),\n\t],\n)\n" },
	Template { id: "NewTimeline", title: "Timeline", dir: "anims", ext: ".mtimeline.ron", content: "Timeline(\n\tduration: 2.0,\n)\n" },
	Template { id: "NewImage", title: "Pixel Image", dir: "textures", ext: ".png", content: "" },
	Template { id: "NewTilemap", title: "Tilemap", dir: "maps", ext: ".mtilemap.ron", content: "Tilemap(\n\tsheet: \"\",\n\trows: [\n\t\t\".\",\n\t],\n)\n" },
];

fn slashes(path: &Path) -> String {
	path.to_string_lossy().replace('\\', "/")
}

/// The project path of a File System item (`file:res://a/b.png`) and whether it is a folder.
pub fn parse_item(id: &str) -> Option<(String, bool)> {
	let (uri, dir) = match id.strip_prefix("file:") {
		Some(uri) => (uri, false),
		None => (id.strip_prefix("dir:")?, true),
	};
	Some((mochi::asset::VfsPath::parse(uri).ok()?.rel, dir))
}

/// File name and its whole extension: `rock` and `.mmaterial.ron`.
fn split_name(name: &str) -> (&str, &str) {
	name.find('.').filter(|&i| i > 0).map_or((name, ""), |i| name.split_at(i))
}

/// `rel`, or the first of `rel 2`, `rel_3`, ... that does not exist yet.
fn free_path(project: &Path, dir: &str, stem: &str, ext: &str) -> String {
	let join = |name: String| if dir.is_empty() { name } else { format!("{dir}/{name}") };
	let base = stem.trim_end_matches(|c: char| c.is_ascii_digit()).trim_end_matches('_');
	let names = std::iter::once(format!("{stem}{ext}")).chain((2..).map(|n| format!("{base}_{n}{ext}")));
	names.map(join).find(|p| !project.join(p).exists()).expect("some number is free")
}

/// Text files of the project that name `rel`.
fn files_using(project: &Path, rel: &str) -> Vec<String> {
	fn walk(root: &Path, dir: &Path, rel: &str, out: &mut Vec<String>) {
		for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
			let (path, name) = (entry.path(), entry.file_name().to_string_lossy().into_owned());
			if path.is_dir() {
				if !name.starts_with('.') && name != "target" && name != "build" {
					walk(root, &path, rel, out);
				}
			} else if (name.ends_with(".ron") || name.ends_with(".qw")) && !name.ends_with(".meta.ron") {
				let own = path.strip_prefix(root).map(slashes).unwrap_or_default();
				let inside = own == rel || own.starts_with(&format!("{rel}/"));
				if !inside && fs::read_to_string(&path).is_ok_and(|text| text.contains(&format!("\"{rel}"))) {
					out.push(own);
				}
			}
		}
	}
	let mut out = Vec::new();
	walk(project, project, rel, &mut out);
	out.sort();
	out
}

impl EditorState {
	fn project_dir(&self) -> PathBuf {
		self.entry.project_dir.clone()
	}

	fn create_file(&self, template: &Template, rel: &str) -> Result<String, String> {
		self.session.local_files()?;
		let rel = format!("{}{}", rel.trim_end_matches(template.ext), template.ext);
		let path = self.project_dir().join(&rel);
		if !path.starts_with(self.project_dir()) || rel.contains("..") {
			return Err(format!("{rel} is not inside the project"));
		}
		if path.exists() {
			return Err(format!("{rel} already exists"));
		}
		if let Some(dir) = path.parent() {
			fs::create_dir_all(dir).map_err(|e| format!("Cannot create the folder of {rel}: {e}"))?;
		}
		let content = if template.ext == ".png" {
			mochi_paint::save_bytes(&mochi_paint::Pixels::new(32, 32))?
		} else {
			template.content.as_bytes().to_vec()
		};
		fs::write(&path, content).map_err(|e| format!("Cannot write {rel}: {e}"))?;
		Ok(rel)
	}

	fn duplicate_file(&self, rel: &str) -> Result<String, String> {
		self.session.local_files()?;
		let (dir, name) = rel.rsplit_once('/').unwrap_or(("", rel));
		let (stem, ext) = split_name(name);
		let copy = free_path(&self.project_dir(), dir, stem, ext);
		fs::copy(self.project_dir().join(rel), self.project_dir().join(&copy)).map_err(|e| format!("Cannot copy {rel}: {e}"))?;
		Ok(copy)
	}

	fn delete_path(&self, rel: &str) -> Result<(), String> {
		self.session.local_files()?;
		let path = self.project_dir().join(rel);
		let open = |t: &super::state::OpenSceneTab| t.entry.scene_path.starts_with(&path);
		if rel.is_empty() || rel == "mochi.ron" {
			return Err("The project itself cannot be deleted here".into());
		}
		if self.open_scenes.iter().any(open) {
			return Err(format!("{rel} is open; close its scene first"));
		}
		let done = if path.is_dir() { fs::remove_dir_all(&path) } else { fs::remove_file(&path) };
		done.map_err(|e| format!("Cannot delete {rel}: {e}"))?;
		for sidecar in ["meta.ron", "meta"] {
			let _ = fs::remove_file(PathBuf::from(format!("{}.{sidecar}", path.display())));
		}
		Ok(())
	}

	/// Copies files from outside the project into `dir`. Returns their project paths.
	pub fn import_files(&self, dir: &str, files: &[PathBuf]) -> Result<Vec<String>, String> {
		self.session.local_files()?;
		let project = self.project_dir();
		let mut imported = Vec::new();
		for file in files {
			if let Ok(rel) = file.strip_prefix(&project) {
				imported.push(slashes(rel));
				continue;
			}
			let name = file.file_name().ok_or("Invalid file name")?.to_string_lossy().into_owned();
			let dir = if dir.is_empty() { default_dir(AssetKind::from_path(file)) } else { dir };
			let (stem, ext) = split_name(&name);
			let rel = free_path(&project, dir, stem, ext);
			fs::create_dir_all(project.join(dir)).map_err(|e| format!("Cannot create {dir}: {e}"))?;
			fs::copy(file, project.join(&rel)).map_err(|e| format!("Cannot copy {}: {e}", file.display()))?;
			imported.push(rel);
		}
		Ok(imported)
	}

	/// The entity that shows the file in a scene.
	fn entity_for(&self, rel: &str) -> Result<EntityDocument, String> {
		let label = scene_title(Path::new(rel));
		let with = |components| new_entity(label.clone(), Vec3::ZERO, components);
		let path = rel.to_string();
		Ok(match AssetKind::from_path(rel) {
			AssetKind::Prefab => {
				let text = fs::read_to_string(self.project_dir().join(rel)).map_err(|e| format!("{rel}: {e}"))?;
				mochi_files::document::Document::from_text(&text).map_err(|e| format!("{rel}: {e}"))?;
				let mut instance = with(Vec::new());
				instance.prefab = Some(path);
				instance
			}
			AssetKind::Model => with(vec![component(Model::new(MeshSource::asset(path)))]),
			AssetKind::Texture => with(vec![component(Sprite { size: [0.0, 1.0], ..Sprite::new(path) })]),
			AssetKind::SpriteSheet => with(vec![
				component(Sprite { size: [0.0, 1.0], ..Default::default() }),
				component(SpriteAnimator { sheet: path, ..Default::default() }),
			]),
			AssetKind::Tilemap => with(vec![component(Sprite { size: [1.0, 1.0], ..Default::default() }), component(Tilemap { map: path })]),
			AssetKind::Script => with(vec![component(mochi::script::ScriptComponent::new(path))]),
			AssetKind::Audio => with(vec![component(mochi::audio::AudioSource { clip: path, ..Default::default() })]),
			AssetKind::Timeline => with(vec![component(mochi::animation::TimelinePlayer { timeline: path, ..Default::default() })]),
			_ => return Err(format!("{rel} is not something to put into a scene")),
		})
	}

	/// Puts the file into the scene as a new entity at `at`, and selects it.
	pub fn add_file_to_scene(&mut self, rel: &str, at: Vec3<f32>) -> Result<String, String> {
		let mut entity = self.entity_for(rel)?;
		let mut placed = mochi_editor::scene_doc::transform(&entity);
		placed.translation = at;
		mochi_editor::scene_doc::set_transform(&mut entity, &placed);
		let path = self.add_entity(None, entity)?;
		self.select_paths(vec![path]);
		Ok(format!("Added {rel} to the scene"))
	}

	/// Gives the entity at `index` the material `rel`.
	fn assign_material(&mut self, index: usize, rel: &str) -> Result<String, String> {
		let source = NodeSource::Own(vec![index]);
		let value = self.node_component(&source, Model::NAME).ok_or("Drop a material on a model")?;
		let mut model = Model::from_value(&value).map_err(|e| e.to_string())?;
		model.materials = vec![rel.to_string()];
		self.set_node_component("Set Material", None, &source, Model::NAME, model.to_value())?;
		self.select_paths(vec![vec![index]]);
		Ok(format!("Material: {rel}"))
	}
}

fn default_dir(kind: AssetKind) -> &'static str {
	match kind {
		AssetKind::Scene => "scenes",
		AssetKind::Prefab => "prefabs",
		AssetKind::Model => "models",
		AssetKind::Material => "materials",
		AssetKind::Texture => "textures",
		AssetKind::Shader | AssetKind::PostEffect => "shaders",
		AssetKind::SpriteSheet => "sprites",
		AssetKind::Tilemap => "maps",
		AssetKind::AnimGraph | AssetKind::Timeline => "anims",
		AssetKind::Script => "scripts",
		AssetKind::Audio => "audio",
		AssetKind::Other => "files",
	}
}

fn show(state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue, result: Result<String, String>) {
	match result {
		Ok(msg) => push_refresh(state, tasks, "INFO", msg),
		Err(e) => refuse(state, tasks, e),
	}
}

/// Opens a project file in its editor, or in the program the system uses for it.
pub fn open_file(state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue, rel: &str) {
	let path = state.lock().unwrap().project_dir().join(rel);
	super::welcome::remember(state, tasks, rel);
	let (st, tk, rel) = (Arc::clone(state), tasks.clone(), rel.to_string());
	match AssetKind::from_path(&path) {
		AssetKind::Scene | AssetKind::Prefab => open_scene_in_viewport_tab(state, tasks, path),
		AssetKind::Material => tasks.push_tree(move |tree| super::material_editor::open_material_editor_tab(tree, &st, &tk, path)),
		AssetKind::Shader if rel.ends_with(".mshader.ron") => {
			tasks.push_tree(move |tree| super::shader_builder::open_shader_builder_file(tree, &st, &tk, path));
		}
		AssetKind::Texture if rel.to_ascii_lowercase().ends_with(".hdr") => {
			tasks.push_tree(move |tree| super::hdri_import::open_hdri_import_dialog(tree, &st, &tk, rel));
		}
		AssetKind::Texture if ["png", "bmp", "tga"].iter().any(|e| rel.to_ascii_lowercase().ends_with(e)) => {
			tasks.push_tree(move |tree| super::pixel_editor::open_pixel_tab(tree, &st, &tk, path));
		}
		AssetKind::SpriteSheet => tasks.push_tree(move |tree| super::sheet_editor::open_sheet_tab(tree, &st, &tk, path)),
		AssetKind::Tilemap => tasks.push_tree(move |tree| super::tile_editor::open_tile_tab(tree, &st, &tk, path)),
		AssetKind::AnimGraph => tasks.push_tree(move |tree| super::graph_editor::open_graph_tab(tree, &st, &tk, path)),
		AssetKind::Timeline => tasks.push_tree(move |tree| super::timeline_editor::open_timeline_tab(tree, &st, &tk, path)),
		AssetKind::Model => tasks.push_tree(move |tree| super::model_viewer::open_model_tab(tree, &st, &tk, path)),
		kind if kind == AssetKind::Script || is_text(&rel) => {
			tasks.push_tree(move |tree| super::code_tab::open_code_tab(tree, &st, &tk, path, None));
		}
		_ => match open_outside(&path) {
			Ok(()) => show(state, tasks, Ok(format!("Opened {rel}"))),
			Err(e) => refuse(state, tasks, format!("Cannot open {rel}: {e}")),
		},
	}
}

/// Shows a file in the Inspector: what it looks like, and what can be done with it.
pub fn show_file(tree: &mut UiTree, state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue, rel: &str) {
	let (ids, previews, project) = {
		let guard = state.lock().unwrap();
		let Some(ids) = guard.ids else { return };
		(ids, guard.previews.clone(), guard.project_dir())
	};
	let path = project.join(rel);
	let kind = AssetKind::from_path(&path);
	clear_children(tree, ids.inspector_content);
	let section = insert_section(tree, ids.inspector_content, rel.rsplit('/').next().unwrap_or(rel), true);
	let subject = match kind {
		AssetKind::Material => Some(Subject::Material { path: rel.to_string(), shape: Shape::Sphere }),
		AssetKind::Model => Some(Subject::Model { path: rel.to_string(), graph: None }),
		AssetKind::Prefab => Some(Subject::Document { path: rel.to_string() }),
		_ => None,
	};
	let image = match kind {
		AssetKind::Texture => Some(rel.to_string()),
		AssetKind::SpriteSheet => fs::read_to_string(&path).ok().and_then(|t| ron::from_str::<SpriteSheet>(&t).ok()).map(|s| s.texture),
		_ => None,
	};
	if subject.is_some() || image.is_some() {
		let view = ImageView::new(260.0);
		let view = if image.is_some() { view.checkered() } else { view.orbiting(previews.turner()) };
		let view = tree.insert_child(section, view);
		tree.set_anchor(view, Some(Anchor::TopFill));
		if let Some(subject) = subject {
			previews.show(view, subject, &project);
			let facts = tree.insert_child(section, VBox::builder().spacing(4.0).color(Color::TRANSPARENT).build());
			let mut shown = false;
			previews.watch(view, move |tree, info| {
				if !shown && kind == AssetKind::Model {
					super::model_viewer::show_facts(tree, facts, info);
					tree.needs_layout = true;
				}
				shown = true;
			});
		}
		if let Some(image) = image {
			if let Ok((w, h)) = image::image_dimensions(project.join(&image)) {
				insert_label(tree, section, &format!("{w} x {h} pixels"));
			}
			previews.show_image(view, project.join(image), kind == AssetKind::SpriteSheet);
		}
	}
	insert_label(tree, section, rel);
	if let Ok(meta) = fs::metadata(&path) {
		insert_label(tree, section, &format!("{:.1} KB on disk", meta.len() as f64 / 1024.0));
	}
	let users = files_using(&project, rel);
	if !users.is_empty() {
		insert_label(tree, section, &format!("Used by {}", users.join(", ")));
	}
	let (st, tk, file) = (Arc::clone(state), tasks.clone(), rel.to_string());
	let open = Button::builder().text("Open").variant(ButtonVariant::Filled).on_click(move || open_file(&st, &tk, &file));
	let open = tree.insert_child(section, open.build());
	tree.set_anchor(open, Some(Anchor::TopFill));
	tree.needs_layout = true;
	tree.needs_redraw = true;
}

fn is_text(rel: &str) -> bool {
	["qw", "ron", "txt", "md", "toml", "json", "conf", "csv", "gitignore"].iter().any(|e| rel.to_ascii_lowercase().ends_with(&format!(".{e}")))
}

fn open_outside(path: &Path) -> Result<(), String> {
	let program = if cfg!(target_os = "windows") {
		"explorer"
	} else if cfg!(target_os = "macos") {
		"open"
	} else {
		"xdg-open"
	};
	std::process::Command::new(program).arg(path).spawn().map(|_| ()).map_err(|e| e.to_string())
}

/// What the drop of `ids` (File System items or paths) at a point of the viewport does.
pub fn drop_on_viewport(state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue, ids: Vec<String>, x: f32, y: f32) {
	let mut files = Vec::new();
	let mut outside = Vec::new();
	for id in ids {
		match parse_item(&id) {
			Some((rel, false)) => files.push(rel),
			Some(_) => {}
			None if Path::new(&id).is_file() => outside.push(PathBuf::from(id)),
			None => {}
		}
	}
	let guard = state.lock().unwrap();
	if !outside.is_empty() {
		match guard.import_files("", &outside) {
			Ok(new) => files.extend(new),
			Err(e) => {
				drop(guard);
				refuse(state, tasks, e);
				return;
			}
		}
	}
	let (w, h) = guard.viewport_size;
	let Some((origin, dir)) = guard.camera.screen_ray(x, y, w as f32, h as f32) else { return };
	let at = guard.camera.drop_point(origin, dir);
	let (st, tk) = (Arc::clone(state), tasks.clone());
	guard.vp_ctrl.pick(origin, dir, move |hits| {
		for rel in &files {
			let result = {
				let mut s = st.lock().unwrap();
				match (AssetKind::from_path(rel), hits.first()) {
					(AssetKind::Material, Some(&index)) => s.assign_material(index, rel),
					(AssetKind::Material, None) => Err("Drop a material on a model".to_string()),
					(AssetKind::Scene, _) => Err("Double-click a scene to open it".to_string()),
					_ => s.add_file_to_scene(rel, at),
				}
			};
			refresh_after(&st, &tk, result);
		}
	});
}

/// Asks for the path of a new file; `id` names one of [`TEMPLATES`].
pub fn new_file(state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue, id: &str) {
	let Some(template) = TEMPLATES.iter().find(|t| t.id == id) else { return };
	let (state, own) = (Arc::clone(state), tasks.clone());
	tasks.push_tree(move |tree| open_new_file(tree, &state, &own, template, None));
}

fn open_new_file(tree: &mut UiTree, state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue, template: &'static Template, dir: Option<String>) {
	let project = state.lock().unwrap().project_dir();
	let dir = dir.filter(|d| !d.is_empty()).unwrap_or_else(|| template.dir.to_string());
	let stem = template.title.to_lowercase().replace(' ', "_");
	let input = free_path(&project, &dir, &stem, template.ext);
	let prompt = Prompt {
		title: format!("New {}", template.title),
		message: "Path in the project:".into(),
		input: Some(input.trim_end_matches(template.ext).to_string()),
		ok: "Create".into(),
	};
	let (state, tasks_ok) = (Arc::clone(state), tasks.clone());
	open_prompt(tree, prompt, move |rel| {
		let result = state.lock().unwrap().create_file(template, &rel);
		if let Ok(rel) = &result {
			open_file(&state, &tasks_ok, rel);
		}
		refresh_after(&state, &tasks_ok, result.map(|rel| format!("Created {rel}")));
	});
}

fn open_delete(tree: &mut UiTree, state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue, rel: String) {
	let project = state.lock().unwrap().project_dir();
	let users = files_using(&project, &rel);
	let mut message = "This cannot be undone.".to_string();
	if !users.is_empty() {
		message = format!("{message}\nStill used by {} file(s): {}", users.len(), users.iter().take(4).cloned().collect::<Vec<_>>().join(", "));
	}
	let prompt = Prompt { title: format!("Delete {rel}?"), message, input: None, ok: "Delete".into() };
	let (state, tasks_ok) = (Arc::clone(state), tasks.clone());
	open_prompt(tree, prompt, move |_| {
		let result = state.lock().unwrap().delete_path(&rel);
		refresh_after(&state, &tasks_ok, result.map(|()| format!("Deleted {rel}")));
	});
}

fn open_new_folder(tree: &mut UiTree, state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue, dir: String) {
	let input = if dir.is_empty() { "new_folder".to_string() } else { format!("{dir}/new_folder") };
	let prompt = Prompt { title: "New Folder".into(), message: "Path in the project:".into(), input: Some(input), ok: "Create".into() };
	let (state, tasks_ok) = (Arc::clone(state), tasks.clone());
	open_prompt(tree, prompt, move |rel| {
		let result = {
			let s = state.lock().unwrap();
			let ok = s.session.local_files().and_then(|()| if rel.contains("..") { Err("Use a path inside the project".into()) } else { Ok(()) });
			ok.and_then(|()| fs::create_dir_all(s.project_dir().join(&rel)).map_err(|e| format!("Cannot create {rel}: {e}")))
		};
		refresh_after(&state, &tasks_ok, result.map(|()| format!("Created {rel}")));
	});
}

/// The right-click menu of the File System panel. `item` is empty beside the items.
pub fn open_file_menu(tree: &mut UiTree, state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue, item: &str, at: Vec2<f32>) {
	let (rel, is_dir) = parse_item(item).unwrap_or((String::new(), true));
	let dir = if is_dir { rel.clone() } else { rel.rsplit_once('/').map_or("", |(d, _)| d).to_string() };
	let kind = AssetKind::from_path(&rel);
	let mut items = Vec::new();
	if !is_dir {
		items.push(menu_item("Open", "Open"));
		if is_text(&rel) && kind != AssetKind::Script {
			items.push(menu_item("Open as Text", "OpenText"));
		}
		if !matches!(kind, AssetKind::Scene | AssetKind::Material | AssetKind::Shader | AssetKind::PostEffect | AssetKind::AnimGraph | AssetKind::Other) {
			items.push(menu_item("Add to Scene", "AddToScene"));
		}
		items.push(PopupItem::separator());
	}
	items.push(menu_item("New Folder...", "NewFolder"));
	items.extend(TEMPLATES.iter().map(|t| menu_item(&format!("New {}...", t.title), t.id)));
	items.push(PopupItem::separator());
	if !rel.is_empty() {
		items.push(menu_item("Rename or Move...", "Move"));
		if !is_dir {
			items.push(menu_item("Duplicate", "Duplicate"));
		}
		items.push(menu_item("Copy Path", "CopyPath"));
	}
	items.push(menu_item("Show in File Manager", "Reveal"));
	items.push(menu_item("Refresh", "Refresh"));
	if !rel.is_empty() {
		items.push(PopupItem::separator());
		items.push(menu_item("Delete...", "Delete"));
	}
	let (state, tasks) = (Arc::clone(state), tasks.clone());
	ContextMenu::open(tree, at, items, move |id: String| {
		let (st, tk, rel, dir) = (Arc::clone(&state), tasks.clone(), rel.clone(), dir.clone());
		match id.as_str() {
			"Open" => open_file(&st, &tk, &rel),
			"OpenText" => tasks.push_tree(move |tree| {
				let path = st.lock().unwrap().project_dir().join(&rel);
				super::code_tab::open_code_tab(tree, &st, &tk, path, None);
			}),
			"AddToScene" => {
				let result = st.lock().unwrap().add_file_to_scene(&rel, Vec3::ZERO);
				show(&st, &tk, result);
			}
			"NewFolder" => tasks.push_tree(move |tree| open_new_folder(tree, &st, &tk, dir)),
			"Move" => tasks.push_tree(move |tree| super::move_asset::open_move_dialog(tree, &st, &tk, rel)),
			"Duplicate" => {
				let result = st.lock().unwrap().duplicate_file(&rel);
				refresh_after(&st, &tk, result.map(|copy| format!("Copied {rel} to {copy}")));
			}
			"CopyPath" => tasks.push_tree(move |tree| tree.set_clipboard_text(rel)),
			"Reveal" => reveal_in_file_manager(&st.lock().unwrap().project_dir().join(&rel)),
			"Refresh" => refresh_after(&st, &tk, Ok("Refreshed the file list".into())),
			"Delete" => tasks.push_tree(move |tree| open_delete(tree, &st, &tk, rel)),
			other => {
				if let Some(template) = TEMPLATES.iter().find(|t| t.id == other) {
					let in_dir = (!dir.is_empty()).then_some(dir);
					tasks.push_tree(move |tree| open_new_file(tree, &st, &tk, template, in_dir));
				}
			}
		}
	});
}


#[cfg(test)]
mod tests {
	use mochi_files::document::Document;

	use super::*;

	#[test]
	fn files_are_created_copied_and_deleted_inside_the_project() {
		let base = std::env::temp_dir().join(format!("mochi_files_{}", std::process::id()));
		let state = crate::editor::test_state(base.clone(), Document { entities: Vec::new() });
		let template = |id: &str| TEMPLATES.iter().find(|t| t.id == id).unwrap();
		let rel = state.create_file(template("NewMaterial"), "materials/rock").unwrap();
		assert_eq!(rel, "materials/rock.mmaterial.ron");
		assert!(state.create_file(template("NewMaterial"), &rel).is_err(), "it exists");
		assert!(state.create_file(template("NewScript"), "../out").is_err());
		assert_eq!(state.duplicate_file(&rel).unwrap(), "materials/rock_2.mmaterial.ron");
		assert_eq!(state.duplicate_file("materials/rock_2.mmaterial.ron").unwrap(), "materials/rock_3.mmaterial.ron");

		let project = state.project_dir();
		fs::write(project.join("user.mscene.ron"), format!("(material: \"{rel}\")")).unwrap();
		assert_eq!(files_using(&project, &rel), ["user.mscene.ron"]);
		assert_eq!(files_using(&project, "materials"), ["user.mscene.ron"]);
		state.delete_path("materials").unwrap();
		assert!(!project.join("materials").exists());
		assert!(state.delete_path("").is_err());
		let _ = fs::remove_dir_all(base);
	}

	#[test]
	fn templates_are_valid() {
		for t in TEMPLATES {
			match t.id {
				"NewScene" => assert!(Document::from_text(t.content).is_ok()),
				"NewMaterial" => assert!(ron::from_str::<mochi_files::mmaterial::Material>(t.content).is_ok()),
				"NewSheet" => assert!(ron::from_str::<mochi_files::msprite::SpriteSheet>(t.content).is_ok()),
				"NewTimeline" => assert!(ron::from_str::<mochi_files::mtimeline::Timeline>(t.content).is_ok()),
				"NewTilemap" => assert!(ron::from_str::<mochi_files::mtilemap::TilemapSource>(t.content).is_ok()),
				_ => assert!(!t.content.is_empty() || t.ext == ".png"),
			}
		}
	}
}
