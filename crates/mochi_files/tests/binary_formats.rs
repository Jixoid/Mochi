// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use mochi_files::masset::{MAssetError, MAssetReader, MAssetWriter, Position, SubmeshInput, TextureFormat, VertexAttr};
use mochi_files::mpak::{MPakReader, MPakWriter};
use mochi_files::mscene::{Component, EntityRecord, MSceneError, MSceneReader, MSceneWriter, Transform};


#[test]
fn masset_preserves_gpu_alignment_after_unaligned_payloads() {
	let mut writer = MAssetWriter::new("AlignTest");

	// Odd-sized texture payload (13 bytes) followed by a second texture and submesh buffers.
	// File-relative offsets MUST still satisfy 256B texture alignment and 16B vertex/index alignment.
	let odd_tex = [0xABu8; 13];
	let tex0 = writer.add_texture("odd", 1, 1, TextureFormat::Rgba8Unorm, &[&odd_tex]);
	let tex1 = writer.add_texture("second", 2, 2, TextureFormat::Rgba8Srgb, &[&[0xCDu8; 16], &[0xEFu8; 4]]);

	let positions = [
		Position { pos: [0.0, 0.0, 0.0] },
		Position { pos: [1.0, 0.0, 0.0] },
		Position { pos: [0.0, 1.0, 0.0] },
	];
	let attrs = [VertexAttr::default(); 3];
	let indices = [0u32, 1, 2];

	writer.add_submesh(SubmeshInput {
		name: "tri",
		material_index: 0,
		positions: &positions,
		attributes: &attrs,
		uv1: None,
		skin: None,
		indices: &indices,
	});

	let bytes = writer.save();
	let reader = MAssetReader::load(&bytes).expect("valid masset must load");
	let meta = reader.meta();

	assert_eq!(meta.textures[tex0 as usize].data.offset % 256, 0, "tex0 must be 256-byte aligned");
	assert_eq!(meta.textures[tex1 as usize].data.offset % 256, 0, "tex1 must be 256-byte aligned");
	assert_eq!(meta.textures[tex1 as usize].mip_offsets, vec![0, 16]);
	assert_eq!(reader.blob(meta.textures[tex0 as usize].data), &odd_tex);

	let sub = &meta.submeshes[0];
	assert_eq!(sub.positions.offset % 16, 0, "positions must be 16-byte aligned");
	assert_eq!(sub.attributes.offset % 16, 0, "attributes must be 16-byte aligned");
	assert_eq!(sub.indices.offset % 16, 0, "indices must be 16-byte aligned");
	assert_eq!(sub.index_count, 3);
}

#[test]
fn masset_rejects_bad_magic_version_truncation_and_oob_meta_without_panicking() {
	let mut writer = MAssetWriter::new("CorruptTest");
	writer.add_texture("t", 1, 1, TextureFormat::Rgba8Unorm, &[&[1, 2, 3, 4]]);
	let valid = writer.save();

	// Every truncated prefix must return Err, never panic
	for len in 0..valid.len() {
		assert!(
			MAssetReader::load(&valid[..len]).is_err(),
			"truncated masset of length {len} unexpectedly succeeded"
		);
	}

	// Bad magic
	let mut bad_magic = valid.clone();
	bad_magic[0] ^= 0xFF;
	assert!(matches!(MAssetReader::load(&bad_magic), Err(MAssetError::InvalidMagic)));

	// Unsupported version
	let mut bad_ver = valid.clone();
	bad_ver[32..34].copy_from_slice(&999u16.to_le_bytes());
	assert!(matches!(MAssetReader::load(&bad_ver), Err(MAssetError::UnsupportedVersion(999))));

	// meta_offset pointing inside header (< 64)
	let mut meta_in_header = valid.clone();
	meta_in_header[40..48].copy_from_slice(&16u64.to_le_bytes());
	assert!(matches!(MAssetReader::load(&meta_in_header), Err(MAssetError::OutOfBounds)));

	// meta_offset beyond EOF
	let mut meta_past_eof = valid.clone();
	meta_past_eof[40..48].copy_from_slice(&((valid.len() as u64) + 100).to_le_bytes());
	assert!(matches!(MAssetReader::load(&meta_past_eof), Err(MAssetError::OutOfBounds)));
}

#[test]
fn mscene_rejects_truncation_and_invalid_entity_asset_script_references() {
	let mut writer = MSceneWriter::new("ValidScene");
	let asset_id = writer.intern_asset("models/cube.masset");
	writer.add_entity(EntityRecord {
		name: "Box".into(),
		parent: None,
		transform: Transform::default(),
		components: vec![Component::MeshRenderer {
			asset_id,
			cast_shadows: true,
			is_visible: true,
			material_override: None,
		}],
	});
	let valid = writer.save();

	// Every truncated prefix must fail cleanly
	for len in 0..valid.len() {
		assert!(
			MSceneReader::load(&valid[..len]).is_err(),
			"truncated mscene of length {len} unexpectedly succeeded"
		);
	}

	// Out-of-range asset_id
	let mut bad_asset = MSceneWriter::new("BadAsset");
	bad_asset.add_entity(EntityRecord {
		name: "Broken".into(),
		parent: None,
		transform: Transform::default(),
		components: vec![Component::MeshRenderer {
			asset_id: 42,
			cast_shadows: true,
			is_visible: true,
			material_override: None,
		}],
	});
	assert!(matches!(MSceneReader::load(&bad_asset.save()), Err(MSceneError::InvalidReference)));

	// Self-parenting entity (cycle of length 1)
	let mut self_parent = MSceneWriter::new("SelfParent");
	self_parent.add_entity(EntityRecord {
		name: "Cycle".into(),
		parent: Some(0),
		transform: Transform::default(),
		components: vec![],
	});
	assert!(matches!(
		MSceneReader::load(&self_parent.save()),
		Err(MSceneError::InvalidReference)
	));

	// Out-of-range script_id
	let mut bad_script = MSceneWriter::new("BadScript");
	bad_script.add_entity(EntityRecord {
		name: "Scripted".into(),
		parent: None,
		transform: Transform::default(),
		components: vec![Component::Script {
			script_id: 7,
			is_active: true,
		}],
	});
	assert!(matches!(MSceneReader::load(&bad_script.save()), Err(MSceneError::InvalidReference)));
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
