// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::path::{Path, PathBuf};

use mochi_asset::{check_document, document_files, engine_components};
use mochi_files::document::{Document, DocumentKind};


fn documents(dir: &Path, out: &mut Vec<PathBuf>) {
	for entry in std::fs::read_dir(dir).unwrap().flatten() {
		let path = entry.path();
		let name = entry.file_name().to_string_lossy().into_owned();
		if path.is_dir() {
			if name != "target" && !name.starts_with('.') {
				documents(&path, out);
			}
		} else if name.ends_with(".mscene.ron") || name.ends_with(".mprefab.ron") {
			out.push(path);
		}
	}
}


#[test]
fn example_scenes_and_prefabs_are_valid_and_round_trip() {
	let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
	let registry = engine_components();
	let mut checked = 0;
	for project in std::fs::read_dir(&examples).unwrap().flatten().map(|e| e.path()).filter(|p| p.join("mochi.ron").is_file()) {
		let mut files = Vec::new();
		documents(&project, &mut files);
		for file in files {
			let rel = file.strip_prefix(&project).unwrap().display().to_string();
			let text = std::fs::read_to_string(&file).unwrap();
			let doc = Document::from_text(&text).unwrap_or_else(|e| panic!("{rel}: {e}"));
			let kind = DocumentKind::of_path(&rel).unwrap();
			let problems = check_document(&registry, &doc, kind, |p| project.join(p).is_file());
			assert!(problems.is_empty(), "{}/{rel}:\n{}", project.display(), problems.join("\n"));

			assert_eq!(Document::from_bytes(kind, &doc.to_bytes(kind)).unwrap(), doc, "{rel}");
			assert_eq!(Document::from_text(&doc.to_text()).unwrap().to_text(), doc.to_text(), "{rel}");
			let _ = document_files(&registry, &doc);
			checked += 1;
		}
	}
	assert!(checked > 10, "only {checked} documents found");
}


#[test]
fn prefab_instances_expand_with_their_own_ids() {
	use mochi_ecs::{Children, EntityId, LocalTransform, Name, Scene};
	use mochi_physics::FixedJoint;

	let dir = std::env::temp_dir().join(format!("mochi_prefab_spawn_{}", std::process::id()));
	std::fs::create_dir_all(dir.join("prefabs")).unwrap();
	let prefab = Document::from_text(
		r#"(entities: [(id: Entity(1), components: {"Name": "Crate", "FixedJoint": (target: Entity(2))}, children: [
			(id: Entity(2), components: {"Name": "Lid"}),
		])])"#,
	)
	.unwrap();
	std::fs::write(dir.join("prefabs/crate.mprefab"), prefab.to_bytes(DocumentKind::Prefab)).unwrap();

	let scene_doc = Document::from_text(
		r#"(entities: [
			(id: Entity(100), prefab: "prefabs/crate.mprefab.ron", components: {"Transform": (translation: (5.0, 0.0, 0.0))}),
			(prefab: "prefabs/crate.mprefab.ron", components: {"Name": "Second"}, children: [(components: {"Name": "Extra"})]),
		])"#,
	)
	.unwrap();

	let mut manager = mochi_asset::AssetManager::from_dir(&dir);
	let mut scene = Scene::new();
	let spawned = manager.spawn_document(&scene_doc, &mut scene).unwrap();
	let _ = std::fs::remove_dir_all(&dir);
	assert_eq!(spawned.len(), 3, "two instances and the extra child");
	let world = scene.world();

	let first = spawned[0];
	assert_eq!(*world.get::<&EntityId>(first).unwrap(), EntityId::from_raw(100));
	assert_eq!(world.get::<&Name>(first).unwrap().0, "Crate");
	assert_eq!(world.get::<&LocalTransform>(first).unwrap().translation.x, 5.0);

	let second = spawned[1];
	assert_eq!(world.get::<&Name>(second).unwrap().0, "Second", "instance components apply on top of the prefab");
	let children: Vec<_> = world.get::<&Children>(second).unwrap().as_slice().to_vec();
	assert_eq!(children.len(), 2, "the prefab's child and the instance's extra child");
	assert_eq!(children[1], spawned[2]);

	for root in [first, second] {
		let lid = world.get::<&Children>(root).unwrap().as_slice()[0];
		let lid_id = *world.get::<&EntityId>(lid).unwrap();
		assert_ne!(lid_id, EntityId::from_raw(2), "prefab ids are replaced per instance");
		assert_eq!(world.get::<&FixedJoint>(root).unwrap().target, Some(lid_id), "references follow the new ids");
	}
}

#[test]
fn instances_override_and_remove_prefab_entities_and_variants_expand() {
	use mochi_ecs::{Children, EntityId, Name, Scene};
	use mochi_files::prefab::instance_entity_id;
	use mochi_rendering::PointLight;

	let dir = std::env::temp_dir().join(format!("mochi_prefab_overrides_{}", std::process::id()));
	std::fs::create_dir_all(dir.join("prefabs")).unwrap();
	let write = |path: &str, text: &str| {
		let doc = Document::from_text(text).unwrap();
		std::fs::write(dir.join(path), doc.to_bytes(DocumentKind::Prefab)).unwrap();
	};
	write(
		"prefabs/lamp.mprefab",
		r#"(entities: [(id: Entity(1), components: {"Name": "Lamp"}, children: [
			(id: Entity(2), components: {"Name": "Bulb", "PointLight": (intensity: 2.0, radius: 3.0)}),
			(id: Entity(3), components: {"Name": "Shade"}),
		])])"#,
	);
	// A variant: its root is an instance of the lamp.
	write(
		"prefabs/red_lamp.mprefab",
		r#"(entities: [(id: Entity(10), prefab: "prefabs/lamp.mprefab.ron", components: {"Name": "Red Lamp"},
			overrides: [(target: Entity(2), components: {"PointLight": (color: (1.0, 0.0, 0.0))})])])"#,
	);
	let scene_doc = Document::from_text(
		r#"(entities: [
			(id: Entity(100), prefab: "prefabs/lamp.mprefab.ron", components: {},
				overrides: [(target: Entity(2), components: {"PointLight": (intensity: 8.0), "Name": None})],
				removed: [Entity(3)]),
			(id: Entity(200), prefab: "prefabs/red_lamp.mprefab.ron", components: {}),
		])"#,
	)
	.unwrap();

	let mut manager = mochi_asset::AssetManager::from_dir(&dir);
	let mut scene = Scene::new();
	let spawned = manager.spawn_document(&scene_doc, &mut scene).unwrap();
	let _ = std::fs::remove_dir_all(&dir);
	let world = scene.world();

	let children: Vec<_> = world.get::<&Children>(spawned[0]).unwrap().as_slice().to_vec();
	assert_eq!(children.len(), 1, "the shade is removed");
	let bulb = children[0];
	assert_eq!(*world.get::<&EntityId>(bulb).unwrap(), EntityId::from_raw(instance_entity_id(100, 2)));
	let light = world.get::<&PointLight>(bulb).unwrap();
	assert_eq!((light.intensity, light.radius), (8.0, 3.0), "overrides patch the prefab's values");
	assert!(world.get::<&Name>(bulb).is_err(), "None removes a component");

	assert_eq!(world.get::<&Name>(spawned[1]).unwrap().0, "Red Lamp");
	let red_bulb = world.get::<&Children>(spawned[1]).unwrap().as_slice()[0];
	let light = world.get::<&PointLight>(red_bulb).unwrap();
	assert_eq!((light.color.x, light.color.y, light.intensity), (1.0, 0.0, 2.0), "a variant's overrides apply");
}

#[test]
fn checks_report_overrides_of_missing_prefab_entities() {
	let prefab = Document::from_text(r#"(entities: [(id: Entity(1), components: {}, children: [(id: Entity(2), components: {})])])"#).unwrap();
	let scene = Document::from_text(
		r#"(entities: [(prefab: "p.mprefab.ron", components: {"Name": None},
			overrides: [(target: Entity(2), components: {"PointLight": (intensity: "bright")})], removed: [Entity(9)])])"#,
	)
	.unwrap();
	let problems = check_document(&engine_components(), &scene, DocumentKind::Scene, |_| true);
	assert_eq!(problems.len(), 1, "{problems:?}");
	assert!(problems[0].contains("override of 2") && problems[0].contains("PointLight"), "{problems:?}");
	let problems = mochi_asset::check_instances(&scene, |_| Some(prefab.clone()));
	assert_eq!(problems.len(), 1, "{problems:?}");
	assert!(problems[0].contains("no entity 9"), "{problems:?}");

	let plain = Document::from_text(r#"(entities: [(components: {"Name": None})])"#).unwrap();
	assert!(check_document(&engine_components(), &plain, DocumentKind::Scene, |_| true)[0].contains("only removes components of prefab instances"));
}

#[test]
fn scene_settings_live_only_on_the_one_environment_entity_of_a_scene() {
	let registry = engine_components();
	let check = |text: &str, kind| check_document(&registry, &Document::from_text(text).unwrap(), kind, |_| true);

	let ok = r#"(entities: [(components: {"Environment": (), "Fog": (density: 0.1), "Physics": ()})])"#;
	assert!(check(ok, DocumentKind::Scene).is_empty());

	let stray = check(r#"(entities: [(components: {"Environment": ()}), (components: {"Name": "Crate", "Sky": ()})])"#, DocumentKind::Scene);
	assert!(stray.len() == 1 && stray[0].contains("'Crate'") && stray[0].contains("Environment"), "{stray:?}");

	let two = check(r#"(entities: [(components: {"Environment": ()}), (components: {"Environment": ()})])"#, DocumentKind::Scene);
	assert!(two.len() == 1 && two[0].contains("2 `Environment` entities"), "{two:?}");

	let prefab = check(r#"(entities: [(components: {"Environment": (), "Fog": ()})])"#, DocumentKind::Prefab);
	assert!(prefab.len() == 2 && prefab.iter().all(|p| p.contains("prefabs cannot")), "{prefab:?}");

	let instance = check(
		r#"(entities: [(prefab: "p.mprefab.ron", components: {}, overrides: [(target: Entity(2), components: {"PostProcess": ()})])])"#,
		DocumentKind::Scene,
	);
	assert!(instance.len() == 1 && instance[0].contains("instances cannot"), "{instance:?}");
}
