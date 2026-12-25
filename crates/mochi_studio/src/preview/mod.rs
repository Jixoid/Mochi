// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın
//! Pictures in the editor: images, and materials, models and prefabs that a second engine draws on its own thread.


mod worker;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};

use nimbus::core::{ObjectID, TaskQueue, UiTree, Window};
use nimbus::render2d::DynamicTexture;
use nimbus::rhi::{Allocator, Device, SamplerFilter, Uploader};

pub use nimbus::ext::inspector::{Film, ImageMark as Mark, ImagePointer as Pointer, ImageView, PointerPhase as Phase};


/// What a preview shows. Paths are those of the project.
#[derive(Clone, Debug, PartialEq)]
pub enum Subject {
	/// A material on a shape.
	Material { path: String, shape: Shape },
	/// A model with its clips, played by an animation graph if it has one.
	Model { path: String, graph: Option<String> },
	/// A prefab or scene.
	Document { path: String },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Shape {
	#[default]
	Sphere,
	Cube,
	Cylinder,
	Plane,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Light {
	#[default]
	Studio,
	Daylight,
}

/// How a model moves.
#[derive(Clone, Debug, PartialEq)]
pub struct Motion {
	/// The first clip if it is empty.
	pub clip: String,
	pub playing: bool,
	pub speed: f32,
	pub looping: bool,
	pub bones: bool,
	/// The time of the shaders goes on without a clip too.
	pub shaders: bool,
}

impl Default for Motion {
	fn default() -> Self {
		Self { clip: String::new(), playing: true, speed: 1.0, looping: true, bones: false, shaders: false }
	}
}

/// What the drawn thing is, for the panel around it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Info {
	pub error: Option<String>,
	/// Names and seconds.
	pub clips: Vec<(String, f32)>,
	pub clip: usize,
	pub time: f32,
	pub bones: Vec<String>,
	/// When the bones move in the clip: names and seconds.
	pub keys: Arc<Vec<(String, Vec<f32>)>>,
	pub triangles: usize,
	pub materials: usize,
	pub size: [f32; 3],
	/// The state of each layer of the animation graph.
	pub states: Vec<String>,
}

pub(crate) enum Request {
	Show { subject: Subject, project: PathBuf },
	Light(Light),
	/// Degrees, and how many times closer than what shows all of it.
	Look { yaw: f32, pitch: f32, zoom: f32 },
	Size(u32, u32),
	Motion(Motion),
	Seek(f32),
	Param(String, f32),
	Close,
}

struct Frame {
	width: u32,
	height: u32,
	pixels: Vec<u8>,
	sharp: bool,
	info: Option<Info>,
}

type Frames = Arc<Mutex<HashMap<ObjectID, Frame>>>;
type Watcher = Box<dyn FnMut(&mut UiTree, &Info) + Send>;

type Requests = Sender<(ObjectID, Request)>;

/// Shows pictures in [`ImageView`]s, named by their nodes. Cloned handles are the same.
#[derive(Clone)]
pub struct Previews {
	tasks: TaskQueue,
	frames: Frames,
	/// The nodes with a 3D subject, and the size it was last asked for.
	live: Arc<Mutex<HashMap<ObjectID, (u32, u32)>>>,
	watchers: Arc<Mutex<HashMap<ObjectID, Watcher>>>,
	worker: Arc<Mutex<Option<Requests>>>,
}

impl Previews {
	pub fn new(tasks: TaskQueue) -> Self {
		Self { tasks, frames: Frames::default(), live: Arc::default(), watchers: Arc::default(), worker: Arc::default() }
	}

	/// Draws `subject` in the view `node` from now on. Shown again, it is loaded again, for its files may have changed.
	pub fn show(&self, node: ObjectID, subject: Subject, project: &Path) {
		self.live.lock().unwrap().entry(node).or_default();
		self.send(node, Request::Show { subject, project: project.to_path_buf() });
	}

	pub fn set_light(&self, node: ObjectID, light: Light) {
		self.send(node, Request::Light(light));
	}

	/// For [`ImageView::orbiting`].
	pub fn turner(&self) -> impl Fn(ObjectID, f32, f32, f32) + Send + 'static {
		let own = self.clone();
		move |node, yaw, pitch, zoom| own.look(node, yaw, pitch, zoom)
	}

	fn look(&self, node: ObjectID, yaw: f32, pitch: f32, zoom: f32) {
		self.send(node, Request::Look { yaw, pitch, zoom });
	}

	pub fn set_motion(&self, node: ObjectID, motion: Motion) {
		self.send(node, Request::Motion(motion));
	}

	pub fn seek(&self, node: ObjectID, time: f32) {
		self.send(node, Request::Seek(time));
	}

	/// Sets a parameter of the animation graph; a trigger fires with any value.
	pub fn set_param(&self, node: ObjectID, name: &str, value: f32) {
		self.send(node, Request::Param(name.to_string(), value));
	}

	/// Calls `watcher` with what is known about the subject, after each frame.
	pub fn watch(&self, node: ObjectID, watcher: impl FnMut(&mut UiTree, &Info) + Send + 'static) {
		self.watchers.lock().unwrap().insert(node, Box::new(watcher));
	}

	/// Shows RGBA8 pixels; `sharp` keeps their edges when they are drawn larger.
	pub fn show_pixels(&self, node: ObjectID, width: u32, height: u32, pixels: Vec<u8>, sharp: bool) {
		self.frames.lock().unwrap().insert(node, Frame { width, height, pixels, sharp, info: None });
		self.redraw();
	}

	/// Reads an image on another thread and shows it.
	pub fn show_image(&self, node: ObjectID, path: PathBuf, sharp: bool) {
		let previews = self.clone();
		std::thread::spawn(move || {
			let Ok(image) = image::open(&path) else { return };
			let image = if image.width().max(image.height()) > 2048 { image.thumbnail(2048, 2048) } else { image };
			let image = image.into_rgba8();
			let (width, height) = image.dimensions();
			previews.show_pixels(node, width, height, image.into_raw(), sharp || width.max(height) <= 256);
		});
	}

	fn redraw(&self) {
		self.tasks.push_tree(|tree| tree.needs_redraw = true);
	}

	fn send(&self, node: ObjectID, request: Request) {
		let mut worker = self.worker.lock().unwrap();
		let sender = worker.get_or_insert_with(|| {
			let (sender, requests) = mpsc::channel();
			let (frames, tasks) = (Arc::clone(&self.frames), self.tasks.clone());
			let started = std::thread::Builder::new()
				.name("mochi-studio-preview".to_string())
				.spawn(move || worker::run(&requests, &frames, &tasks));
			if let Err(e) = started {
				mochi::except::mochi_error!("The preview thread did not start: {e}");
			}
			sender
		});
		let _ = sender.send((node, request));
	}
}

/// The GPU side of the pictures. It lives on the UI thread and is dropped before the UI's device.
#[derive(Default)]
pub(crate) struct Images(HashMap<ObjectID, DynamicTexture>);

impl Images {
	/// Uploads new frames, and forgets the views that are gone.
	pub(crate) fn poll(&mut self, previews: &Previews, device: &dyn Device, allocator: &dyn Allocator, uploader: &dyn Uploader, window: &mut Window) {
		let scale = window.scale_factor();
		let tree = window.tree_mut();
		let shown = |tree: &UiTree, node| tree.get_widget::<ImageView>(node).is_some();
		self.0.retain(|&node, _| shown(tree, node));

		let frames: Vec<_> = previews.frames.lock().unwrap().drain().collect();
		for (node, frame) in frames.into_iter().filter(|(node, _)| shown(tree, *node)).collect::<Vec<_>>() {
			let size = [frame.width as f32, frame.height as f32];
			if self.0.get(&node).is_none_or(|t| (t.width(), t.height()) != (frame.width, frame.height)) {
				if let Some(view) = tree.get_widget_mut::<ImageView>(node) {
					view.texture = None;
				}
				self.0.remove(&node);
				let filter = if frame.sharp { SamplerFilter::Nearest } else { SamplerFilter::Linear };
				match DynamicTexture::new(device, allocator, uploader, frame.width, frame.height, filter) {
					Ok(texture) => self.0.insert(node, texture),
					Err(_) => continue,
				};
			}
			let Some(texture) = self.0.get_mut(&node) else { continue };
			if !texture.set_rgba_bytes(&frame.pixels) {
				continue;
			}
			if texture.update_gpu(uploader).is_ok()
				&& let Some(view) = tree.get_widget_mut::<ImageView>(node)
			{
				view.texture = Some((texture.texture_id(), size));
			}
			if let Some(info) = &frame.info {
				// Taken out: a watcher may show something else.
				let watcher = previews.watchers.lock().unwrap().remove(&node);
				if let Some(mut watcher) = watcher {
					watcher(tree, info);
					previews.watchers.lock().unwrap().entry(node).or_insert(watcher);
				}
			}
			tree.needs_redraw = true;
		}

		let mut requests = Vec::new();
		previews.live.lock().unwrap().retain(|&node, size| {
			if !shown(tree, node) {
				requests.push((node, Request::Close));
				return false;
			}
			let bounds = tree.bounds(node);
			let now = ((bounds.width() * scale) as u32, (bounds.height() * scale) as u32);
			if now != *size && now.0 >= 2 && now.1 >= 2 {
				*size = now;
				requests.push((node, Request::Size(now.0, now.1)));
			}
			true
		});
		previews.watchers.lock().unwrap().retain(|&node, _| shown(tree, node));
		for (node, request) in requests {
			previews.send(node, request);
		}
	}
}
