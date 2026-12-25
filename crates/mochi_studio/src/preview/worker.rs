// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use mochi::animation::{AnimationPlayer, Animator, AnimatorState, Skeleton};
use mochi::core::{Engine, ImageTarget};
use mochi::ecs::{Environment, LocalTransform, Scene, WorldTransform};
use mochi::math::{Mat4x4, Quat, Rad, Transform, Vec2, Vec3, Vec4};
use mochi::rendering::{Camera, DirectionalLight, ExposureSettings, MeshRenderer, MeshSource, Model, SkyMode, SkySettings};
use mochi_files::document::Document;
use nimbus::core::{ObjectID, TaskQueue};

use crate::viewport_renderer::MochiGpuContext;
use crate::viewport_renderer::assets::ProjectAssets;
use crate::viewport_renderer::picking::{apply, local_bounds};
use super::{Frame, Frames, Info, Light, Motion, Request, Shape, Subject};


const FOV_DEG: f32 = 32.0;
/// Textures and pipelines may still arrive after the first frame, and what is smoothed over time settles.
const SETTLE_FRAMES: u32 = 4;

struct Stage {
	subject: Subject,
	project: PathBuf,
	scene: Scene,
	loaded: bool,
	light: Light,
	look: (f32, f32, f32),
	size: (u32, u32),
	target: Option<((u32, u32), ImageTarget)>,
	motion: Motion,
	/// Of the clip, in seconds.
	time: f32,
	/// What the shaders are given; it only goes on while the subject plays.
	shader_time: f32,
	info: Info,
	center: Vec3<f32>,
	radius: f32,
	/// Frames to draw although nothing moves.
	left: u32,
}

impl Stage {
	fn new() -> Self {
		Self {
			subject: Subject::Document { path: String::new() },
			project: PathBuf::new(),
			scene: Scene::new(),
			loaded: false,
			light: Light::default(),
			look: (30.0, 18.0, 1.0),
			size: (0, 0),
			target: None,
			motion: Motion::default(),
			time: 0.0,
			shader_time: 0.0,
			info: Info::default(),
			center: Vec3::ZERO,
			radius: 1.0,
			left: 0,
		}
	}

	fn moves(&self) -> bool {
		let animated = !self.info.clips.is_empty() || !self.info.states.is_empty();
		self.size.0 > 0 && (self.motion.shaders || self.motion.playing && animated)
	}
}

pub(super) fn run(requests: &Receiver<(ObjectID, Request)>, frames: &Frames, tasks: &TaskQueue) {
	let mut gpu: Option<MochiGpuContext> = None;
	let mut assets: Option<ProjectAssets> = None;
	let mut stages: HashMap<ObjectID, Stage> = HashMap::new();
	let mut last = Instant::now();

	loop {
		let busy = stages.values().any(|s| s.size.0 > 0 && (s.left > 0 || s.moves()));
		let first = if busy {
			requests.recv_timeout(Duration::from_millis(16))
		} else {
			requests.recv().map_err(|_| RecvTimeoutError::Disconnected)
		};
		match first {
			Ok(request) => {
				for (node, request) in std::iter::once(request).chain(requests.try_iter()) {
					take(&mut stages, node, request);
				}
			}
			Err(RecvTimeoutError::Timeout) => {}
			Err(RecvTimeoutError::Disconnected) => break,
		}
		let now = Instant::now();
		let dt = (now - last).as_secs_f32().min(0.1);
		last = now;

		for (&node, stage) in &mut stages {
			if stage.size.0 == 0 || !(stage.left > 0 || stage.moves()) || frames.lock().unwrap().contains_key(&node) {
				continue;
			}
			if gpu.is_none() {
				match MochiGpuContext::new(Some(&stage.project)) {
					Ok(context) => gpu = Some(context),
					Err(e) => {
						mochi::except::mochi_error!("Previews are off, for their engine did not start: {e}");
						return;
					}
				}
			}
			let engine = &mut gpu.as_mut().unwrap().engine;
			if assets.as_ref().is_some_and(|a| a.root() != stage.project) {
				engine.device.wait_idle();
				let mut old = assets.take().unwrap();
				old.manager.release_all(engine.device.as_ref(), &mut engine.rendering);
			}
			let assets = assets.get_or_insert_with(|| ProjectAssets::new(&stage.project));
			std::mem::swap(&mut engine.scene, &mut stage.scene);
			if !stage.loaded {
				stage.loaded = true;
				stage.info = Info::default();
				if let Err(e) = load(engine, assets, stage) {
					stage.info.error = Some(e);
				}
			}
			let pixels = draw(engine, stage, dt);
			std::mem::swap(&mut engine.scene, &mut stage.scene);
			stage.left = stage.left.saturating_sub(1);
			match pixels {
				Ok(pixels) => {
					let info = Some(stage.info.clone());
					let frame = Frame { width: stage.size.0, height: stage.size.1, pixels, sharp: false, info };
					frames.lock().unwrap().insert(node, frame);
					tasks.push_tree(|tree| tree.needs_redraw = true);
				}
				Err(e) => mochi::except::mochi_error!("Preview: {e}"),
			}
		}
	}

	if let Some(gpu) = &mut gpu {
		gpu.engine.device.wait_idle();
		stages.clear();
		if let Some(mut assets) = assets {
			assets.manager.release_all(gpu.engine.device.as_ref(), &mut gpu.engine.rendering);
		}
	}
}

fn take(stages: &mut HashMap<ObjectID, Stage>, node: ObjectID, request: Request) {
	if let Request::Close = request {
		stages.remove(&node);
		return;
	}
	let stage = stages.entry(node).or_insert_with(Stage::new);
	stage.left = SETTLE_FRAMES;
	match request {
		Request::Show { subject, project } => (stage.subject, stage.project, stage.loaded) = (subject, project, false),
		Request::Light(light) => (stage.light, stage.loaded) = (light, false),
		Request::Look { yaw, pitch, zoom } => stage.look = (yaw, pitch, zoom),
		Request::Size(width, height) => stage.size = (width, height),
		Request::Motion(motion) => {
			if motion.clip != stage.motion.clip {
				stage.time = 0.0;
			}
			stage.motion = motion;
		}
		Request::Seek(time) => stage.time = time,
		Request::Param(name, value) => {
			for (_, state) in stage.scene.world_mut().query_mut::<&mut AnimatorState>() {
				let _ = state.set_float(&name, value)
					|| state.set_int(&name, value as i32)
					|| state.set_bool(&name, value != 0.0)
					|| state.set_trigger(&name);
			}
		}
		Request::Close => {}
	}
}

/// Fills the empty scene of the engine with the subject, a light and a camera.
fn load(engine: &mut Engine, assets: &mut ProjectAssets, stage: &mut Stage) -> Result<(), String> {
	engine.device.wait_idle();
	engine.scene = Scene::new();
	assets.sync_surface_shader();

	let studio = stage.light == Light::Studio;
	let sky = SkySettings {
		mode: SkyMode::Procedural,
		// A dim sky behind the subject, that still lights it and is seen in metals.
		sky_intensity: if studio { 0.25 } else { 1.0 },
		ibl_intensity: if studio { 3.0 } else { 1.0 },
		..Default::default()
	};
	engine.scene.spawn((Environment, sky, ExposureSettings::default(), mochi::rendering::AmbientLight::default()));
	let mut light = |x: f32, y: f32, z: f32, color: [f32; 3], intensity: f32, cast_shadows: bool| {
		let [r, g, b] = color;
		let direction = Vec3::new(x, y, z).normalize();
		engine.scene.spawn((LocalTransform::default(), DirectionalLight { color: Vec3::new(r, g, b), intensity, direction, cast_shadows }));
	};
	light(-0.5, -0.9, -0.7, [1.0, 0.97, 0.92], if studio { 1.6 } else { 2.5 }, true);
	if studio {
		light(0.9, -0.2, -0.3, [0.6, 0.75, 1.0], 0.5, false);
		light(0.2, 0.4, 1.0, [1.0, 0.85, 0.7], 0.7, false);
	}
	engine.scene.spawn((LocalTransform::default(), Camera::default()));

	let mut failed = None;
	match &stage.subject {
		Subject::Material { path, shape } => {
			let mesh = match shape {
				Shape::Sphere => MeshSource::Sphere { radius: 0.5, segments: 64, rings: 32 },
				Shape::Cube => MeshSource::Box { size: Vec3::ONE },
				Shape::Cylinder => MeshSource::Cylinder { radius: 0.5, height: 1.0, segments: 48 },
				Shape::Plane => MeshSource::Plane { size: Vec2::new(1.4, 1.4), double_sided: true, segments: 32 },
			};
			assets.cook_source(path);
			engine.scene.spawn((LocalTransform::default(), Model { mesh, materials: vec![path.clone()], ..Default::default() }));
		}
		Subject::Model { path, graph } => {
			assets.cook_source(path);
			let model = Model { mesh: MeshSource::asset(path), ..Default::default() };
			let entity = engine.scene.spawn((LocalTransform::default(), model));
			if let Some(graph) = graph {
				assets.cook_source(graph);
				let _ = engine.scene.world_mut().insert_one(entity, Animator { graph: graph.clone() });
			}
		}
		Subject::Document { path } => {
			let text = std::fs::read_to_string(stage.project.join(path)).map_err(|e| format!("{path}: {e}"))?;
			let doc = Document::from_text(&text).map_err(|e| format!("{path}: {e}"))?;
			assets.cook_document_files(&doc);
			for entity in doc.entities.iter().filter(|e| !["Environment", "Camera"].iter().any(|c| e.has(c))) {
				if let Err(e) = assets.manager.spawn_entity(entity, None, &mut engine.scene) {
					failed = Some(e.to_string());
				}
			}
		}
	}
	assets.release_changed(engine.device.as_ref(), &mut engine.rendering);
	engine.scene.propagate_transforms();
	assets.resolve(engine);
	engine.scene.propagate_transforms();
	measure(engine, stage);
	failed.map_or(Ok(()), Err)
}

/// Finds how large the subject is and what it can play.
fn measure(engine: &Engine, stage: &mut Stage) {
	let world = engine.scene.world();
	let (mut min, mut max) = (Vec3::new(f32::MAX, f32::MAX, f32::MAX), Vec3::new(f32::MIN, f32::MIN, f32::MIN));
	for entry in world.iter() {
		let (Some(pose), Some((a, b))) = (entry.get::<&WorldTransform>(), local_bounds(entry)) else { continue };
		for i in 0..8 {
			let side = |bit: usize, a: f32, b: f32| if i >> bit & 1 == 0 { a } else { b };
			let p = apply(&pose.matrix(), Vec3::new(side(0, a.x, b.x), side(1, a.y, b.y), side(2, a.z, b.z)), 1.0);
			min = Vec3::new(min.x.min(p.x), min.y.min(p.y), min.z.min(p.z));
			max = Vec3::new(max.x.max(p.x), max.y.max(p.y), max.z.max(p.z));
		}
		if let Some(mesh) = entry.get::<&MeshRenderer>() {
			stage.info.triangles += mesh.mesh.index_count() as usize / 3;
			stage.info.materials += 1;
		}
	}
	if min.x > max.x {
		(min, max) = (Vec3::new(-0.5, -0.5, -0.5), Vec3::new(0.5, 0.5, 0.5));
	}
	let size = max - min;
	stage.info.size = [size.x, size.y, size.z];
	stage.center = (min + max) * 0.5;
	stage.radius = (size.length() * 0.5).max(0.01);
	if let Some((_, player)) = world.query::<&AnimationPlayer>().iter().next() {
		stage.info.clips = player.rig.clips.iter().map(|c| (c.name.clone(), c.duration)).collect();
		stage.info.bones = player.rig.nodes.iter().map(|n| n.name.clone()).collect();
	}
	stage.info.states = states(world);
}

fn states(world: &mochi::ecs::World) -> Vec<String> {
	let mut query = world.query::<&AnimatorState>();
	let Some((_, state)) = query.iter().next() else { return Vec::new() };
	(0..state.graph().layer_count()).map(|l| state.current_state(l).unwrap_or_default().to_string()).collect()
}

fn draw(engine: &mut Engine, stage: &mut Stage, dt: f32) -> Result<Vec<u8>, String> {
	if stage.moves() {
		stage.shader_time += dt;
	}
	animate(engine, stage, dt);
	let (yaw, pitch, zoom) = stage.look;
	let angle = |deg: f32| Rad { rad: deg.to_radians() };
	let rotation = Quat::from_axis_angle(Vec3::new(0.0, 1.0, 0.0), angle(yaw)) * Quat::from_axis_angle(Vec3::new(1.0, 0.0, 0.0), angle(-pitch));
	let aspect = (stage.size.0 as f32 / stage.size.1 as f32).min(1.0);
	let distance = stage.radius / (FOV_DEG.to_radians() * 0.5).sin() / aspect / zoom;
	let place = Transform { translation: stage.center + rotation * Vec3::new(0.0, 0.0, distance), rotation, scale: Vec3::ONE };
	let clear_color = Vec4::new(0.045, 0.047, 0.055, 1.0);
	let camera = Camera {
		fov_deg: FOV_DEG,
		near: (distance - stage.radius * 2.0).max(stage.radius * 0.01),
		far: distance + stage.radius * 50.0,
		clear_color,
		..Default::default()
	};
	for (_, (at, view)) in engine.scene.world_mut().query_mut::<(&mut LocalTransform, &mut Camera)>() {
		(at.0, *view) = (place, camera);
	}
	engine.scene.propagate_transforms();
	if stage.motion.bones {
		draw_bones(engine, stage.radius);
	}
	let target = match &mut stage.target {
		Some((size, target)) if *size == stage.size => target,
		slot => &mut slot.insert((stage.size, engine.image_target(stage.size.0, stage.size.1))).1,
	};
	engine.render_image(target, stage.shader_time, dt)
}

fn animate(engine: &mut Engine, stage: &mut Stage, dt: f32) {
	let graph = !stage.info.states.is_empty();
	let motion = &stage.motion;
	let step = if motion.playing { dt * motion.speed } else { 0.0 };
	if !graph && !stage.info.clips.is_empty() {
		let clip = stage.info.clips.iter().position(|(name, _)| *name == motion.clip).unwrap_or(0);
		let length = stage.info.clips[clip].1;
		stage.time += step;
		if stage.time > length {
			stage.time = if motion.looping && length > 0.0 { stage.time % length } else { length };
		}
		if stage.info.clip != clip || stage.info.keys.is_empty() {
			stage.info.keys = Arc::new(keys(engine.scene.world(), clip));
		}
		(stage.info.clip, stage.info.time) = (clip, stage.time);
		for (_, player) in engine.scene.world_mut().query_mut::<&mut AnimationPlayer>() {
			(player.active_clip, player.time, player.playing) = (clip, stage.time, false);
		}
	}
	mochi::animation::update_animations(engine.scene.world_mut(), if graph { step } else { 0.0 });
	if graph {
		stage.info.states = states(engine.scene.world());
	}
}

fn keys(world: &mochi::ecs::World, clip: usize) -> Vec<(String, Vec<f32>)> {
	let mut query = world.query::<&AnimationPlayer>();
	let Some((_, player)) = query.iter().next() else { return Vec::new() };
	let mut bones: BTreeMap<usize, Vec<f32>> = BTreeMap::new();
	for channel in player.rig.clips.get(clip).map(|c| c.channels.as_slice()).unwrap_or_default() {
		bones.entry(channel.node_index).or_default().extend(&channel.timestamps);
	}
	let tidy = |(node, mut times): (usize, Vec<f32>)| {
		times.sort_by(f32::total_cmp);
		times.dedup_by(|a, b| (*a - *b).abs() < 0.001);
		(player.rig.nodes[node].name.clone(), times)
	};
	bones.into_iter().map(tidy).collect()
}

fn draw_bones(engine: &mut Engine, radius: f32) {
	const COLOR: [f32; 4] = [0.35, 0.95, 1.0, 1.0];
	let mut lines = Vec::new();
	let mut joints = Vec::new();
	for (_, (player, state, pose)) in engine.scene.world().query::<(&AnimationPlayer, Option<&AnimatorState>, &WorldTransform)>().with::<&Skeleton>().iter() {
		let mut bones: Vec<Mat4x4<f32>> = Vec::new();
		state.map_or(player.pose(), |s| s.pose()).compute_globals(&player.rig, &mut bones);
		let at = |i: usize| apply(&pose.matrix(), apply(&bones[i], Vec3::ZERO, 1.0), 1.0);
		let skin = player.rig.skins.get(player.skin_index);
		for &joint in skin.map(|s| s.joint_node_indices.as_slice()).unwrap_or_default() {
			joints.push(at(joint));
			if let Some(parent) = player.rig.nodes[joint].parent.filter(|p| skin.is_some_and(|s| s.joint_node_indices.contains(p))) {
				lines.push((at(parent), at(joint)));
			}
		}
	}
	let debug = engine.rendering.debug_draw_mut();
	for (a, b) in lines {
		debug.line(a, b, COLOR);
	}
	for joint in joints {
		debug.wire_sphere(joint, radius * 0.012, COLOR);
	}
}
