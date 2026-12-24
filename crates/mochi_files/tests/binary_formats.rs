// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use mochi_files::AssetFileError;
use mochi_files::mmaterial::Material;
use mochi_files::mmesh::{MeshFile, MeshWriter, Position, SubmeshInput, VertexAttr};
use mochi_files::mpak::{MPakReader, MPakWriter};
use mochi_files::mshader::{EntryPoint, ShaderCode, ShaderFile, ShaderStage};
use mochi_files::mtexture::{TextureFile, TextureFormat, write_texture};
use mochi_files::document::{Document, DocumentError, DocumentKind};


#[test]
fn cooked_files_keep_gpu_alignment_after_unaligned_payloads() {
	let odd = [0xABu8; 13];
	let bytes = write_texture(2, 2, TextureFormat::Rgba8, &[&odd, &[0xCDu8; 4]], 0);
	let tex = TextureFile::load(&bytes).expect("valid texture must load");
	assert_eq!(tex.meta.data.offset % 256, 0, "texture data must be 256-byte aligned");
	assert_eq!(tex.meta.mip_offsets, vec![0, 13]);
	assert_eq!(tex.mips(), vec![&odd[..], &[0xCDu8; 4][..]]);

	let mut writer = MeshWriter::new();
	writer.add_slot("Default", "");
	let positions = [
		Position { pos: [0.0, 0.0, 0.0] },
		Position { pos: [1.0, 0.0, 0.0] },
		Position { pos: [0.0, 1.0, 0.0] },
	];
	for name in ["a", "b"] {
		writer.add_submesh(SubmeshInput {
			name,
			slot: 0,
			positions: &positions,
			attributes: &[VertexAttr::default(); 3],
			uv1: None,
			skin: None,
			indices: &[0, 1, 2],
		});
	}
	let bytes = writer.save();
	let mesh = MeshFile::load(&bytes).expect("valid mesh must load");
	for sub in &mesh.meta().submeshes {
		assert_eq!(sub.positions.offset % 16, 0, "positions must be 16-byte aligned");
		assert_eq!(sub.attributes.offset % 16, 0, "attributes must be 16-byte aligned");
		assert_eq!(sub.indices.offset % 16, 0, "indices must be 16-byte aligned");
		assert_eq!(sub.index_count, 3);
	}
}

#[test]
fn cooked_files_reject_bad_magic_version_truncation_and_oob_meta_without_panicking() {
	let texture = write_texture(1, 1, TextureFormat::Rgba8, &[&[1, 2, 3, 4]], 0);
	let mut mesh = MeshWriter::new();
	mesh.add_slot("Default", "materials/a.mmaterial");
	let mesh = mesh.save();
	let material = Material::default().to_bytes();
	let shader = {
		let entry = EntryPoint { name: "main".into(), stage: ShaderStage::Fragment, code: vec![0u8; 20].into() };
		ShaderFile { spirv: ShaderCode::new(vec![entry]), ..Default::default() }.to_bytes()
	};

	type Loader = fn(&[u8]) -> Result<(), AssetFileError>;
	let loaders: [(&[u8], Loader); 4] = [
		(&texture, |b| TextureFile::load(b).map(|_| ())),
		(&mesh, |b| MeshFile::load(b).map(|_| ())),
		(&material, |b| Material::from_bytes(b).map(|_| ())),
		(&shader, |b| ShaderFile::load(b).map(|_| ())),
	];
	for (i, (valid, load)) in loaders.iter().enumerate() {
		assert!(load(valid).is_ok());
		for len in 0..valid.len() {
			assert!(load(&valid[..len]).is_err(), "kind {i}: truncated to {len} bytes unexpectedly loaded");
		}
		let mut bad_magic = valid.to_vec();
		bad_magic[0] ^= 0xFF;
		assert!(matches!(load(&bad_magic), Err(AssetFileError::InvalidMagic)));

		let mut bad_version = valid.to_vec();
		bad_version[32..34].copy_from_slice(&999u16.to_le_bytes());
		assert!(matches!(load(&bad_version), Err(AssetFileError::UnsupportedVersion(999))));

		let mut meta_in_header = valid.to_vec();
		meta_in_header[40..48].copy_from_slice(&16u64.to_le_bytes());
		assert!(matches!(load(&meta_in_header), Err(AssetFileError::OutOfBounds)));

		let mut meta_past_eof = valid.to_vec();
		meta_past_eof[40..48].copy_from_slice(&(valid.len() as u64 + 100).to_le_bytes());
		assert!(matches!(load(&meta_past_eof), Err(AssetFileError::OutOfBounds)));
	}
	// Each kind refuses the others.
	assert!(matches!(TextureFile::load(&mesh), Err(AssetFileError::InvalidMagic)));
	assert!(matches!(Material::from_bytes(&shader), Err(AssetFileError::InvalidMagic)));
}

#[test]
fn instance_overrides_round_trip_through_text_and_binary() {
	let text = r#"(entities: [(id: Entity(7), prefab: "prefabs/lamp.mprefab.ron", components: {"Name": "Lamp"},
		overrides: [(target: Entity(2), components: {"PointLight": (intensity: 4.0), "Rotator": None})],
		removed: [Entity(3), Entity(4)])])"#;
	let doc = Document::from_text(text).unwrap();
	let instance = &doc.entities[0];
	assert_eq!(instance.overrides[0].target, 2);
	assert_eq!(instance.removed, [3, 4]);
	assert_eq!(Document::from_text(&doc.to_text()).unwrap(), doc);
	assert_eq!(Document::from_bytes(DocumentKind::Scene, &doc.to_bytes(DocumentKind::Scene)).unwrap(), doc);
	assert!(matches!(Document::from_text(r#"(entities: [(components: {}, removed: [3])])"#), Err(DocumentError::Shape(_))));
}

#[test]
fn documents_reject_wrong_kind_truncation_and_garbage_without_panicking() {
	let doc = Document::from_text(r#"(entities: [(id: Entity(7), components: {"Name": "A"}, children: [(components: {"Camera": ()})])])"#).unwrap();
	let bytes = doc.to_bytes(DocumentKind::Scene);
	assert_eq!(Document::from_bytes(DocumentKind::Scene, &bytes).unwrap(), doc);
	assert!(matches!(Document::from_bytes(DocumentKind::Prefab, &bytes), Err(DocumentError::Header)));
	for len in 0..bytes.len() {
		assert!(Document::from_bytes(DocumentKind::Scene, &bytes[..len]).is_err(), "truncated to {len} bytes");
	}
	let mut garbage = bytes.clone();
	for b in garbage.iter_mut().skip(16) {
		*b = 0xFF;
	}
	assert!(Document::from_bytes(DocumentKind::Scene, &garbage).is_err());
}

#[test]
fn mpak_page_aligns_huge_files_overwrites_duplicate_paths_and_handles_truncation() {
	let small = b"old small payload".to_vec();
	let huge_a = vec![0x5Au8; 64 * 1024 + 13];
	let huge_b = vec![0xA5u8; 8192];

	let mut writer = MPakWriter::default();
	writer.push("a.bin".into(), small);
	// Overwriting a normal entry with push_huge must replace it without leaving a stale entry
	writer.push_huge("a.bin".into(), huge_a.clone());
	writer.push_huge("b.bin".into(), huge_b.clone());
	writer.push("empty.txt".into(), Vec::new());
	let pak_bytes = writer.save();

	let reader = MPakReader::load(&pak_bytes).expect("valid mpak must load");
	let base_ptr = pak_bytes.as_ptr() as usize;

	let slice_a = reader.get("a.bin").expect("a.bin must exist");
	let slice_b = reader.get("b.bin").expect("b.bin must exist");
	assert_eq!(slice_a, huge_a.as_slice());
	assert_eq!(slice_b, huge_b.as_slice());
	assert_eq!(
		(slice_a.as_ptr() as usize - base_ptr) % 4096,
		0,
		"huge file a.bin must be 4096-byte aligned"
	);
	assert_eq!(
		(slice_b.as_ptr() as usize - base_ptr) % 4096,
		0,
		"huge file b.bin must be 4096-byte aligned"
	);
	assert_eq!(reader.get("empty.txt"), Some(&[][..]));
	assert_eq!(reader.get("missing.bin"), None);
	assert_eq!(reader.entries().count(), 3);

	// Truncated prefixes must not panic
	for len in 0..pak_bytes.len().min(256) {
		assert!(MPakReader::load(&pak_bytes[..len]).is_err());
	}
}
