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
			let problems = check_document(&registry, &doc, |p| project.join(p).is_file());
			assert!(problems.is_empty(), "{}/{rel}:\n{}", project.display(), problems.join("\n"));

			let kind = DocumentKind::of_path(&rel).unwrap();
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
