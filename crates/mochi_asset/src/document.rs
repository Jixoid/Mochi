// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use mochi_ecs::{Component, ComponentRegistry, World};
use mochi_files::document::{Document, EntityDocument};
use mochi_reflect::{FieldInfo, TypeInfo, Value};


/// Problems in a scene or prefab document: unknown components, values that do not fit their component, and asset or
/// prefab paths for which `exists` returns false. Each message names the entity.
pub fn check_document(registry: &ComponentRegistry, doc: &Document, exists: impl Fn(&str) -> bool) -> Vec<String> {
	let mut problems = Vec::new();
	let mut world = World::new();
	for (index, (_, entity)) in doc.flatten().into_iter().enumerate() {
		let who = entity.name().map_or_else(|| format!("entity #{index}"), |n| format!("entity '{n}'"));
		check_entity(registry, entity, &who, &exists, &mut world, &mut problems);
	}
	problems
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
	for (name, value) in &entity.components {
		let Some(info) = registry.get(name) else {
			problems.push(format!("{who}: unknown component '{name}'"));
			continue;
		};
		let probe = world.spawn(());
		if let Err(e) = info.insert(world, probe, value) {
			problems.push(format!("{who}: component '{name}': {e}"));
		}
		let _ = world.despawn(probe);
		let mut paths = Vec::new();
		asset_paths(&info.type_info(), value, &mut paths);
		for (path, ext) in paths {
			if !exists(&path) {
				problems.push(format!("{who}: component '{name}': file '{path}' not found"));
			} else if !ext.is_empty() && !path.strip_suffix(".ron").unwrap_or(&path).ends_with(&format!(".{ext}")) {
				problems.push(format!("{who}: component '{name}': '{path}' is not a .{ext} file"));
			}
		}
	}
}

/// The non-empty strings of `value` that its type marks as asset paths, with the required extension (or "").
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

/// Every file a document refers to (asset fields and prefabs) as `(source path, extension)`, without duplicates.
pub fn document_files(registry: &ComponentRegistry, doc: &Document) -> Vec<(String, &'static str)> {
	let mut out = Vec::new();
	for (_, entity) in doc.flatten() {
		if let Some(prefab) = &entity.prefab {
			out.push((prefab.clone(), "mprefab"));
		}
		for (name, value) in &entity.components {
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
