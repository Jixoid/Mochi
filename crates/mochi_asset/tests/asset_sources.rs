// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::fs;
use std::path::PathBuf;

use mochi_asset::{AssetError, AssetSource, DirSource, PakSource};
use mochi_files::mpak::MPakWriter;


fn make_pak(entries: &[(&str, &[u8])]) -> Vec<u8> {
	let mut w = MPakWriter::default();
	for (k, v) in entries {
		w.push((*k).to_string(), v.to_vec());
	}
	w.save()
}

#[test]
fn pak_source_layered_overlays_override_in_order_and_preserve_base_entries() {
	let base = make_pak(&[
		("mochi.ron", b"base-config"),
		("scenes/main.mscene", b"base-scene"),
		("models/cube.mmesh", b"base-cube"),
	]);
	let patch1 = make_pak(&[("scenes/main.mscene", b"patch1-scene"), ("models/dlc.mmesh", b"patch1-dlc")]);
	let patch2 = make_pak(&[("scenes/main.mscene", b"patch2-scene")]);

	let src = PakSource::from_bytes_layered(vec![base, patch1, patch2]).expect("layered pak must load");

	assert!(src.exists("mochi.ron"));
	assert!(src.exists("models/dlc.mmesh"));
	assert!(!src.exists("models/does_not_exist.mmesh"));

	// Later overlays override earlier entries; untouched entries remain from base/patch1
	assert_eq!(src.read("mochi.ron").unwrap(), b"base-config");
	assert_eq!(src.read("models/cube.mmesh").unwrap(), b"base-cube");
	assert_eq!(src.read("models/dlc.mmesh").unwrap(), b"patch1-dlc");
	assert_eq!(src.read("scenes/main.mscene").unwrap(), b"patch2-scene");

	assert!(matches!(src.read("models/does_not_exist.mmesh"), Err(AssetError::NotFound(_))));
}

#[test]
fn pak_source_rejects_corrupted_archive_cleanly() {
	let err = PakSource::from_bytes(b"definitely-not-an-mpak".to_vec());
	assert!(matches!(err, Err(AssetError::Pak(_))));
}

#[test]
fn dir_source_reads_files_and_returns_not_found_for_missing() {
	let unique = format!(
		"mochi_asset_dir_test_{}_{}",
		std::process::id(),
		std::time::SystemTime::now()
			.duration_since(std::time::UNIX_EPOCH)
			.unwrap()
			.as_nanos()
	);
	let root: PathBuf = std::env::temp_dir().join(unique);
	fs::create_dir_all(root.join("models")).unwrap();
	fs::write(root.join("models/a.mmesh"), b"payload-123").unwrap();

	let src = DirSource::new(&root);
	assert!(src.exists("models/a.mmesh"));
	assert_eq!(src.read("models/a.mmesh").unwrap(), b"payload-123");
	assert!(matches!(src.read("models/missing.mmesh"), Err(AssetError::NotFound(_))));

	let _ = fs::remove_dir_all(&root);
}
