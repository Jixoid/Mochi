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
use mochi_files::mscene::{Component, MSceneReader, ParticleBlendMode, ParticleEmitterDesc, ParticleSimulationSpace};
use mochi_files::mscene_raw::{RawScene, RawSceneError};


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
fn scene_flattens_children_interns_paths_and_rejects_dangling_joints() {
	let tmp = TempDir::new("mochi_scene_cook");
	fs::create_dir_all(tmp.path().join("scenes")).unwrap();

	let scene_ron = r#"RawScene(
		name: "HierarchyTest",
		entities: [
			(
				name: "Root",
				components: [
					Mesh(asset: "models/cube.masset.ron"),
					Script(path: "scripts/a.qw"),
				],
				children: [
					(
						name: "ChildA",
						components: [
							Mesh(asset: "models/cube.masset.ron"),
							Script(path: "scripts/a.qw"),
							Joint(target_entity: "Root", kind: Fixed),
						],
					),
				],
			),
		],
	)"#;

	let bytes = RawScene::compile_str(tmp.path(), tmp.path().join("scenes"), scene_ron).unwrap();
	let reader = MSceneReader::load(&bytes).unwrap();
	let data = reader.data();

	// Children flattened with valid parent index
	assert_eq!(data.entities.len(), 2);
	assert_eq!(data.entities[0].name, "Root");
	assert_eq!(data.entities[0].parent, None);
	assert_eq!(data.entities[1].name, "ChildA");
	assert_eq!(data.entities[1].parent, Some(0));

	// Asset/script interning & `.masset.ron` -> `.masset` normalization
	assert_eq!(data.assets, vec!["models/cube.masset".to_string()]);
	assert_eq!(data.scripts, vec!["scripts/a.qw".to_string()]);

	// Joint target resolved from "Root" -> entity index 0
	let has_resolved_joint = data.entities[1]
		.components
		.iter()
		.any(|c| matches!(c, Component::Joint { target_entity: 0, .. }));
	assert!(has_resolved_joint, "expected Joint target 'Root' to resolve to entity index 0");

	// Dangling joint target must fail cleanly
	let bad_joint_ron = r#"RawScene(
		name: "DanglingJoint",
		entities: [
			(
				name: "Solo",
				components: [
					Joint(target_entity: "NonExistentEntity", kind: Fixed),
				],
			),
		],
	)"#;
	let err = RawScene::compile_str(tmp.path(), tmp.path().join("scenes"), bad_joint_ron).unwrap_err();
	assert!(
		matches!(err, RawSceneError::UnknownTargetEntity(_)),
		"expected UnknownTargetEntity error, got: {err:?}"
	);
}

#[test]
fn workspace_test_scenes_and_assets_cook_and_roundtrip_cleanly() {
	let workspace_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
		.parent()
		.unwrap()
		.parent()
		.unwrap()
		.to_path_buf();

	let scenes = [
		("examples/physics_test", "scenes/physics_cubes.mscene.ron"),
		("examples/physics_test", "scenes/physics_heavy_cubes.mscene.ron"),
		("examples/khronos_test", "scenes/main.mscene.ron"),
		("examples/skinning_test", "scenes/skinning_test.mscene.ron"),
		("examples/nav_test", "scenes/main.mscene.ron"),
		("examples/anim_graph_test", "scenes/main.mscene.ron"),
		("examples/audio_test", "scenes/main.mscene.ron"),
		("examples/lights_test", "scenes/main.mscene.ron"),
		("examples/post_fx_test", "scenes/aa.mscene.ron"),
		("examples/post_fx_test", "scenes/motion_blur.mscene.ron"),
		("examples/post_fx_test", "scenes/dof.mscene.ron"),
		("examples/prefab_tween_test", "scenes/gallery.mscene.ron"),
		("examples/prefab_tween_test", "scenes/arena.mscene.ron"),
		("examples/physics_joints_test", "scenes/main.mscene.ron"),
	];

	for (proj_rel, scene_rel) in scenes {
		let proj = workspace_root.join(proj_rel);
		let bytes = RawScene::compile_file(&proj, scene_rel).unwrap_or_else(|e| panic!("failed to compile {proj_rel}/{scene_rel}: {e}"));
		let reader = MSceneReader::load(&bytes).unwrap_or_else(|e| panic!("failed to read cooked {proj_rel}/{scene_rel}: {e}"));
		assert!(!reader.data().entities.is_empty(), "{proj_rel}/{scene_rel} cooked with 0 entities");
	}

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
fn particle_emitter_cooks_with_defaults_and_overrides() {
	let tmp = TempDir::new("mochi_particles_cook");
	fs::create_dir_all(tmp.path().join("scenes")).unwrap();
	fs::create_dir_all(tmp.path().join("textures")).unwrap();
	fs::write(tmp.path().join("textures/smoke.masset.ron"), r#"RawAsset(name: "Smoke", source: File("smoke.png"))"#).unwrap();

	let scene_ron = r#"RawScene(
		name: "Particles",
		entities: [
			(name: "Default", components: [ParticleEmitter()]),
			(
				name: "Smoke",
				components: [
					ParticleEmitter(
						spawn_rate: 40.0,
						lifetime: (2.0, 3.5),
						start_color: (0.5, 0.5, 0.5, 0.6),
						blend_mode: AlphaBlend,
						simulation_space: Local,
						texture: "../textures/smoke.masset.ron",
					),
				],
			),
		],
	)"#;

	let bytes = RawScene::compile_str(tmp.path(), tmp.path().join("scenes"), scene_ron).unwrap();
	let reader = MSceneReader::load(&bytes).unwrap();
	let data = reader.data();

	assert_eq!(data.entities[0].components, vec![Component::ParticleEmitter(ParticleEmitterDesc::default())]);

	let Component::ParticleEmitter(smoke) = &data.entities[1].components[0] else {
		panic!("expected ParticleEmitter, got {:?}", data.entities[1].components[0]);
	};
	assert_eq!(smoke.spawn_rate, 40.0);
	assert_eq!(smoke.lifetime, [2.0, 3.5]);
	assert_eq!(smoke.start_color, [0.5, 0.5, 0.5, 0.6]);
	assert_eq!(smoke.blend_mode, ParticleBlendMode::AlphaBlend);
	assert_eq!(smoke.simulation_space, ParticleSimulationSpace::Local);
	assert_eq!(smoke.texture, "textures/smoke.masset");
	assert_eq!(smoke.max_particles, ParticleEmitterDesc::default().max_particles);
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
fn legacy_scene_ron_without_post_process_or_sky_uses_defaults() {
	let tmp = TempDir::new("legacy_scene");
	fs::create_dir_all(tmp.path().join("scenes")).unwrap();

	let legacy_ron = r#"RawScene(
		name: "Legacy",
		settings: (
			gravity: (0.0, -9.81, 0.0),
			ambient_color: (0.05, 0.05, 0.05, 1.0),
		),
		entities: [],
	)"#;

	let bytes = RawScene::compile_str(tmp.path(), tmp.path().join("scenes"), legacy_ron).unwrap();
	let reader = MSceneReader::load(&bytes).unwrap();
	let settings = &reader.data().settings;

	assert_eq!(settings.post_process, mochi_files::mscene::PostProcessSettings::default());
	assert_eq!(settings.sky, mochi_files::mscene::SkySettings::default());
	assert_eq!(settings.fog, mochi_files::mscene::FogSettings::default());
}

#[test]
fn fog_and_auto_exposure_settings_cook_with_partial_overrides() {
	let tmp = TempDir::new("fog_scene");
	fs::create_dir_all(tmp.path().join("scenes")).unwrap();

	let ron = r#"RawScene(
		name: "Foggy",
		settings: (
			post_process: (
				auto_exposure_enabled: true,
				auto_exposure_max_ev: 5.0,
			),
			fog: (
				enabled: true,
				density: 0.05,
				color: (0.2, 0.3, 0.4),
			),
		),
		entities: [],
	)"#;

	let bytes = RawScene::compile_str(tmp.path(), tmp.path().join("scenes"), ron).unwrap();
	assert!(mochi_files::mscene::is_current_format(&bytes));
	let reader = MSceneReader::load(&bytes).unwrap();
	let settings = &reader.data().settings;

	let pp_default = mochi_files::mscene::PostProcessSettings::default();
	assert!(settings.post_process.auto_exposure_enabled);
	assert_eq!(settings.post_process.auto_exposure_max_ev, 5.0);
	assert_eq!(settings.post_process.auto_exposure_min_ev, pp_default.auto_exposure_min_ev);
	assert_eq!(settings.post_process.auto_exposure_speed_down, pp_default.auto_exposure_speed_down);

	let fog_default = mochi_files::mscene::FogSettings::default();
	assert!(settings.fog.enabled);
	assert_eq!(settings.fog.density, 0.05);
	assert_eq!(settings.fog.color, [0.2, 0.3, 0.4]);
	assert_eq!(settings.fog.height_falloff, fog_default.height_falloff);
	assert_eq!(settings.fog.max_opacity, fog_default.max_opacity);

	// Header of an older format version is reported as stale
	let mut old = bytes.clone();
	old[32] = 1;
	old[33] = 0;
	assert!(!mochi_files::mscene::is_current_format(&old));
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
fn prefab_ron_cooks_hierarchy_and_roundtrips_binary() {
	let tmp = TempDir::new("prefab_cook");
	fs::create_dir_all(tmp.path().join("prefabs")).unwrap();
	fs::create_dir_all(tmp.path().join("models")).unwrap();
	fs::write(tmp.path().join("models/crate.masset.ron"), "").unwrap();

	let prefab_ron = r#"RawPrefab(
		name: "ExplosiveCrate",
		root: (
			name: "CrateRoot",
			components: [
				Mesh(asset: "models/crate.masset.ron"),
			],
			children: [
				(
					name: "SparkLight",
					components: [
						PointLight(color: (1.0, 0.5, 0.1), intensity: 5.0, radius: 4.0),
					],
				),
			],
		),
	)"#;

	let bytes = mochi_files::mprefab_raw::RawPrefab::compile_str(tmp.path(), tmp.path().join("prefabs"), prefab_ron).unwrap();
	let reader = mochi_files::mprefab::MPrefabReader::load(&bytes).unwrap();
	let data = reader.data();

	assert_eq!(data.name, "ExplosiveCrate");
	assert_eq!(data.entities.len(), 2);
	assert_eq!(data.entities[0].name, "CrateRoot");
	assert_eq!(data.entities[0].parent, None);
	assert_eq!(data.entities[1].name, "SparkLight");
	assert_eq!(data.entities[1].parent, Some(0));
	assert_eq!(data.assets, vec!["models/crate.masset".to_string()]);
}


#[test]
fn character_controller_cooks_with_defaults_and_overrides() {
	let tmp = TempDir::new("cc_scene");
	fs::create_dir_all(tmp.path().join("scenes")).unwrap();

	let ron = r#"RawScene(
		name: "Characters",
		entities: [
			(name: "Default", components: [CharacterController()]),
			(name: "Custom", components: [CharacterController(height: 2.2, step_height: 0.5)]),
		],
	)"#;

	let bytes = RawScene::compile_str(tmp.path(), tmp.path().join("scenes"), ron).unwrap();
	let reader = MSceneReader::load(&bytes).unwrap();
	let data = reader.data();
	let defaults = mochi_files::mscene::CharacterControllerDesc::default();

	assert_eq!(data.entities[0].components, vec![Component::CharacterController(defaults)]);
	let Component::CharacterController(custom) = &data.entities[1].components[0] else {
		panic!("expected CharacterController, got {:?}", data.entities[1].components[0]);
	};
	assert_eq!(custom.height, 2.2);
	assert_eq!(custom.step_height, 0.5);
	assert_eq!(custom.radius, defaults.radius);
	assert_eq!(custom.max_slope_deg, defaults.max_slope_deg);

	// Raw <-> desc round trip used by the Studio inspector
	let raw = mochi_files::mscene_raw::RawComponent::from_character_controller_desc(custom);
	assert_eq!(raw.to_character_controller_desc(), Some(*custom));
}

#[test]
fn shader_asset_cooks_spv_and_scene_roundtrips_custom_post_process_stages() {
	let tmp = TempDir::new("custom_pp");
	fs::create_dir_all(tmp.path().join("shaders")).unwrap();
	fs::create_dir_all(tmp.path().join("scenes")).unwrap();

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

	let scene_ron = r#"RawScene(
		name: "CustomPPScene",
		settings: (
			post_process: (
				custom_stages: [
					(
						name: "Invert",
						shader_asset: "shaders/invert.masset",
						injection: AfterTonemap,
						enabled: true,
						params: (1.0, 0.5, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0),
					),
				],
			),
		),
		entities: [],
	)"#;
	let scene_bytes = RawScene::compile_str(tmp.path(), tmp.path().join("scenes"), scene_ron).unwrap();
	let scene_reader = MSceneReader::load(&scene_bytes).unwrap();
	let stages = &scene_reader.data().settings.post_process.custom_stages;
	assert_eq!(stages.len(), 1);
	assert_eq!(stages[0].name, "Invert");
	assert_eq!(stages[0].shader_asset, "shaders/invert.masset");
	assert_eq!(stages[0].injection, mochi_files::mscene::PostProcessInjection::AfterTonemap);
	assert!(stages[0].enabled);
	assert_eq!(stages[0].params[0], 1.0);
	assert_eq!(stages[0].params[1], 0.5);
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
fn standalone_material_and_mesh_override_roundtrip() {
	let tmp = TempDir::new("standalone_mat_override");
	let mat_dir = tmp.path().join("materials");
	let scene_dir = tmp.path().join("scenes");
	fs::create_dir_all(&mat_dir).unwrap();
	fs::create_dir_all(&scene_dir).unwrap();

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

	let scene_ron = r#"RawScene(
		name: "OverrideScene",
		entities: [
			RawEntity(
				name: "MeshWithOverride",
				components: [
					Mesh(
						asset: "models/box.masset.ron",
						material_override: Some("materials/gold.masset.ron"),
					),
				],
			),
		],
	)"#;
	let scene_bytes = RawScene::compile_str(tmp.path(), &scene_dir, scene_ron).unwrap();
	let scene_reader = MSceneReader::load(&scene_bytes).unwrap();
	let data = scene_reader.data();
	assert_eq!(data.assets.len(), 2);
	match &data.entities[0].components[0] {
		mochi_files::mscene::Component::MeshRenderer {
			asset_id,
			material_override,
			..
		} => {
			assert_eq!(data.assets[*asset_id as usize], "models/box.masset");
			let ov = material_override.expect("material_override should be interned");
			assert_eq!(data.assets[ov as usize], "materials/gold.masset");
		}
		other => panic!("unexpected component: {other:?}"),
	}
}

#[test]
fn audio_components_cook_with_defaults_and_normalized_clip_path() {
	use mochi_files::mscene::{AudioAttenuation, AudioListenerDesc, AudioSourceDesc};

	let tmp = TempDir::new("mochi_audio_cook");
	fs::create_dir_all(tmp.path().join("scenes")).unwrap();
	fs::create_dir_all(tmp.path().join("sounds")).unwrap();
	fs::write(tmp.path().join("sounds/water.ogg"), b"").unwrap();

	let scene_ron = r#"RawScene(
		name: "Audio",
		entities: [
			(name: "Silent", components: [AudioSource(), AudioListener()]),
			(
				name: "Waterfall",
				components: [
					AudioSource(
						clip: "../sounds/./water.ogg",
						bus: "Ambience",
						looping: true,
						attenuation: InverseSquare,
						max_distance: 80.0,
					),
					AudioListener(active: false),
				],
			),
		],
	)"#;

	let bytes = RawScene::compile_str(tmp.path(), tmp.path().join("scenes"), scene_ron).unwrap();
	let reader = MSceneReader::load(&bytes).unwrap();
	let data = reader.data();

	assert_eq!(
		data.entities[0].components,
		vec![
			Component::AudioSource(AudioSourceDesc::default()),
			Component::AudioListener(AudioListenerDesc::default())
		]
	);

	let Component::AudioSource(water) = &data.entities[1].components[0] else {
		panic!("expected AudioSource, got {:?}", data.entities[1].components[0]);
	};
	assert_eq!(water.clip, "sounds/water.ogg");
	assert_eq!(water.bus, "Ambience");
	assert!(water.looping && water.autoplay && water.spatial);
	assert_eq!(water.attenuation, AudioAttenuation::InverseSquare);
	assert_eq!(water.max_distance, 80.0);
	assert_eq!(water.min_distance, AudioSourceDesc::default().min_distance);
	assert_eq!(data.entities[1].components[1], Component::AudioListener(AudioListenerDesc { active: false }));

	let escaping = r#"RawScene(name: "Bad", entities: [(name: "X", components: [AudioSource(clip: "../../outside.wav")])])"#;
	assert!(matches!(
		RawScene::compile_str(tmp.path(), tmp.path().join("scenes"), escaping),
		Err(RawSceneError::PathOutsideProject(_))
	));
}

#[test]
fn nav_agent_cooks_with_defaults_and_overrides() {
	use mochi_files::mscene::NavAgentDesc;

	let tmp = TempDir::new("mochi_navagent_cook");
	fs::create_dir_all(tmp.path().join("scenes")).unwrap();
	let scene_ron = r#"RawScene(
		name: "Agents",
		settings: (navigation: Some((agent_radius: 0.6))),
		entities: [
			(name: "Default", components: [NavAgent()]),
			(name: "Fast", components: [NavAgent(max_speed: 7.0, face_movement: false)]),
		],
	)"#;
	let bytes = RawScene::compile_str(tmp.path(), tmp.path().join("scenes"), scene_ron).unwrap();
	let reader = MSceneReader::load(&bytes).unwrap();
	let data = reader.data();
	assert_eq!(data.settings.navigation.as_ref().map(|n| n.agent_radius), Some(0.6));
	assert_eq!(data.entities[0].components, vec![Component::NavAgent(NavAgentDesc::default())]);
	let Component::NavAgent(fast) = data.entities[1].components[0] else {
		panic!("expected NavAgent");
	};
	assert_eq!((fast.max_speed, fast.face_movement, fast.radius), (7.0, false, NavAgentDesc::default().radius));
}

#[test]
fn nav_obstacle_and_link_cook_with_defaults() {
	use mochi_files::mscene::{NavLinkDesc, NavObstacleShape};

	let tmp = TempDir::new("mochi_navobstacle_cook");
	fs::create_dir_all(tmp.path().join("scenes")).unwrap();
	let scene_ron = r#"RawScene(
		name: "N",
		entities: [
			(name: "Crate", components: [NavObstacle()]),
			(name: "Pillar", components: [NavObstacle(shape: Cylinder(radius: 0.5, height: 3.0))]),
			(name: "Jump", components: [NavLink(end: (0.0, 1.0, 2.5), bidirectional: false)]),
		],
	)"#;
	let bytes = RawScene::compile_str(tmp.path(), tmp.path().join("scenes"), scene_ron).unwrap();
	let reader = MSceneReader::load(&bytes).unwrap();
	let c = |i: usize| reader.data().entities[i].components[0].clone();
	assert_eq!(c(0), Component::NavObstacle(NavObstacleShape::default()));
	assert_eq!(c(1), Component::NavObstacle(NavObstacleShape::Cylinder { radius: 0.5, height: 3.0 }));
	assert_eq!(
		c(2),
		Component::NavLink(NavLinkDesc {
			end: [0.0, 1.0, 2.5],
			radius: NavLinkDesc::default().radius,
			bidirectional: false
		})
	);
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
