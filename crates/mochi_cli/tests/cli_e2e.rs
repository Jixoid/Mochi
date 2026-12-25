// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use mochi::project::ProjectConfig;
use mochi_files::mpak::MPakWriter;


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

fn run_cli(args: &[&str]) -> Output {
	Command::new(env!("CARGO_BIN_EXE_mochi"))
		.args(args)
		.output()
		.expect("failed to spawn mochi_cli binary")
}

fn create_minimal_cookable_project(root: &Path) {
	fs::create_dir_all(root.join("materials")).unwrap();
	fs::create_dir_all(root.join("scenes")).unwrap();

	fs::write(
		root.join("mochi.ron"),
		r#"(
	name: "CliTestGame",
	version: "0.1.0",
	window: (title: "CliTestGame", width: 1280, height: 720, vsync: true),
	scene: (start_scene: "scenes/main.mscene.ron"),
)
"#,
	)
	.unwrap();

	fs::write(
		root.join("materials/box.mmaterial.ron"),
		"(base_color: (0.8, 0.4, 0.2, 1.0), roughness: 0.5)\n",
	)
	.unwrap();

	fs::write(
		root.join("scenes/main.mscene.ron"),
		r#"(
	entities: [
		(id: Entity(1), components: {"Name": "Box", "Model": (mesh: Box(size: (1.0, 1.0, 1.0)), materials: ["materials/box.mmaterial.ron"])}),
	],
)
"#,
	)
	.unwrap();
}

#[test]
fn cli_init_creates_valid_project_and_rejects_non_empty_dir() {
	let tmp = TempDir::new("mochi_cli_init");
	let proj = tmp.path().join("my_game");
	let proj_str = proj.to_string_lossy().into_owned();

	let out = run_cli(&["init", &proj_str, "--name", "MyTestGame", "--no-git"]);
	assert!(
		out.status.success(),
		"init failed:\nstderr: {}",
		String::from_utf8_lossy(&out.stderr)
	);

	assert!(proj.join("mochi.ron").is_file());
	let scene = fs::read_to_string(proj.join("scenes/main.mscene.ron")).unwrap();
	let scene = mochi_files::document::Document::from_text(&scene).expect("init writes a valid scene");
	let problems = mochi::asset::check_document(&mochi::asset::engine_components(), &scene, mochi_files::document::DocumentKind::Scene, |p| proj.join(p).is_file());
	assert!(problems.is_empty(), "{problems:?}");
	assert!(proj.join("scripts/main.qw").is_file());

	let cfg = ProjectConfig::load(proj.join("mochi.ron")).expect("generated mochi.ron must be valid");
	assert_eq!(cfg.name, "MyTestGame");

	// Re-running init on the now non-empty directory must fail cleanly
	let second = run_cli(&["init", &proj_str, "--no-git"]);
	assert!(!second.status.success(), "init on non-empty directory must fail");
	let stderr = String::from_utf8_lossy(&second.stderr);
	assert!(stderr.contains("not empty"), "expected 'not empty' error, got: {stderr}");
}

#[test]
fn cli_compile_incremental_skips_up_to_date_and_force_rebuilds() {
	let tmp = TempDir::new("mochi_cli_compile");
	create_minimal_cookable_project(tmp.path());
	let proj_str = tmp.path().to_string_lossy().into_owned();

	// Cold compile
	let first = run_cli(&["compile", &proj_str, "--texture-format", "none"]);
	assert!(
		first.status.success(),
		"first compile failed:\nstderr: {}",
		String::from_utf8_lossy(&first.stderr)
	);
	assert!(tmp.path().join("target/materials/box.mmaterial").is_file());
	assert!(tmp.path().join("target/scenes/main.mscene").is_file());
	let stderr1 = String::from_utf8_lossy(&first.stderr);
	assert!(stderr1.contains("1 asset(s), 1 scene(s)"), "unexpected compile summary: {stderr1}");

	// Incremental compile must skip both outputs
	let second = run_cli(&["compile", &proj_str, "--texture-format", "none"]);
	assert!(second.status.success());
	let stderr2 = String::from_utf8_lossy(&second.stderr);
	assert!(
		stderr2.contains("0 asset(s), 0 scene(s)") && stderr2.contains("2 up-to-date"),
		"expected incremental skip, got: {stderr2}"
	);

	// --force must recompile everything
	let forced = run_cli(&["compile", &proj_str, "--texture-format", "none", "--force"]);
	assert!(forced.status.success());
	let stderr3 = String::from_utf8_lossy(&forced.stderr);
	assert!(
		stderr3.contains("1 asset(s), 1 scene(s)") && stderr3.contains("0 up-to-date"),
		"expected --force rebuild, got: {stderr3}"
	);
}

#[test]
fn cli_pack_and_unpack_tree_read_overlay_and_extract() {
	let tmp = TempDir::new("mochi_cli_pack");
	let proj = tmp.path().join("proj");
	create_minimal_cookable_project(&proj);
	let mut config = ProjectConfig::load(proj.join("mochi.ron")).unwrap();
	config.export.android.keystore = "/home/me/release.jks".to_string();
	config.save_to_file(&proj.join("mochi.ron").to_string_lossy()).unwrap();

	let proj_str = proj.to_string_lossy().into_owned();
	let base_pak = tmp.path().join("base.mpak");
	let base_pak_str = base_pak.to_string_lossy().into_owned();

	// Pack project into base.mpak
	let pack_out = run_cli(&["pack", &proj_str, "-o", &base_pak_str]);
	assert!(
		pack_out.status.success(),
		"pack failed:\nstderr: {}",
		String::from_utf8_lossy(&pack_out.stderr)
	);
	assert!(base_pak.is_file());

	// unpack --tree lists mochi.ron, materials/box.mmaterial, scenes/main.mscene
	let tree_out = run_cli(&["unpack", &base_pak_str, "--tree"]);
	assert!(tree_out.status.success());
	let tree_stdout = String::from_utf8_lossy(&tree_out.stdout);
	assert!(tree_stdout.contains("mochi.ron"), "missing mochi.ron in tree:\n{tree_stdout}");
	assert!(tree_stdout.contains("box.mmaterial"), "missing box.mmaterial in tree:\n{tree_stdout}");
	assert!(tree_stdout.contains("main.mscene"), "missing main.mscene in tree:\n{tree_stdout}");

	// unpack --read gives the settings of the project, without those for its export
	let read_out = run_cli(&["unpack", &base_pak_str, "--read", "mochi.ron"]);
	assert!(read_out.status.success());
	let shipped = ProjectConfig::from_ron_str(&String::from_utf8(read_out.stdout).unwrap()).unwrap();
	assert_eq!(shipped.name, config.name);
	assert_eq!(shipped.scene.start_scene, config.scene.start_scene);
	assert_eq!(shipped.export, Default::default());

	// Create an overlay .mpak overriding mochi.ron and adding patch.txt
	let overlay_pak = tmp.path().join("patch.mpak");
	let mut ov_writer = MPakWriter::default();
	ov_writer.push("mochi.ron".to_string(), b"overridden-config".to_vec());
	ov_writer.push("extra/patch.txt".to_string(), b"hello-overlay".to_vec());
	fs::write(&overlay_pak, ov_writer.save()).unwrap();

	let extract_dir = tmp.path().join("extracted");
	let unpack_out = run_cli(&[
		"unpack",
		&base_pak_str,
		"--overlay",
		&overlay_pak.to_string_lossy(),
		"--out",
		&extract_dir.to_string_lossy(),
	]);
	assert!(
		unpack_out.status.success(),
		"unpack --overlay --out failed:\nstderr: {}",
		String::from_utf8_lossy(&unpack_out.stderr)
	);
	assert_eq!(fs::read(extract_dir.join("mochi.ron")).unwrap(), b"overridden-config");
	assert_eq!(fs::read(extract_dir.join("extra/patch.txt")).unwrap(), b"hello-overlay");
	assert!(extract_dir.join("materials/box.mmaterial").is_file());
	assert!(extract_dir.join("scenes/main.mscene").is_file());
}

/// What only a script names is a part of the game too: another scene, an image, a font.
#[test]
fn cli_pack_ships_what_scripts_load() {
	let tmp = TempDir::new("mochi_cli_pack_scripts");
	let proj = tmp.path().join("proj");
	create_minimal_cookable_project(&proj);
	for dir in ["scripts", "textures", "fonts", "sprites", "maps"] {
		fs::create_dir_all(proj.join(dir)).unwrap();
	}
	fs::copy(proj.join("scenes/main.mscene.ron"), proj.join("scenes/second.mscene.ron")).unwrap();
	fs::write(proj.join("fonts/a.ttf"), b"font").unwrap();
	// A white pixel, 24 bits of color.
	let mut bmp = b"BM\x3a\0\0\0\0\0\0\0\x36\0\0\0\x28\0\0\0\x01\0\0\0\x01\0\0\0\x01\0\x18\0".to_vec();
	bmp.extend([0; 24]);
	bmp.extend([255, 255, 255, 0]);
	fs::write(proj.join("textures/title.bmp"), &bmp).unwrap();
	fs::write(proj.join("textures/unused.bmp"), &bmp).unwrap();
	fs::write(proj.join("textures/hero.bmp"), &bmp).unwrap();
	fs::write(
		proj.join("sprites/hero.msprite.ron"),
		r#"(texture: "textures/hero.bmp", grid: (cell: (1, 1)), clips: [(name: "idle", frames: [0])])"#,
	)
	.unwrap();
	fs::write(proj.join("maps/one.mtilemap.ron"), r#"(sheet: "sprites/hero.msprite.ron", rows: ["0 ."])"#).unwrap();
	fs::write(
		proj.join("scripts/game.qw"),
		r#"use mochi::*;

pub struct Game { x: i32; }

![C, export]
pub fun mochi_script(slot: &uniq Slot) { slot.fill(Game { x: 0 }); }

impl Game: Script {
	fun update(&uniq self, me: Entity, dt: f32) {
		hud_image("textures/title.bmp", 0.0, 0.0, 8.0, 8.0, Color::WHITE);
		if self.x > 1 { me.play_sprite("maps/one.mtilemap.ron"); }
		if self.x > 0 { load_scene("scenes/second.mscene.ron"); }
	}
}
"#,
	)
	.unwrap();

	let pak = tmp.path().join("game.mpak");
	let out = run_cli(&["pack", &proj.to_string_lossy(), "-o", &pak.to_string_lossy()]);
	assert!(out.status.success(), "pack failed:\n{}", String::from_utf8_lossy(&out.stderr));
	let files = tmp.path().join("files");
	assert!(run_cli(&["unpack", &pak.to_string_lossy(), "-o", &files.to_string_lossy()]).status.success());
	for file in ["scenes/main.mscene", "scenes/second.mscene", "textures/title.bmp.mtexture", "fonts/a.ttf", "maps/one.mtilemap", "sprites/hero.msprite", "textures/hero.bmp.mtexture"] {
		assert!(files.join(file).is_file(), "`{file}` is not in the package");
	}
	assert!(!files.join("textures/unused.bmp.mtexture").exists());
}

#[test]
fn cli_rejects_invalid_extensions_and_missing_archives() {
	let tmp = TempDir::new("mochi_cli_errors");
	let proj = tmp.path().join("proj");
	create_minimal_cookable_project(&proj);
	let proj_str = proj.to_string_lossy().into_owned();

	// pack with wrong output extension
	let bad_pack = run_cli(&["pack", &proj_str, "-o", &tmp.path().join("bad.zip").to_string_lossy()]);
	assert!(!bad_pack.status.success());
	assert!(String::from_utf8_lossy(&bad_pack.stderr).contains(".mpak"));

	// run with missing archive
	let bad_run = run_cli(&["run", &tmp.path().join("missing.mpak").to_string_lossy()]);
	assert!(!bad_run.status.success());
	assert!(String::from_utf8_lossy(&bad_run.stderr).contains("not found"));

	// export --target android with wrong output extension
	let bad_export = run_cli(&[
		"export",
		&proj_str,
		"--target",
		"android",
		"-o",
		&tmp.path().join("wrong.zip").to_string_lossy(),
	]);
	assert!(!bad_export.status.success());
	assert!(String::from_utf8_lossy(&bad_export.stderr).contains(".apk"));
}

#[test]
fn cli_mv_moves_files_and_updates_references() {
	let tmp = TempDir::new("mochi_cli_mv");
	create_minimal_cookable_project(tmp.path());
	fs::write(tmp.path().join("materials/box.mmaterial.ron.meta.ron"), "()").unwrap();
	let proj = tmp.path().to_string_lossy().into_owned();

	let out = run_cli(&["mv", "materials/box.mmaterial.ron", "materials/crate.mmaterial.ron", "-p", &proj]);
	assert!(out.status.success(), "mv failed:\nstderr: {}", String::from_utf8_lossy(&out.stderr));
	assert!(String::from_utf8_lossy(&out.stdout).contains("scenes/main.mscene.ron"));
	assert!(tmp.path().join("materials/crate.mmaterial.ron").is_file());
	assert!(tmp.path().join("materials/crate.mmaterial.ron.meta.ron").is_file(), "the sidecar moves along");
	let scene = fs::read_to_string(tmp.path().join("scenes/main.mscene.ron")).unwrap();
	assert!(scene.contains("\"materials/crate.mmaterial.ron\"") && !scene.contains("box.mmaterial"), "{scene}");

	let out = run_cli(&["mv", "materials", "art", "-p", &proj]);
	assert!(out.status.success());
	assert!(fs::read_to_string(tmp.path().join("scenes/main.mscene.ron")).unwrap().contains("\"art/crate.mmaterial.ron\""));
	assert!(run_cli(&["compile", &proj, "--texture-format", "none"]).status.success());

	let missing = run_cli(&["mv", "nope.png", "x.png", "-p", &proj]);
	assert!(!missing.status.success());
}
