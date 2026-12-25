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

use mochi_files::import::{self, CookedFile, ImportError, TextureCompression};
use mochi_files::mmaterial::Material;
use mochi_files::mmesh::MeshFile;
use mochi_files::mshader::{ShaderFile, ShaderStage};
use mochi_files::params::ShaderParam;
use mochi_files::mtexture::{TextureFile, TextureFormat};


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

fn cook(project: &Path, source: &str, compression: TextureCompression) -> Result<Vec<CookedFile>, ImportError> {
	import::cook(project, source, compression)
}

fn single(files: Vec<CookedFile>) -> Vec<u8> {
	assert_eq!(files.len(), 1);
	files.into_iter().next().unwrap().bytes
}

fn find<'a>(files: &'a [CookedFile], path: &str) -> &'a [u8] {
	&files.iter().find(|f| f.path == path).unwrap_or_else(|| panic!("'{path}' not cooked")).bytes
}

fn write_png(path: &Path, w: u32, h: u32) {
	fs::create_dir_all(path.parent().unwrap()).unwrap();
	let mut img = image::RgbaImage::new(w, h);
	for (x, y, px) in img.enumerate_pixels_mut() {
		*px = image::Rgba([(x * 35) as u8, (y * 50) as u8, 128, 255]);
	}
	img.save(path).unwrap();
}

fn qw_available() -> bool {
	std::process::Command::new("qw").arg("--version").output().is_ok_and(|o| o.status.success())
}

fn validate_spirv(dir: &Path, spv: &[u8]) {
	if !std::process::Command::new("spirv-val").arg("--version").output().is_ok_and(|o| o.status.success()) {
		return;
	}
	let spv_path = dir.join("out.spv");
	fs::write(&spv_path, spv).unwrap();
	let val = std::process::Command::new("spirv-val")
		.args(["--target-env", "vulkan1.3", "--scalar-block-layout", spv_path.to_str().unwrap()])
		.output()
		.unwrap();
	assert!(val.status.success(), "spirv-val failed: {}", String::from_utf8_lossy(&val.stderr));
}

#[test]
fn sandboxing_blocks_path_traversal_absolute_paths_and_escaping_symlinks() {
	let outer = TempDir::new("mochi_sandbox_outer");
	let project = outer.path().join("project");
	fs::create_dir_all(project.join("models")).unwrap();
	fs::write(outer.path().join("secret.glb"), b"not-a-real-glb").unwrap();
	let outside = |r: Result<Vec<CookedFile>, ImportError>| matches!(r, Err(ImportError::PathOutsideProject(_)));

	assert!(outside(cook(&project, "../secret.glb", TextureCompression::None)), "relative traversal");
	let abs = outer.path().join("secret.glb").display().to_string().replace('\\', "/");
	assert!(outside(cook(&project, &abs, TextureCompression::None)), "absolute path");

	fs::write(project.join("escape.mmaterial.ron"), r#"(base_color_texture: Some("../secret.png"))"#).unwrap();
	fs::write(outer.path().join("secret.png"), b"").unwrap();
	assert!(outside(cook(&project, "escape.mmaterial.ron", TextureCompression::None)), "material texture");

	#[cfg(unix)]
	{
		std::os::unix::fs::symlink(outer.path().join("secret.glb"), project.join("models/link.glb")).unwrap();
		assert!(outside(cook(&project, "models/link.glb", TextureCompression::None)), "escaping symlink");
	}
}

#[test]
fn non_multiple_of_4_texture_mips_and_compression_block_sizes() {
	let tmp = TempDir::new("mochi_tex_compress");
	// 7x5 -> 3x2 -> 1x1
	write_png(&tmp.path().join("textures/odd.png"), 7, 5);

	let bytes = single(cook(tmp.path(), "textures/odd.png", TextureCompression::None).unwrap());
	let tex = TextureFile::load(&bytes).unwrap();
	assert_eq!(tex.meta.format, TextureFormat::Rgba8);
	assert_eq!((tex.meta.width, tex.meta.height), (7, 5));
	assert_eq!(tex.meta.mip_offsets.len(), 3);
	assert_eq!(tex.data.len(), (7 * 5 + 3 * 2 + 1) * 4);

	#[cfg(feature = "compress")]
	{
		// 4x4 blocks of 16 bytes: 2*2 + 1 + 1
		for (target, format) in [(TextureCompression::Bc7, TextureFormat::Bc7), (TextureCompression::Astc4x4, TextureFormat::Astc4x4)] {
			let bytes = single(cook(tmp.path(), "textures/odd.png", target).unwrap());
			let tex = TextureFile::load(&bytes).unwrap();
			assert_eq!(tex.meta.format, format);
			assert_eq!(tex.meta.data.offset % 256, 0, "compressed texture must be 256-byte aligned");
			assert_eq!(tex.meta.mip_offsets, vec![0u64, 64, 80]);
			assert_eq!(tex.data.len(), (4 + 1 + 1) * 16);
		}
	}
}

#[test]
fn gltf_cooks_into_a_mesh_with_its_materials_and_textures() {
	let project = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/physics_test");
	let files = cook(&project, "models/duck.glb", TextureCompression::None).unwrap();
	let mesh = MeshFile::load(find(&files, "models/duck.glb.mmesh")).unwrap();
	assert!(!mesh.meta().submeshes.is_empty());
	assert_eq!(mesh.meta().slots[0].material, "models/duck.glb.material0.mmaterial");

	let material = Material::from_bytes(find(&files, "models/duck.glb.material0.mmaterial")).unwrap();
	let texture = material.base_color_texture.as_deref().expect("the duck has a base color texture");
	assert!(texture.starts_with("models/duck.glb.image") && texture.ends_with(".mtexture"));
	TextureFile::load(find(&files, texture)).unwrap();
	assert!(files.iter().all(|f| f.path.starts_with("models/duck.glb.")));
}

#[test]
fn image_file_cooks_to_one_texture_with_mips() {
	let tmp = TempDir::new("mochi_image_cook");
	image::RgbaImage::from_pixel(8, 4, image::Rgba([255, 128, 0, 200])).save(tmp.path().join("spark.png")).unwrap();

	let files = cook(tmp.path(), "spark.png", TextureCompression::default()).unwrap();
	assert_eq!(files[0].path, "spark.png.mtexture");
	let tex = TextureFile::load(&files[0].bytes).unwrap();
	assert_eq!((tex.meta.width, tex.meta.height), (8, 4));
	assert_eq!(tex.meta.mip_offsets.len(), 4, "8x4 -> 4x2 -> 2x1 -> 1x1");
	if TextureCompression::default().effective() == TextureCompression::Bc7 {
		assert_eq!(tex.meta.format, TextureFormat::Bc7);
	} else {
		assert_eq!(tex.meta.format, TextureFormat::Rgba8);
		assert_eq!(&tex.data[..4], &[255, 128, 0, 200]);
	}
}

#[test]
fn cooked_files_are_stale_when_the_source_sidecar_or_codec_changes() {
	let tmp = TempDir::new("mochi_codec_header");
	let target = tmp.path().join("target");
	write_png(&tmp.path().join("a.png"), 4, 4);
	let current = |c| import::is_cooked_current(tmp.path(), &target, "a.png", c);
	assert!(!current(TextureCompression::None), "missing output");

	for f in cook(tmp.path(), "a.png", TextureCompression::None).unwrap() {
		fs::create_dir_all(target.join(&f.path).parent().unwrap()).unwrap();
		fs::write(target.join(&f.path), f.bytes).unwrap();
	}
	assert!(current(TextureCompression::None));
	if TextureCompression::Bc7.effective() == TextureCompression::Bc7 {
		assert!(!current(TextureCompression::Bc7), "built with another codec");
	}

	std::thread::sleep(std::time::Duration::from_millis(20));
	fs::write(tmp.path().join("a.png.meta.ron"), "(generate_mipmaps: false)").unwrap();
	assert!(!current(TextureCompression::None), "sidecar is newer");
}

#[test]
fn cooked_shaders_are_stale_when_a_module_changes() {
	let tmp = TempDir::new("mochi_shader_modules");
	let target = tmp.path().join("target");
	fs::create_dir_all(tmp.path().join("shaders/lib")).unwrap();
	let write = |name: &str, text: &str| fs::write(tmp.path().join("shaders").join(name), text).unwrap();
	write("lib/mod.qw", "pub mod tint;\n");
	write("lib/tint.qw", "pub fun tint() -> f32 { 0.5 }\n");
	write("other.qw", "pub fun other() {}\n");
	write(
		"flat.qw",
		"mod lib;\nuse core::gpu::*;\nuse lib::tint::tint;\n![fragment]\npub fun main() -> ![loc = 0] vec4 { vec4::splat(tint()) }\n",
	);
	for f in cook(tmp.path(), "shaders/flat.qw", TextureCompression::None).unwrap() {
		fs::create_dir_all(target.join(&f.path).parent().unwrap()).unwrap();
		fs::write(target.join(&f.path), f.bytes).unwrap();
	}
	let current = || import::is_cooked_current(tmp.path(), &target, "shaders/flat.qw", TextureCompression::None);
	assert!(current());
	write("other.qw", "pub fun other() -> f32 { 1.0 }\n");
	assert!(current(), "the shader does not import it");
	write("lib/tint.qw", "pub fun tint() -> f32 { 0.7 }\n");
	assert!(!current(), "a module of a module changed");
}

#[test]
fn material_parameters_are_checked_and_packed() {
	let read = |params: &str| ron::from_str::<Material>(&format!("(params: [{params}])")).unwrap();
	let material = read(r#"(name: "tint", value: Color((1.0, 0.5, 0.0, 1.0))), (name: "speed", value: Float(2.0), range: Some((0.0, 4.0)))"#);
	assert_eq!(material.validate(), Ok(()));
	assert_eq!(ShaderParam::bytes(&material.params).len(), 20);
	assert!(read(r#"(name: "a", value: Int(1)), (name: "a", value: Int(2))"#).validate().is_err());
	let many: Vec<String> = (0..33).map(|i| format!(r#"(name: "p{i}", value: Vec4((0.0, 0.0, 0.0, 0.0)))"#)).collect();
	assert!(read(&many.join(", ")).validate().is_err());
}

#[test]
fn sidecar_settings_apply_and_default_when_missing() {
	let tmp = TempDir::new("mochi_sidecar");
	write_png(&tmp.path().join("a.png"), 8, 8);
	let mips = |tmp: &Path| TextureFile::load(&single(cook(tmp, "a.png", TextureCompression::None).unwrap())).unwrap().meta.mip_offsets.len();
	assert_eq!(mips(tmp.path()), 4);
	fs::write(tmp.path().join("a.png.meta.ron"), "(generate_mipmaps: false)").unwrap();
	assert_eq!(mips(tmp.path()), 1);
	fs::write(tmp.path().join("a.png.meta.ron"), "(compress: false)").unwrap();
	let plain = single(cook(tmp.path(), "a.png", TextureCompression::default()).unwrap());
	assert_eq!(TextureFile::load(&plain).unwrap().meta.format, TextureFormat::Rgba8);
	fs::write(tmp.path().join("a.png.mtexture"), &plain).unwrap();
	assert!(TextureCompression::default().matches_cooked_file(&tmp.path().join("a.png.mtexture")), "not stale because of the setting");
	fs::write(tmp.path().join("a.png.meta.ron"), "(unknown: 1)").unwrap();
	assert!(matches!(cook(tmp.path(), "a.png", TextureCompression::None), Err(ImportError::Ron(..))));
}

#[test]
fn hdr_cooks_to_rgba16f_texture() {
	let tmp = TempDir::new("hdri_cook");
	// Minimal uncompressed 2x2 Radiance RGBE file
	let mut hdr = b"#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y 2 +X 2\n".to_vec();
	for _ in 0..4 {
		hdr.extend_from_slice(&[128, 128, 128, 129]);
	}
	fs::write(tmp.path().join("env.hdr"), &hdr).unwrap();

	let bytes = single(cook(tmp.path(), "env.hdr", TextureCompression::default()).unwrap());
	let tex = TextureFile::load(&bytes).unwrap();
	assert_eq!(tex.meta.format, TextureFormat::Rgba16F);
	assert_eq!((tex.meta.width, tex.meta.height), (2, 2));
	assert_eq!(tex.data.len(), 2 * 2 * 8);
}

#[test]
fn a_shader_file_cooks_with_all_its_entry_points() {
	assert!(!import::is_cookable("scripts/player.qw"));
	if !qw_available() {
		return;
	}
	let tmp = TempDir::new("mochi_shader_entries");
	fs::create_dir_all(tmp.path().join("shaders")).unwrap();
	let write = |name: &str, text: &str| fs::write(tmp.path().join("shaders").join(name), text).unwrap();
	write(
		"cloth.qw",
		"use core::gpu::*;\n![vertex]\npub fun wave(![builtin: vertex_index] vid: u32) -> ![builtin: position] vec4 { vec4::splat(vid as f32) }\n\
		![fragment]\npub fun paint() -> ![loc = 0] vec4 { vec4::splat(1.0) }\n![fragment]\npub fun paint_dark() -> ![loc = 0] vec4 { vec4::splat(0.1) }\n",
	);
	write("noise.qw", "pub fun noise() -> f32 { 0.5 }\n");
	assert!(import::has_entry_point(&tmp.path().join("shaders/cloth.qw")));
	assert!(!import::has_entry_point(&tmp.path().join("shaders/noise.qw")));
	assert!(matches!(cook(tmp.path(), "shaders/noise.qw", TextureCompression::None), Err(ImportError::Shader(e)) if e.contains("has no `![vertex]`")));

	let shader = ShaderFile::load(&single(cook(tmp.path(), "shaders/cloth.qw", TextureCompression::None).unwrap())).unwrap();
	let formats = if shader.dxil.is_empty() { vec![&shader.spirv] } else { vec![&shader.spirv, &shader.dxil] };
	for code in formats {
		let mut entries: Vec<_> = code.entries().iter().map(|e| (e.name.as_str(), e.stage)).collect();
		entries.sort_by_key(|(name, _)| *name);
		assert_eq!(entries, [("paint", ShaderStage::Fragment), ("paint_dark", ShaderStage::Fragment), ("wave", ShaderStage::Vertex)]);
	}
}

#[test]
fn a_shader_uses_the_engine_library_as_a_crate() {
	if !qw_available() {
		return;
	}
	let tmp = TempDir::new("mochi_shader_library");
	fs::create_dir_all(tmp.path().join("shaders")).unwrap();
	let text = "use core::gpu::*;\nuse mochi::math::clamp_f32;\n\
		![fragment]\npub fun paint(![loc = 0] uv: vec2) -> ![loc = 0] vec4 { vec4::splat(clamp_f32(uv.x, 0.1, 0.9)) }\n";
	fs::write(tmp.path().join("shaders/a.qw"), text).unwrap();
	let shader = ShaderFile::load(&single(cook(tmp.path(), "shaders/a.qw", TextureCompression::None).unwrap())).unwrap();
	assert_eq!(shader.spirv.entries()[0].name, "paint");
	assert!(tmp.path().join("target/shader_library/spv/out.qwu").is_file());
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
	assert!(qw_src.contains("params.^.v[0]"));

	if !qw_available() {
		return;
	}
	let tmp = TempDir::new("shader_graph_cook");
	fs::create_dir_all(tmp.path().join("shaders")).unwrap();
	fs::write(tmp.path().join("shaders/invert_mix.mshader.ron"), ron::ser::to_string_pretty(&graph, Default::default()).unwrap()).unwrap();

	let bytes = single(cook(tmp.path(), "shaders/invert_mix.mshader.ron", TextureCompression::None).unwrap());
	let shader = ShaderFile::load(&bytes).unwrap();
	let entry = shader.spirv.select(ShaderStage::Fragment, None).unwrap().unwrap();
	validate_spirv(tmp.path(), &entry.code);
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

	if !qw_available() {
		return;
	}
	let tmp = TempDir::new("obj_surface_cook");
	fs::create_dir_all(tmp.path().join("shaders")).unwrap();
	fs::write(tmp.path().join("shaders/rim.mshader.ron"), ron::ser::to_string_pretty(&graph, Default::default()).unwrap()).unwrap();

	let bytes = single(cook(tmp.path(), "shaders/rim.mshader.ron", TextureCompression::None).unwrap());
	let shader = ShaderFile::load(&bytes).unwrap();
	validate_spirv(tmp.path(), &shader.spirv.entries()[0].code);
}

#[test]
fn material_cooks_with_cooked_file_references() {
	let tmp = TempDir::new("mochi_material_cook");
	write_png(&tmp.path().join("textures/gold.png"), 4, 4);
	fs::create_dir_all(tmp.path().join("shaders")).unwrap();
	fs::write(tmp.path().join("shaders/glint.qw"), "").unwrap();
	fs::create_dir_all(tmp.path().join("materials")).unwrap();
	fs::write(
		tmp.path().join("materials/gold.mmaterial.ron"),
		r#"(
			base_color: (1.0, 0.8, 0.2, 1.0),
			metallic: 0.95,
			base_color_texture: Some("textures/gold.png"),
			shader: Some("shaders/glint.qw"),
		)"#,
	)
	.unwrap();

	let files = cook(tmp.path(), "materials/gold.mmaterial.ron", TextureCompression::None).unwrap();
	assert_eq!(files[0].path, "materials/gold.mmaterial");
	let material = Material::from_bytes(&files[0].bytes).unwrap();
	assert!((material.metallic - 0.95).abs() < 1e-6);
	assert_eq!(material.roughness, 1.0, "unset fields keep their default");
	assert_eq!(material.base_color_texture.as_deref(), Some("textures/gold.png.mtexture"));
	assert_eq!(material.shader.as_deref(), Some("shaders/glint.qw.mshader"));
	assert_eq!(import::dependencies(tmp.path(), "materials/gold.mmaterial.ron"), ["textures/gold.png", "shaders/glint.qw"]);

	fs::write(tmp.path().join("materials/bad.mmaterial.ron"), r#"(normal_texture: Some("shaders/glint.qw"))"#).unwrap();
	assert!(matches!(cook(tmp.path(), "materials/bad.mmaterial.ron", TextureCompression::None), Err(ImportError::Material(_))));
}

#[test]
fn gltf_forward_turns_the_model_to_negative_z() {
	let tmp = TempDir::new("mochi_forward_cook");
	let glb = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/physics_test/models/duck.glb");
	let cook_facing = |forward: &str| {
		let name = format!("duck_{forward}.glb");
		fs::copy(&glb, tmp.path().join(&name)).unwrap();
		fs::write(tmp.path().join(format!("{name}.meta.ron")), format!("(forward: {forward})")).unwrap();
		let files = cook(tmp.path(), &name, TextureCompression::None).unwrap();
		find(&files, &format!("{name}.mmesh")).to_vec()
	};
	let (turned, kept) = (cook_facing("PosZ"), cook_facing("NegZ"));
	let (turned, kept) = (MeshFile::load(&turned).unwrap(), MeshFile::load(&kept).unwrap());
	let positions = |r: &MeshFile| -> Vec<[f32; 3]> {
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

#[test]
fn materials_can_use_the_textures_of_a_model() {
	let project = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/physics_test");
	let files = cook(&project, "models/duck.glb", TextureCompression::None).unwrap();
	let cooked = Material::from_bytes(find(&files, "models/duck.glb.material0.mmaterial")).unwrap();
	let extracted = cooked.source();
	let texture = extracted.base_color_texture.clone().unwrap();
	assert!(texture.starts_with("models/duck.glb#image"), "{texture}");
	assert_eq!(extracted.cooked(), cooked);

	let tmp = TempDir::new("mochi_extracted_material");
	fs::create_dir_all(tmp.path().join("models")).unwrap();
	fs::copy(project.join("models/duck.glb"), tmp.path().join("models/duck.glb")).unwrap();
	let text = ron::ser::to_string_pretty(&extracted, Default::default()).unwrap();
	fs::write(tmp.path().join("duck.mmaterial.ron"), text).unwrap();
	assert_eq!(import::dependencies(tmp.path(), "duck.mmaterial.ron"), ["models/duck.glb"]);
	let bytes = single(cook(tmp.path(), "duck.mmaterial.ron", TextureCompression::None).unwrap());
	assert_eq!(Material::from_bytes(&bytes).unwrap(), cooked);
}
