// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Instant, SystemTime};

use clap::ValueEnum;
use mochi::project::ProjectConfig;
use mochi_files::asset_path::{AssetKind, cooked_path, navmesh_path_for_scene, split_label};
use mochi_files::document::{Document, DocumentKind};
use mochi_files::import::{self, TextureCompression};
use mochi_nav::gather_scene_geometry;
use owo_colors::OwoColorize;

use crate::exit_panic;
use crate::progress::{Progress, format_elapsed};


#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, ValueEnum)]
pub enum TextureFormatArg {
	#[default]
	Bc7,
	Astc,
	None,
}

impl From<TextureFormatArg> for TextureCompression {
	fn from(arg: TextureFormatArg) -> Self {
		match arg {
			TextureFormatArg::Bc7 => TextureCompression::Bc7,
			TextureFormatArg::Astc => TextureCompression::Astc4x4,
			TextureFormatArg::None => TextureCompression::None,
		}
	}
}


#[derive(Clone, Copy, Debug)]
pub enum ScriptTarget<'a> {
	Host,
	/// Another desktop.
	Desktop { target: &'a str, extension: &'a str },
	Android {
		target: &'a str,
		ld_lld: &'a Path,
		runtime_so: &'a Path,
	},
}

pub struct CompileInfo {
	pub path: PathBuf,
	pub force: bool,
	pub texture_format: TextureFormatArg,
}

pub struct CompileStats {
	pub compiled_assets: usize,
	pub compiled_scenes: usize,
	pub compiled_prefabs: usize,
	pub compiled_anim_graphs: usize,
	pub baked_navmeshes: usize,
	pub copied_scripts: usize,
	pub skipped: usize,
}

impl CompileInfo {
	pub fn doit(self) {
		let proj_path = self
			.path
			.canonicalize()
			.unwrap_or_else(|e| exit_panic!("path could not resolved (`{}`): {e}", self.path.display()));

		let project_dir = ProjectConfig::find_project_root(proj_path.clone())
			.unwrap_or_else(|| exit_panic!("cannot find `mochi.ron` in `{}`", proj_path.display()));

		Self::compile_project_into(&project_dir, &project_dir.join("target"), self.force, self.texture_format.into());
	}


	pub fn compile_project(project_dir: &Path, force: bool) -> CompileStats {
		Self::compile_project_into(project_dir, &project_dir.join("target"), force, TextureCompression::default())
	}

	pub fn compile_project_into(project_dir: &Path, target_dir: &Path, force: bool, compression: TextureCompression) -> CompileStats {
		Self::compile_project_for_target(project_dir, target_dir, force, compression, ScriptTarget::Host)
	}

	/// Exits the process after reporting every failed job.
	pub fn compile_project_for_target(
		project_dir: &Path,
		target_dir: &Path,
		force: bool,
		compression: TextureCompression,
		script_target: ScriptTarget<'_>,
	) -> CompileStats {
		let started = Instant::now();
		fs::create_dir_all(target_dir).unwrap_or_else(|e| exit_panic!("could not create target directory (`{}`): {e}", target_dir.display()));

		let mut sources = Sources::default();
		collect_sources(project_dir, project_dir, &mut sources);
		let script_ext = match script_target {
			ScriptTarget::Android { .. } => "so",
			ScriptTarget::Desktop { extension, .. } => extension,
			ScriptTarget::Host => std::env::consts::DLL_EXTENSION,
		};

		let asset_sources = referenced_assets(project_dir, &sources);
		let script_stamp_path = target_dir.join(format!(".scripts-{script_ext}.stamp"));
		let script_stamp = mochi::script::qw::engine_unit_stamp();
		let scripts_fit_engine = fs::read_to_string(&script_stamp_path).is_ok_and(|s| s == script_stamp);
		let modified = |path: &Path| fs::metadata(path).and_then(|m| m.modified()).ok();
		let qw_changed = mochi_files::qw::changed();
		let mut skipped = 0;
		let mut plan = |kind: JobKind, mut srcs: Vec<PathBuf>| -> Vec<Job> {
			srcs.sort();
			let mut jobs = Vec::new();
			for src in srcs {
				let rel = src.strip_prefix(project_dir).unwrap_or(&src).to_path_buf();
				let rel_str = rel.to_string_lossy().replace('\\', "/");
				let out_rel = match kind {
					JobKind::Script => rel.with_extension(script_ext),
					_ => PathBuf::from(cooked_path(&rel_str)),
				};
				let out_path = target_dir.join(&out_rel);
				let up_to_date = match kind {
					JobKind::Asset => import::is_cooked_current(project_dir, target_dir, &rel_str, compression),
					JobKind::Scene => is_up_to_date(&src, &out_path) && cooked_document_is_current(&out_path, DocumentKind::Scene),
					JobKind::Prefab => is_up_to_date(&src, &out_path) && cooked_document_is_current(&out_path, DocumentKind::Prefab),
					JobKind::AnimGraph => is_up_to_date(&src, &out_path),
					JobKind::Script => {
						scripts_fit_engine
							&& qw_changed.is_none_or(|t| modified(&out_path).is_some_and(|out| t <= out))
							&& is_up_to_date(&src, &out_path)
							&& match script_target {
								ScriptTarget::Android { runtime_so, .. } => is_up_to_date(runtime_so, &out_path),
								ScriptTarget::Host | ScriptTarget::Desktop { .. } => true,
							}
					}
				};
				if !force && up_to_date {
					skipped += 1;
				} else {
					jobs.push(Job {
						kind,
						src,
						rel,
						out_rel,
						out_path,
						target_dir: target_dir.to_path_buf(),
					});
				}
			}
			jobs
		};
		let scene_sources = sources.mscenes.clone();
		let assets = plan(JobKind::Asset, asset_sources);
		let rest: Vec<Job> = [
			plan(JobKind::Scene, sources.mscenes),
			plan(JobKind::Prefab, sources.mprefabs),
			plan(JobKind::AnimGraph, sources.manimgraphs),
			plan(JobKind::Script, sources.scripts),
		]
		.into_iter()
		.flatten()
		.collect();

		let progress = Progress::new(assets.len() + rest.len());
		let mut stats = CompileStats {
			compiled_assets: 0,
			compiled_scenes: 0,
			compiled_prefabs: 0,
			compiled_anim_graphs: 0,
			baked_navmeshes: 0,
			copied_scripts: 0,
			skipped,
		};

		// Assets dominate (image decoding, BC7/ASTC encoding) and are independent of each other.
		let next = AtomicUsize::new(0);
		let compiled_assets = AtomicUsize::new(0);
		let workers = std::thread::available_parallelism()
			.map_or(4, |n| n.get())
			.clamp(1, MAX_ASSET_WORKERS)
			.min(assets.len().max(1));
		std::thread::scope(|scope| {
			for _ in 0..workers {
				scope.spawn(|| {
					while let Some(job) = assets.get(next.fetch_add(1, Ordering::Relaxed)) {
						if run_job(job, project_dir, compression, script_target, &progress) {
							compiled_assets.fetch_add(1, Ordering::Relaxed);
						}
					}
				});
			}
		});
		stats.compiled_assets = compiled_assets.into_inner();

		// Scripts may link against the runtime and scenes are cheap: keep them sequential.
		for job in &rest {
			if run_job(job, project_dir, compression, script_target, &progress) {
				match job.kind {
					JobKind::Asset => stats.compiled_assets += 1,
					JobKind::Scene => stats.compiled_scenes += 1,
					JobKind::Prefab => stats.compiled_prefabs += 1,
					JobKind::AnimGraph => stats.compiled_anim_graphs += 1,
					JobKind::Script => stats.copied_scripts += 1,
				}
			}
		}
		stats.baked_navmeshes = bake_navmeshes(project_dir, target_dir, &scene_sources, force, &progress);
		progress.clear_bar();

		let errors = progress.errors();
		if errors > 0 {
			let name = project_dir
				.file_name()
				.map_or_else(|| project_dir.display().to_string(), |n| n.to_string_lossy().into_owned());
			exit_panic!(
				"could not compile `{name}` due to {errors} previous error{}",
				if errors == 1 { "" } else { "s" }
			);
		}

		if let Err(e) = fs::write(&script_stamp_path, &script_stamp) {
			eprintln!(
				"{:>12} could not write `{}`: {e}; scripts will be rebuilt next time",
				"Warning".yellow().bold(),
				script_stamp_path.display()
			);
		}

		eprintln!(
			"{:>12} `{}` in {}: {} asset(s), {} scene(s), {} prefab(s), {} anim graph(s), {} navmesh(es), {} script(s) ({} up-to-date)",
			"Finished".green().bold(),
			target_display(project_dir, target_dir),
			format_elapsed(started.elapsed()),
			stats.compiled_assets,
			stats.compiled_scenes,
			stats.compiled_prefabs,
			stats.compiled_anim_graphs,
			stats.baked_navmeshes,
			stats.copied_scripts,
			stats.skipped
		);
		stats
	}
}


const MAX_ASSET_WORKERS: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum JobKind {
	Asset,
	Scene,
	Prefab,
	AnimGraph,
	Script,
}

struct Job {
	kind: JobKind,
	src: PathBuf,
	rel: PathBuf,
	out_rel: PathBuf,
	out_path: PathBuf,
	target_dir: PathBuf,
}

#[derive(Default)]
struct Sources {
	/// Materials, shaders, sprite sheets and tilemaps, cooked whether or not something refers to them.
	assets: Vec<PathBuf>,
	mscenes: Vec<PathBuf>,
	mprefabs: Vec<PathBuf>,
	manimgraphs: Vec<PathBuf>,
	scripts: Vec<PathBuf>,
}

/// Returns whether the job succeeded; failures are reported through `progress`
fn run_job(job: &Job, project_dir: &Path, compression: TextureCompression, script_target: ScriptTarget<'_>, progress: &Progress) -> bool {
	let name = job.out_rel.display().to_string();
	progress.start(&name);
	let rel = job.rel.display();
	let result: Result<(), String> = match job.kind {
		JobKind::Asset => import::cook(project_dir, &rel.to_string().replace('\\', "/"), compression)
			.map_err(|e| format!("failed to compile asset `{rel}`: {e}"))
			.and_then(|files| files.iter().try_for_each(|f| write_output(&job.target_dir.join(&f.path), &f.bytes))),
		JobKind::Scene => cook_document(project_dir, &job.src, DocumentKind::Scene)
			.map_err(|e| format!("failed to compile scene `{rel}`: {e}"))
			.and_then(|bytes| write_output(&job.out_path, &bytes)),
		JobKind::Prefab => cook_document(project_dir, &job.src, DocumentKind::Prefab)
			.map_err(|e| format!("failed to compile prefab `{rel}`: {e}"))
			.and_then(|bytes| write_output(&job.out_path, &bytes)),
		JobKind::AnimGraph => fs::read_to_string(&job.src)
			.map_err(|e| format!("could not read `{rel}`: {e}"))
			.and_then(|src| {
				mochi_files::manimgraph::AnimGraphDesc::from_ron_str(&src).map_err(|e| format!("failed to compile animation graph `{rel}`: {e}"))
			})
			.and_then(|graph| write_output(&job.out_path, &graph.to_bytes())),
		JobKind::Script => compile_script(job, script_target),
	};
	match result {
		Ok(()) => {
			progress.finish(&name);
			true
		}
		Err(e) => {
			progress.fail(&name, e);
			false
		}
	}
}

/// Reads a scene or prefab document, checks it against the engine's components and the project's files, and returns
/// the cooked bytes.
fn cook_document(project_dir: &Path, src: &Path, kind: DocumentKind) -> Result<Vec<u8>, String> {
	let text = fs::read_to_string(src).map_err(|e| format!("could not read: {e}"))?;
	let doc = Document::from_text(&text).map_err(|e| e.to_string())?;
	let registry = mochi::asset::engine_components();
	let mut problems = mochi::asset::check_document(&registry, &doc, kind, |p| is_project_file(project_dir, p));
	problems.extend(mochi::asset::check_instances(&doc, |p| {
		let text = fs::read_to_string(project_dir.join(p)).ok()?;
		Document::from_text(&text).ok()
	}));
	if !problems.is_empty() {
		return Err(problems.join("\n"));
	}
	Ok(doc.to_bytes(kind))
}

/// Whether `rel` names a file inside the project (no absolute paths or `..` escapes).
fn is_project_file(project_dir: &Path, rel: &str) -> bool {
	let path = Path::new(rel);
	path.is_relative()
		&& path.components().all(|c| matches!(c, std::path::Component::Normal(_)))
		&& project_dir.join(path).is_file()
}

/// Bakes `<scene>.mnav` for every cooked scene with navigation settings whose navmesh is missing or older than the
/// scene or any asset it uses. Returns how many were baked.
fn bake_navmeshes(project_dir: &Path, target_dir: &Path, scenes: &[PathBuf], force: bool, progress: &Progress) -> usize {
	let mut baked = 0;
	let mut scenes = scenes.to_vec();
	scenes.sort();
	for src in scenes {
		let rel = PathBuf::from(cooked_path(&src.strip_prefix(project_dir).unwrap_or(&src).to_string_lossy().replace('\\', "/")));
		let cooked = target_dir.join(&rel);
		let Ok(bytes) = fs::read(&cooked) else {
			continue;
		};
		let Ok(data) = Document::from_bytes(DocumentKind::Scene, &bytes) else {
			continue;
		};
		let data = &data;
		let Some(mut settings) = mochi_nav::scene_nav_settings(data) else {
			continue;
		};
		settings.runtime_rebuild |= mochi_nav::scene_has_obstacles(data);
		let out_rel = navmesh_path_for_scene(&rel.to_string_lossy().replace('\\', "/"));
		let out_path = target_dir.join(&out_rel);
		let models: Vec<String> = data
			.flatten()
			.iter()
			.filter_map(|(_, e)| Some(cooked_path(mochi::asset::read_component::<mochi::rendering::Model>(e)?.mesh.path()?)))
			.collect();
		let inputs_older = is_up_to_date(&cooked, &out_path) && models.iter().all(|a| is_up_to_date(&target_dir.join(a), &out_path));
		if !force && inputs_older {
			continue;
		}

		progress.extend(1);
		progress.start_as("Baking", &out_rel);
		let geometry = gather_scene_geometry(data, settings.source, |p| fs::read(target_dir.join(p)).ok());
		let links = mochi_nav::gather_scene_links(data);
		let result = mochi_nav::bake_with_links(&geometry, &settings, &links)
			.map_err(|e| match e {
				mochi_nav::NavError::NoGeometry => {
					format!("scene `{}` has navigation enabled but no static walkable geometry", rel.display())
				}
				e => format!("failed to bake navmesh for `{}`: {e}", rel.display()),
			})
			.and_then(|nav| write_output(&out_path, &nav.to_bytes()));
		match result {
			Ok(()) => {
				progress.finish(&out_rel);
				baked += 1;
			}
			Err(e) => progress.fail(&out_rel, e),
		}
	}
	baked
}

fn compile_script(job: &Job, script_target: ScriptTarget<'_>) -> Result<(), String> {
	if let Some(parent) = job.out_path.parent() {
		fs::create_dir_all(parent).map_err(|e| format!("could not create directory `{}`: {e}", parent.display()))?;
	}
	let rel = job.rel.display();
	match script_target {
		ScriptTarget::Host => {
			mochi::script::qw::compile_qw_script(&job.src, &job.out_path).map_err(|e| format!("failed to compile script `{rel}`: {e}"))
		}
		ScriptTarget::Desktop { target, .. } => mochi::script::qw::compile_qw_script_for_target(&job.src, &job.out_path, Some(target))
			.map_err(|e| format!("failed to compile script `{rel}` for {target}: {e}")),
		ScriptTarget::Android {
			target,
			ld_lld,
			runtime_so,
		} => {
			let soname = mochi::script::ScriptSystem::android_script_lib_name(&job.rel.to_string_lossy());
			mochi::script::qw::compile_qw_script_for_android(&job.src, &job.out_path, target, ld_lld, runtime_so, &soname)
				.map_err(|e| format!("failed to compile Android script `{rel}`: {e}"))
		}
	}
}

fn target_display(project_dir: &Path, target_dir: &Path) -> String {
	target_dir.strip_prefix(project_dir).unwrap_or(target_dir).display().to_string()
}


fn collect_sources(project_dir: &Path, dir: &Path, out: &mut Sources) {
	let entries = match fs::read_dir(dir) {
		Ok(e) => e,
		Err(err) => exit_panic!("could not read directory `{}`: {err}", dir.display()),
	};

	for entry in entries.flatten() {
		let path = entry.path();
		let file_name = entry.file_name();
		let name = file_name.to_string_lossy();

		if path.is_dir() {
			// target/ ve gizli dizinleri (.git vb.) atla
			if (dir == project_dir && name == "target") || name.starts_with('.') {
				continue;
			}
			collect_sources(project_dir, &path, out);
		} else {
			let rel = path.strip_prefix(project_dir).unwrap_or(&path).to_string_lossy();
			match AssetKind::of(&rel) {
				// A shader without an entry point is a module of others.
				Some(AssetKind::Shader) if name.ends_with(".qw") && !import::has_entry_point(&path) => {}
				Some(AssetKind::Material | AssetKind::Shader | AssetKind::PostEffect | AssetKind::SpriteSheet | AssetKind::Tilemap | AssetKind::Timeline) => {
					out.assets.push(path)
				},
				Some(AssetKind::Scene) => out.mscenes.push(path),
				Some(AssetKind::Prefab) => out.mprefabs.push(path),
				Some(AssetKind::AnimGraph) => out.manimgraphs.push(path),
				Some(AssetKind::Script) => out.scripts.push(path),
				_ => {}
			}
		}
	}
}

/// The project files the asset pipeline cooks: materials and shaders, the files that scenes, prefabs and the text of
/// scripts name, and what those need in turn.
fn referenced_assets(project_dir: &Path, sources: &Sources) -> Vec<PathBuf> {
	let rel = |p: &Path| p.strip_prefix(project_dir).unwrap_or(p).to_string_lossy().replace('\\', "/");
	let registry = mochi::asset::engine_components();
	let mut pending: Vec<String> = sources.assets.iter().map(|p| rel(p)).collect();
	for doc_path in sources.mscenes.iter().chain(&sources.mprefabs) {
		let Some(doc) = fs::read_to_string(doc_path).ok().and_then(|t| Document::from_text(&t).ok()) else {
			continue;
		};
		pending.extend(mochi::asset::document_files(&registry, &doc).into_iter().map(|(path, _)| split_label(&path).0.to_string()));
	}
	// What is no file of the project falls out below.
	pending.extend(script_strings(&sources.scripts));
	let mut seen = std::collections::BTreeSet::new();
	while let Some(source) = pending.pop() {
		if import::is_cookable(&source) && project_dir.join(&source).is_file() && seen.insert(source.clone()) {
			pending.extend(import::dependencies(project_dir, &source));
		}
	}
	seen.into_iter().map(|s| project_dir.join(s)).collect()
}

/// The strings in the scripts of a project, among them the paths of the files they load.
pub(crate) fn project_script_strings(project_dir: &Path) -> Vec<String> {
	let mut sources = Sources::default();
	collect_sources(project_dir, project_dir, &mut sources);
	script_strings(&sources.scripts)
}

fn script_strings(scripts: &[PathBuf]) -> Vec<String> {
	let text = scripts.iter().map(|s| fs::read_to_string(s).unwrap_or_default());
	// Between two quotes is a string.
	text.flat_map(|t| t.lines().flat_map(|l| l.split('"').skip(1).step_by(2)).map(str::to_string).collect::<Vec<_>>())
		.collect()
}

fn is_up_to_date(src: &Path, out: &Path) -> bool {
	let Ok(src_meta) = fs::metadata(src) else { return false };
	let Ok(out_meta) = fs::metadata(out) else { return false };
	let Ok(src_mtime) = src_meta.modified() else { return false };
	let Ok(out_mtime) = out_meta.modified() else { return false };
	out_mtime >= src_mtime && out_mtime <= SystemTime::now()
}

fn cooked_document_is_current(out: &Path, kind: DocumentKind) -> bool {
	use std::io::Read;
	let mut header = [0u8; 34];
	fs::File::open(out).and_then(|mut f| f.read_exact(&mut header)).is_ok() && mochi_files::document::is_current_format(kind, &header)
}

fn write_output(out_path: &Path, bytes: &[u8]) -> Result<(), String> {
	if let Some(parent) = out_path.parent() {
		fs::create_dir_all(parent).map_err(|e| format!("could not create directory `{}`: {e}", parent.display()))?;
	}
	fs::write(out_path, bytes).map_err(|e| format!("could not write `{}`: {e}", out_path.display()))
}
