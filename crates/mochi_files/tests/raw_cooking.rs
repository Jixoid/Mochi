// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın

#![cfg(feature = "raw")]

use std::fs;
use std::path::{Path, PathBuf};

use mochi_files::masset::{MAssetReader, TextureFormat};
use mochi_files::masset_raw::{RawAsset, RawAssetError, TextureCompression};


struct TempDir(PathBuf);

impl TempDir {
	fn new(prefix: &str) -> Self {
		let unique = format!(
			"{prefix}_{}_{}",
			std::process::id(),
			std::time::SystemTime::now()
				.duration_since(std::time::UNIX_EPOCH)
				.unwrap()
				.as_nanos()
		);
		let path = std::env::temp_dir().join(unique);
		fs::create_dir_all(&path).unwrap();
		Self(path)
	}

	fn path(&self) -> &Path {
		&self.0
	}
}

impl Drop for TempDir {
	fn drop(&mut self) {
		let _ = fs::remove_dir_all(&self.0);
	}
}

#[test]
fn sandboxing_blocks_path_traversal_absolute_paths_and_escaping_symlinks() {
	let outer = TempDir::new("mochi_sandbox_outer");
	let project = outer.path().join("project");
	fs::create_dir_all(project.join("models")).unwrap();
	fs::write(outer.path().join("secret.glb"), b"not-a-real-glb").unwrap();

	// Relative path escaping project root (../secret.glb)
	let escaping_ron = r#"RawAsset(name: "Escape", source: File("../../secret.glb"))"#;
	let err = RawAsset::compile_str(&project, project.join("models"), escaping_ron).unwrap_err();
	assert!(
		matches!(err, RawAssetError::PathOutsideProject(_)),
		"expected PathOutsideProject for relative traversal, got: {err:?}"
	);

	// Absolute path outside project root
	let abs_secret = outer.path().join("secret.glb");
	let abs_ron = format!(
		r#"RawAsset(name: "AbsEscape", source: File("{}"))"#,
		abs_secret.display().to_string().replace('\\', "/")
	);
	let err = RawAsset::compile_str(&project, &project, &abs_ron).unwrap_err();
	assert!(
		matches!(err, RawAssetError::PathOutsideProject(_)),
		"expected PathOutsideProject for absolute path, got: {err:?}"
	);

	// Symlink inside project pointing outside project root
	#[cfg(unix)]
	{
		let link_path = project.join("models/link.glb");
		std::os::unix::fs::symlink(&abs_secret, &link_path).unwrap();
		let sym_ron = r#"RawAsset(name: "SymEscape", source: File("models/link.glb"))"#;
		let err = RawAsset::compile_str(&project, &project, sym_ron).unwrap_err();
		assert!(
			matches!(err, RawAssetError::PathOutsideProject(_)),
			"expected PathOutsideProject for escaping symlink, got: {err:?}"
		);
	}
}

#[test]
fn non_multiple_of_4_texture_mips_and_compression_block_sizes() {
	let tmp = TempDir::new("mochi_tex_compress");
	let tex_dir = tmp.path().join("textures");
	let model_dir = tmp.path().join("models");
	fs::create_dir_all(&tex_dir).unwrap();
	fs::create_dir_all(&model_dir).unwrap();

	// Create a real 7x5 RGBA PNG (odd dimensions, not a multiple of 4!)
	// Expected mip chain: 7x5 -> 3x2 -> 1x1 (3 mip levels)
	let mut img = image::RgbaImage::new(7, 5);
	for (x, y, px) in img.enumerate_pixels_mut() {
		*px = image::Rgba([(x * 35) as u8, (y * 50) as u8, 128, 255]);
	}
	img.save(tex_dir.join("odd.png")).unwrap();

	let asset_ron = r#"RawAsset(
		name: "OddTexBox",
		source: Primitive(Box(size: (1.0, 1.0, 1.0))),
		materials: [
			RawMaterial(
				name: "Mat",
				base_color_texture: Some("textures/odd.png"),
			),
		],
	)"#;
	let asset_path = model_dir.join("odd_box.masset.ron");
	fs::write(&asset_path, asset_ron).unwrap();

	// Uncompressed RGBA8 check
	let raw_bytes = RawAsset::compile_file_with_compression(tmp.path(), &asset_path, TextureCompression::None).unwrap();
	let raw_reader = MAssetReader::load(&raw_bytes).unwrap();
	let raw_tex = &raw_reader.meta().textures[0];
	assert_eq!(raw_tex.format, TextureFormat::Rgba8Srgb);
	assert_eq!((raw_tex.width, raw_tex.height), (7, 5));
	assert_eq!(raw_tex.mip_offsets.len(), 3, "7x5 must produce 3 mips (7x5, 3x2, 1x1)");
	assert_eq!(raw_reader.blob(raw_tex.data).len(), (7 * 5 + 3 * 2 + 1) * 4);

	// Block-compressed BC7 & ASTC 4x4 checks (when compress feature is enabled)
	#[cfg(feature = "compress")]
	{
		// Expected 4x4 block counts:
		// mip0 7x5 -> ceil(7/4)*ceil(5/4) = 2*2 = 4 blocks = 64 bytes
		// mip1 3x2 -> ceil(3/4)*ceil(2/4) = 1*1 = 1 block  = 16 bytes
		// mip2 1x1 -> ceil(1/4)*ceil(1/4) = 1*1 = 1 block  = 16 bytes
		let expected_total = (4 + 1 + 1) * 16;
		let expected_offsets = vec![0u64, 64, 80];

		for (target, expected_fmt) in [
			(TextureCompression::Bc7, TextureFormat::Bc7Srgb),
			(TextureCompression::Astc4x4, TextureFormat::Astc4x4Srgb),
		] {
			let bytes = RawAsset::compile_file_with_compression(tmp.path(), &asset_path, target).unwrap();
			let reader = MAssetReader::load(&bytes).unwrap();
			let tex = &reader.meta().textures[0];
			assert_eq!(tex.format, expected_fmt);
			assert_eq!(tex.data.offset % 256, 0, "compressed texture must be 256-byte aligned");
			assert_eq!(tex.mip_offsets, expected_offsets);
			assert_eq!(reader.blob(tex.data).len(), expected_total);
		}
	}
}

#[test]
fn workspace_test_assets_cook_cleanly() {
	let workspace_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
		.parent()
		.unwrap()
		.parent()
		.unwrap()
		.to_path_buf();

	// Smoke-cook a primitive and a GLB asset
	let phys_proj = workspace_root.join("examples/physics_test");
	for asset_rel in ["models/cube.masset.ron", "models/duck.masset.ron"] {
		let bytes = RawAsset::compile_file(&phys_proj, asset_rel).unwrap_or_else(|e| panic!("failed to compile {asset_rel}: {e}"));
		let reader = MAssetReader::load(&bytes).unwrap();
		assert!(!reader.meta().submeshes.is_empty(), "{asset_rel} cooked with 0 submeshes");
		assert!(!reader.meta().materials.is_empty(), "{asset_rel} cooked with 0 materials");
	}
}

#[test]
fn image_file_cooks_to_single_srgb_texture_with_mips() {
	let tmp = TempDir::new("mochi_image_cook");
	let img = image::RgbaImage::from_pixel(8, 4, image::Rgba([255, 128, 0, 200]));
	img.save(tmp.path().join("spark.png")).unwrap();

	let ron = r#"RawAsset(name: "Spark", source: File("spark.png"))"#;
	let bytes = RawAsset::compile_str(tmp.path(), tmp.path(), ron).unwrap();
	let reader = MAssetReader::load(&bytes).unwrap();
	let meta = reader.meta();

	assert!(meta.submeshes.is_empty());
	assert_eq!(meta.textures.len(), 1);
	let tex = &meta.textures[0];
	assert_eq!((tex.width, tex.height), (8, 4));
	assert_eq!(tex.mip_levels, 4, "8x4 -> 4x2 -> 2x1 -> 1x1");
	if TextureCompression::default().effective() == TextureCompression::Bc7 {
		assert_eq!(tex.format, TextureFormat::Bc7Srgb);
	} else {
		assert_eq!(tex.format, TextureFormat::Rgba8Srgb);
		assert_eq!(&reader.blob(tex.data)[..4], &[255, 128, 0, 200]);
	}
}

#[test]
fn cooked_header_records_texture_codec() {
	let tmp = TempDir::new("mochi_codec_header");
	image::RgbaImage::from_pixel(4, 4, image::Rgba([10, 20, 30, 255]))
		.save(tmp.path().join("a.png"))
		.unwrap();
	fs::write(tmp.path().join("a.masset.ron"), r#"RawAsset(name: "A", source: File("a.png"))"#).unwrap();

	let none = RawAsset::compile_file_with_compression(tmp.path(), "a.masset.ron", TextureCompression::None).unwrap();
	assert!(TextureCompression::None.matches_cooked(&none));
	assert!(!TextureCompression::Astc4x4.matches_cooked(&none) || TextureCompression::Astc4x4.effective() == TextureCompression::None);

	let bc7 = RawAsset::compile_file_with_compression(tmp.path(), "a.masset.ron", TextureCompression::Bc7).unwrap();
	assert!(TextureCompression::Bc7.matches_cooked(&bc7));
	assert!(!TextureCompression::Bc7.matches_cooked(b"not an asset"));
}

#[test]
fn hdri_asset_cooks_radiance_hdr_to_rgba16f_masset() {
	let tmp = TempDir::new("hdri_cook");
	let hdr_path = tmp.path().join("env.hdr");

	// Minimal uncompressed 2x2 Radiance RGBE .hdr file
	let mut hdr_bytes = b"#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y 2 +X 2\n".to_vec();
	for _ in 0..4 {
		hdr_bytes.extend_from_slice(&[128, 128, 128, 129]);
	}
	fs::write(&hdr_path, &hdr_bytes).unwrap();

	let asset_ron = r#"RawAsset(
		name: "TestHdri",
		source: Hdri("env.hdr"),
	)"#;

	let cooked = RawAsset::compile_str(tmp.path(), tmp.path(), asset_ron).unwrap();
	let reader = MAssetReader::load(&cooked).unwrap();
	let meta = reader.meta();
	assert_eq!(meta.textures.len(), 1);
	let tex = &meta.textures[0];
	assert_eq!(tex.format, TextureFormat::Rgba16F);
	assert_eq!(tex.width, 2);
	assert_eq!(tex.height, 2);
	assert_eq!(reader.blob(tex.data).len(), 2 * 2 * 8);
}

#[test]
fn shader_asset_cooks_spv() {
	let tmp = TempDir::new("custom_pp");
	fs::create_dir_all(tmp.path().join("shaders")).unwrap();

	// Minimal valid SPIR-V magic + 4 words (20 bytes)
	let dummy_spv: [u8; 20] = [
		0x03, 0x02, 0x23, 0x07, // SPIR-V magic
		0x00, 0x06, 0x01, 0x00, // version 1.6
		0x00, 0x00, 0x00, 0x00, // generator
		0x01, 0x00, 0x00, 0x00, // bound
		0x00, 0x00, 0x00, 0x00, // schema
	];
	fs::write(tmp.path().join("shaders/invert.spv"), dummy_spv).unwrap();

	let asset_ron = r#"RawAsset(
		name: "InvertPost",
		source: Shader(
			path: "invert.spv",
			stage: Fragment,
			entry: "main",
		),
	)"#;
	let compiled_asset = RawAsset::compile_str(tmp.path(), tmp.path().join("shaders"), asset_ron).unwrap();
	let asset_reader = MAssetReader::load(&compiled_asset).unwrap();
	assert_eq!(asset_reader.meta().shaders.len(), 1);
	let sh = &asset_reader.meta().shaders[0];
	assert_eq!(sh.name, "InvertPost");
	assert_eq!(sh.stage, mochi_files::masset::ShaderStageKind::Fragment);
	assert_eq!(sh.entry, "main");
	assert_eq!(asset_reader.blob(sh.spirv), &dummy_spv);
}

#[test]
fn shader_graph_generates_valid_qw_and_cooks_to_spirv() {
	use mochi_files::shader_graph::{ShaderGraph, ShaderGraphLink, ShaderGraphNode, ShaderKind, ShaderNodeKind};

	let graph = ShaderGraph {
		name: "InvertMix".to_string(),
		kind: ShaderKind::PostProcess,
		nodes: vec![
			ShaderGraphNode {
				id: 1,
				kind: ShaderNodeKind::ScreenColor,
				position: [40.0, 80.0],
			},
			ShaderGraphNode {
				id: 2,
				kind: ShaderNodeKind::OneMinus,
				position: [240.0, 180.0],
			},
			ShaderGraphNode {
				id: 3,
				kind: ShaderNodeKind::ParamFloat { index: 0 },
				position: [240.0, 280.0],
			},
			ShaderGraphNode {
				id: 4,
				kind: ShaderNodeKind::Mix,
				position: [440.0, 120.0],
			},
			ShaderGraphNode {
				id: 5,
				kind: ShaderNodeKind::PostProcessOutput,
				position: [660.0, 120.0],
			},
		],
		links: vec![
			ShaderGraphLink {
				from_node: 1,
				from_pin: 0,
				to_node: 2,
				to_pin: 0,
			},
			ShaderGraphLink {
				from_node: 1,
				from_pin: 0,
				to_node: 4,
				to_pin: 0,
			},
			ShaderGraphLink {
				from_node: 2,
				from_pin: 0,
				to_node: 4,
				to_pin: 1,
			},
			ShaderGraphLink {
				from_node: 3,
				from_pin: 0,
				to_node: 4,
				to_pin: 2,
			},
			ShaderGraphLink {
				from_node: 4,
				from_pin: 0,
				to_node: 5,
				to_pin: 0,
			},
		],
	};

	let qw_src = graph.generate_qw().unwrap();
	assert!(qw_src.contains("![fragment]"));
	assert!(qw_src.contains("pc.params[0]"));

	let qw_available = std::process::Command::new("qw")
		.arg("--version")
		.output()
		.is_ok_and(|o| o.status.success());
	if !qw_available {
		return;
	}

	let tmp = TempDir::new("shader_graph_cook");
	fs::create_dir_all(tmp.path().join("shaders")).unwrap();
	let graph_ron = ron::ser::to_string_pretty(&graph, ron::ser::PrettyConfig::default()).unwrap();
	fs::write(tmp.path().join("shaders/invert_mix.mshader.ron"), &graph_ron).unwrap();

	let asset_ron = r#"RawAsset(
		name: "InvertMix",
		source: ShaderGraph("invert_mix.mshader.ron"),
	)"#;
	let compiled = RawAsset::compile_str(tmp.path(), tmp.path().join("shaders"), asset_ron).unwrap();
	let reader = MAssetReader::load(&compiled).unwrap();
	assert_eq!(reader.meta().shaders.len(), 1);
	let spv = reader.blob(reader.meta().shaders[0].spirv);
	assert!(spv.len() >= 20 && spv.len() % 4 == 0);

	if std::process::Command::new("spirv-val")
		.arg("--version")
		.output()
		.is_ok_and(|o| o.status.success())
	{
		let spv_path = tmp.path().join("out.spv");
		fs::write(&spv_path, spv).unwrap();
		let val = std::process::Command::new("spirv-val")
			.args(["--target-env", "vulkan1.3", "--scalar-block-layout", spv_path.to_str().unwrap()])
			.output()
			.unwrap();
		assert!(val.status.success(), "spirv-val failed: {}", String::from_utf8_lossy(&val.stderr));
	}
}

#[test]
fn object_surface_shader_graph_generates_valid_qw_and_cooks_to_spirv() {
	use mochi_files::shader_graph::{ShaderGraph, ShaderGraphLink, ShaderGraphNode, ShaderKind, ShaderNodeKind};

	let graph = ShaderGraph {
		name: "RimSurface".to_string(),
		kind: ShaderKind::ObjectSurface,
		nodes: vec![
			ShaderGraphNode {
				id: 1,
				kind: ShaderNodeKind::BaseColor,
				position: [40.0, 80.0],
			},
			ShaderGraphNode {
				id: 2,
				kind: ShaderNodeKind::Fresnel,
				position: [40.0, 220.0],
			},
			ShaderGraphNode {
				id: 3,
				kind: ShaderNodeKind::ConstVec3([0.2, 0.7, 1.0]),
				position: [40.0, 340.0],
			},
			ShaderGraphNode {
				id: 4,
				kind: ShaderNodeKind::Mul,
				position: [260.0, 260.0],
			},
			ShaderGraphNode {
				id: 5,
				kind: ShaderNodeKind::SurfaceOutput,
				position: [480.0, 140.0],
			},
		],
		links: vec![
			ShaderGraphLink {
				from_node: 1,
				from_pin: 0,
				to_node: 5,
				to_pin: 0,
			},
			ShaderGraphLink {
				from_node: 3,
				from_pin: 0,
				to_node: 4,
				to_pin: 0,
			},
			ShaderGraphLink {
				from_node: 2,
				from_pin: 0,
				to_node: 4,
				to_pin: 1,
			},
			ShaderGraphLink {
				from_node: 4,
				from_pin: 0,
				to_node: 5,
				to_pin: 1,
			},
		],
	};

	let qw_src = graph.generate_qw().unwrap();
	assert!(qw_src.contains("![fragment]"));
	assert!(qw_src.contains("in_world_pos"));

	let qw_available = std::process::Command::new("qw")
		.arg("--version")
		.output()
		.is_ok_and(|o| o.status.success());
	if !qw_available {
		return;
	}

	let tmp = TempDir::new("obj_surface_cook");
	fs::create_dir_all(tmp.path().join("shaders")).unwrap();
	let graph_ron = ron::ser::to_string_pretty(&graph, ron::ser::PrettyConfig::default()).unwrap();
	fs::write(tmp.path().join("shaders/rim.mshader.ron"), &graph_ron).unwrap();

	let asset_ron = r#"RawAsset(
		name: "RimSurface",
		source: ShaderGraph("rim.mshader.ron"),
	)"#;
	let compiled = RawAsset::compile_str(tmp.path(), tmp.path().join("shaders"), asset_ron).unwrap();
	let reader = MAssetReader::load(&compiled).unwrap();
	assert_eq!(reader.meta().shaders.len(), 1);
	let spv = reader.blob(reader.meta().shaders[0].spirv);
	assert!(spv.len() >= 20 && spv.len() % 4 == 0);

	if std::process::Command::new("spirv-val")
		.arg("--version")
		.output()
		.is_ok_and(|o| o.status.success())
	{
		let spv_path = tmp.path().join("out.spv");
		fs::write(&spv_path, spv).unwrap();
		let val = std::process::Command::new("spirv-val")
			.args(["--target-env", "vulkan1.3", "--scalar-block-layout", spv_path.to_str().unwrap()])
			.output()
			.unwrap();
		assert!(val.status.success(), "spirv-val failed: {}", String::from_utf8_lossy(&val.stderr));
	}

	// Verify RawMaterial.shader cooks into MaterialDesc.shader_asset
	let prim_ron = r#"RawAsset(
		name: "RimSphere",
		source: Primitive(Sphere(radius: 1.0)),
		materials: [
			RawMaterial(
				name: "RimMat",
				shader: Some("shaders/rim.masset"),
			),
		],
	)"#;
	let prim_bytes = RawAsset::compile_str(tmp.path(), tmp.path(), prim_ron).unwrap();
	let prim_reader = MAssetReader::load(&prim_bytes).unwrap();
	assert_eq!(prim_reader.meta().materials[0].shader_asset.as_deref(), Some("shaders/rim.masset"));
}

#[test]
fn standalone_material_cooks() {
	let tmp = TempDir::new("standalone_mat_override");
	let mat_dir = tmp.path().join("materials");
	fs::create_dir_all(&mat_dir).unwrap();

	let mat_ron = r#"RawAsset(
		name: "GoldMat",
		source: Material,
		materials: [
			RawMaterial(
				name: "Gold",
				base_color: (1.0, 0.8, 0.2, 1.0),
				roughness: 0.2,
				metallic: 0.95,
				shader: Some("shaders/custom.masset"),
			),
		],
	)"#;
	let mat_bytes = RawAsset::compile_str(tmp.path(), &mat_dir, mat_ron).unwrap();
	let mat_reader = MAssetReader::load(&mat_bytes).unwrap();
	assert!(mat_reader.meta().submeshes.is_empty());
	assert_eq!(mat_reader.meta().materials.len(), 1);
	assert_eq!(mat_reader.meta().materials[0].name, "Gold");
	assert!((mat_reader.meta().materials[0].metallic - 0.95).abs() < 1e-6);
	assert_eq!(mat_reader.meta().materials[0].shader_asset.as_deref(), Some("shaders/custom.masset"));
}

#[test]
fn gltf_forward_turns_the_model_to_negative_z() {
	let tmp = TempDir::new("mochi_forward_cook");
	let glb = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/physics_test/models/duck.glb");
	fs::copy(&glb, tmp.path().join("duck.glb")).unwrap();
	let cook = |forward: &str| {
		let rel = format!("duck_{forward}.masset.ron");
		fs::write(
			tmp.path().join(&rel),
			format!(r#"RawAsset(name: "Duck", source: File("duck.glb"), forward: {forward})"#),
		)
		.unwrap();
		RawAsset::compile_file(tmp.path(), &rel).unwrap()
	};
	let (turned, kept) = (cook("PosZ"), cook("NegZ"));
	let (turned, kept) = (MAssetReader::load(&turned).unwrap(), MAssetReader::load(&kept).unwrap());
	let positions = |r: &MAssetReader| -> Vec<[f32; 3]> {
		r.blob(r.meta().submeshes[0].positions)
			.as_chunks::<12>()
			.0
			.iter()
			.map(|c| std::array::from_fn(|i| f32::from_le_bytes(c[i * 4..i * 4 + 4].try_into().unwrap())))
			.collect()
	};
	let (a, b) = (positions(&turned), positions(&kept));
	assert_eq!(a.len(), b.len());
	assert!(!a.is_empty());
	for (p, q) in a.iter().zip(&b) {
		assert_eq!(*p, [-q[0], q[1], -q[2]], "a +Z model is turned 180° about Y");
	}
	for (n, m) in turned.meta().nodes.iter().zip(&kept.meta().nodes) {
		assert_eq!(n.translation, [-m.translation[0], m.translation[1], -m.translation[2]]);
		assert_eq!(n.rotation, [-m.rotation[0], m.rotation[1], -m.rotation[2], m.rotation[3]]);
	}
}
