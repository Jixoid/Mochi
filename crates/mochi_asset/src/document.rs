// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use mochi_ecs::{Component, ComponentRegistry, Environment, World};
use mochi_files::asset_path::{AssetKind, cooked_path, split_label};
use mochi_files::document::{Document, DocumentKind, EntityDocument};
use mochi_files::mmaterial::Material;
use mochi_files::mpost::PostEffect;
use mochi_files::mmesh::MeshFile;
use mochi_files::msprite::SpriteSheet;
use mochi_files::mtilemap::TilemapFile;
use mochi_files::mtimeline::Timeline;
use mochi_files::prefab::unknown_targets;
use mochi_reflect::{FieldInfo, TypeInfo, Value};


/// Problems in a scene or prefab document: unknown components, values that do not fit their component, misplaced
/// scene settings, and asset or prefab paths for which `exists` returns false. Each message names the entity.
pub fn check_document(registry: &ComponentRegistry, doc: &Document, kind: DocumentKind, exists: impl Fn(&str) -> bool) -> Vec<String> {
	let mut problems = Vec::new();
	let mut world = World::new();
	let mut environments = 0;
	for (index, (_, entity)) in doc.flatten().into_iter().enumerate() {
		let who = entity.name().map_or_else(|| format!("entity #{index}"), |n| format!("entity '{n}'"));
		check_entity(registry, entity, &who, &exists, &mut world, &mut problems);
		environments += usize::from(entity.has(Environment::NAME));
		check_scene_settings(registry, kind, entity, &who, &mut problems);
	}
	if environments > 1 {
		problems.push(format!("the scene has {environments} `{}` entities; it may have one", Environment::NAME));
	}
	problems
}

/// Scene settings and the [`Environment`] marker belong to one plain entity of a scene: never in prefabs or instances.
fn check_scene_settings(registry: &ComponentRegistry, kind: DocumentKind, entity: &EntityDocument, who: &str, problems: &mut Vec<String>) {
	let is_setting = |name: &str| name == Environment::NAME || registry.get(name).is_some_and(|i| i.is_scene_setting());
	let own = entity.components.iter().map(|(n, _)| n.as_str()).filter(|n| is_setting(n));
	let overridden = entity.overrides.iter().flat_map(|o| &o.components).map(|(n, _)| n.as_str()).filter(|n| is_setting(n));
	for name in own.chain(overridden) {
		let problem = if kind == DocumentKind::Prefab {
			"prefabs cannot hold scene settings"
		} else if entity.prefab.is_some() {
			"prefab instances cannot hold scene settings"
		} else if name != Environment::NAME && !entity.has(Environment::NAME) {
			"scene settings belong on the `Environment` entity"
		} else {
			continue;
		};
		problems.push(format!("{who}: component '{name}': {problem}"));
	}
}

fn check_entity(
	registry: &ComponentRegistry,
	entity: &EntityDocument,
	who: &str,
	exists: &impl Fn(&str) -> bool,
	world: &mut World,
	problems: &mut Vec<String>,
) {
	if let Some(prefab) = &entity.prefab
		&& !exists(prefab)
	{
		problems.push(format!("{who}: prefab '{prefab}' not found"));
	}
	if entity.prefab.is_none() && (!entity.overrides.is_empty() || !entity.removed.is_empty()) {
		problems.push(format!("{who}: `overrides` and `removed` need `prefab`"));
	}
	check_components(registry, &entity.components, entity.prefab.is_some(), who, exists, world, problems);
	for o in &entity.overrides {
		check_components(registry, &o.components, true, &format!("{who}, override of {}", o.target), exists, world, problems);
	}
}

fn check_components(
	registry: &ComponentRegistry,
	components: &[(String, Value)],
	patch: bool,
	who: &str,
	exists: &impl Fn(&str) -> bool,
	world: &mut World,
	problems: &mut Vec<String>,
) {
	for (name, value) in components {
		let Some(info) = registry.get(name) else {
			let hint = match registry.like(name) {
				Some(info) => format!(", did you mean '{}'?", info.name()),
				None => format!(", there are {}", registry.iter().map(|info| info.name()).collect::<Vec<_>>().join(", ")),
			};
			problems.push(format!("{who}: unknown component '{name}'{hint}"));
			continue;
		};
		if *value == Value::None {
			if !patch {
				problems.push(format!("{who}: component '{name}': `None` only removes components of prefab instances"));
			}
			continue;
		}
		let probe = world.spawn(());
		if let Err(e) = info.insert(world, probe, value) {
			problems.push(format!("{who}: component '{name}': {e}"));
		}
		let _ = world.despawn(probe);
		let mut paths = Vec::new();
		asset_paths(&info.type_info(), value, &mut paths);
		for (path, kind) in paths {
			let wanted = AssetKind::from_name(kind);
			if !kind.is_empty() && wanted.is_none() {
				problems.push(format!("{who}: component '{name}': unknown asset kind '{kind}'"));
			} else if !is_engine_file(&path) && !exists(split_label(&path).0) {
				problems.push(format!("{who}: component '{name}': file '{path}' not found"));
			} else if wanted.is_some_and(|w| AssetKind::of(&path) != Some(w)) {
				problems.push(format!("{who}: component '{name}': '{path}' is not a {kind} file"));
			}
		}
	}
}

/// Override targets and removed ids of the document's prefab instances that are not in their prefab. `prefab` reads a
/// prefab document by its path; prefabs it cannot read are skipped (`check_document` reports missing files).
pub fn check_instances(doc: &Document, prefab: impl Fn(&str) -> Option<Document>) -> Vec<String> {
	let mut problems = Vec::new();
	for (index, (_, entity)) in doc.flatten().into_iter().enumerate() {
		let Some(path) = &entity.prefab else { continue };
		let Some(prefab) = prefab(path) else { continue };
		let who = entity.name().map_or_else(|| format!("entity #{index}"), |n| format!("entity '{n}'"));
		for id in unknown_targets(entity, &prefab) {
			problems.push(format!("{who}: '{path}' has no entity {id} (an override or removal names it)"));
		}
	}
	problems
}

/// Whether `path` is an engine file that exists (`engine://post/...`, `engine://shaders/...`), built into the engine.
fn is_engine_file(path: &str) -> bool {
	mochi_rendering::shaders::engine_effect(path).is_some() || mochi_rendering::shaders::engine_shader_name(path).is_some()
}

/// The non-empty strings of `value` that its type marks as asset paths, with the asset kind they must be (or "").
pub fn asset_paths(ty: &TypeInfo, value: &Value, out: &mut Vec<(String, &'static str)>) {
	let fields = |infos: &[FieldInfo], values: &[(String, Value)], out: &mut Vec<(String, &'static str)>| {
		for (name, v) in values {
			let Some(field) = infos.iter().find(|f| f.name == name) else {
				continue;
			};
			match (field.attrs.asset, v) {
				(Some(ext), Value::String(path)) if !path.is_empty() => out.push((path.clone(), ext)),
				(Some(ext), Value::List(items)) => {
					out.extend(items.iter().filter_map(|i| match i {
						Value::String(p) if !p.is_empty() => Some((p.clone(), ext)),
						_ => None,
					}));
				}
				_ => asset_paths(&field.ty, v, out),
			}
		}
	};
	match (ty, value) {
		(TypeInfo::Struct(info), Value::Struct(values)) => fields(&info.fields, values, out),
		(TypeInfo::Enum(info), Value::Variant(name, values)) => {
			if let Some(variant) = info.variants.iter().find(|v| v.name == name) {
				fields(&variant.fields, values, out);
			}
		}
		(TypeInfo::List(item), Value::List(items)) => items.iter().for_each(|v| asset_paths(item, v, out)),
		(TypeInfo::Option(inner), v) => asset_paths(inner, v, out),
		_ => {}
	}
}

/// Every file a document refers to (asset fields and prefabs) as `(path, asset kind)`, without duplicates.
pub fn document_files(registry: &ComponentRegistry, doc: &Document) -> Vec<(String, &'static str)> {
	let mut out = Vec::new();
	for (_, entity) in doc.flatten() {
		if let Some(prefab) = &entity.prefab {
			out.push((prefab.clone(), "prefab"));
		}
		let overrides = entity.overrides.iter().flat_map(|o| &o.components);
		for (name, value) in entity.components.iter().chain(overrides) {
			if let Some(info) = registry.get(name) {
				asset_paths(&info.type_info(), value, &mut out);
			}
		}
	}
	out.sort_unstable();
	out.dedup();
	out
}

/// A document entity's `T`, built from the default with the saved (possibly partial) value applied.
pub fn read_component<T: Component>(entity: &EntityDocument) -> Option<T> {
	let mut c = T::default();
	c.apply(entity.component(T::NAME)?).ok()?;
	Some(c)
}

/// Stores `c` in a document entity, leaving out what matches the default.
pub fn write_component<T: Component>(entity: &mut EntityDocument, c: &T) {
	entity.set_component(T::NAME, c.to_value().minimal(&T::default().to_value()));
}

/// The cooked files `roots`, and every one they need at runtime: the files a scene or prefab refers to, a mesh's
/// materials, a material's textures and shader, a post effect's shaders, a sprite sheet's
/// images, a tilemap's sheet, what a timeline plays. `read` returns a cooked file's bytes. Scripts are listed by their source path.
pub fn cooked_files(registry: &ComponentRegistry, roots: Vec<String>, read: impl Fn(&str) -> Option<Vec<u8>>) -> Vec<String> {
	let refs = |doc: &Document| document_files(registry, doc).into_iter().map(|(p, _)| cooked_path(&p)).filter(|p| !p.starts_with("engine://"));
	let mut pending = roots;
	let mut out = std::collections::BTreeSet::new();
	while let Some(path) = pending.pop() {
		if !out.insert(path.clone()) {
			continue;
		}
		let extension = path.rsplit_once('.').map_or("", |(_, e)| e);
		let Some(bytes) = matches!(extension, "mscene" | "mprefab" | "mmesh" | "mmaterial" | "mpost" | "msprite" | "mtilemap" | "mtimeline").then(|| read(&path)).flatten() else {
			continue;
		};
		match extension {
			"mscene" => pending.extend(Document::from_bytes(DocumentKind::Scene, &bytes).iter().flat_map(refs)),
			"mprefab" => pending.extend(Document::from_bytes(DocumentKind::Prefab, &bytes).iter().flat_map(refs)),
			"mmesh" => pending.extend(MeshFile::load(&bytes).iter().flat_map(|m| m.meta().slots.iter().map(|s| s.material.clone()))),
			"mpost" => pending.extend(PostEffect::from_bytes(&bytes).iter().flat_map(|e| e.files().into_iter().map(str::to_string))),
			"msprite" => pending.extend(SpriteSheet::from_bytes(&bytes).iter().flat_map(|s| s.files().into_iter().map(cooked_path))),
			"mtimeline" => pending.extend(Timeline::from_bytes(&bytes).iter().flat_map(Timeline::cooked_files)),
			"mtilemap" => pending.extend(TilemapFile::from_bytes(&bytes).iter().map(|t| cooked_path(&t.sheet))),
			_ => pending.extend(Material::from_bytes(&bytes).iter().flat_map(|m| m.files().into_iter().map(str::to_string))),
		}
		pending.retain(|p| !p.is_empty() && !p.starts_with("engine://"));
		pending.iter_mut().for_each(|p| p.truncate(split_label(p).0.len()));
	}
	out.into_iter().collect()
}
