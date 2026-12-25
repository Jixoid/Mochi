// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime};

use mochi::asset::AssetManager;
use mochi::core::{Engine, EngineOptions, ExportableSurface, StepOptions};
#[cfg(not(target_os = "android"))]
use mochi::input::Gamepads;
use mochi::project::ProjectConfig;
use mochi::except::mochi_error;
use mochi::math::{Quat, Rad, Transform, Vec3, Vec4};
use mochi::rendering::{DrawStats, GpuPassTimings, RenderingSystem};
use mochi::rhi::{Device as MochiDevice, ExternalMemoryHandle as MochiExternalMemoryHandle, Format as MochiFormat, MsaaSamples};
use mochi::rendering::{Camera, FogSettings, FogVolume, GiMode, GlobalIlluminationSettings, ParticleEmitter, SubViewport};
use mochi::ecs::{Component, Entity, LocalTransform, Scene};
use mochi::reflect::{Reflect, Value};
use mochi_files::asset_path::{AssetKind, cooked_path, split_label};
use mochi_files::document::{Document, DocumentKind, EntityDocument};
use mochi_files::import::{self, TextureCompression};
use nimbus::core::{ObjectID, TaskQueue, Window};
use nimbus::rhi::{
	CommandManager as NimbusCommandManager, Device as NimbusDevice, ExternalMemoryHandle as NimbusExternalMemoryHandle,
	Format as NimbusFormat, ImportedTexture,
};
use nimbus::ui::Viewport;


use crate::scene_overlays::{ViewportOverlayOptions, populate_scene_overlays};
pub(crate) mod assets;
mod gpu_context;
pub(crate) mod picking;
mod pose;
mod worker;

pub(crate) use gpu_context::MochiGpuContext;
pub use pose::TimelinePose;
use worker::mochi_render_thread_main;


/// Where the viewport is seen from: a point around `target`, or straight from the front in the 2D view.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CameraView {
	pub yaw_deg: f32,
	pub pitch_deg: f32,
	pub distance: f32,
	pub target: [f32; 3],
	pub flat: bool,
}

pub const FOV_DEG: f32 = 60.0;

impl CameraView {
	/// `flat_depth`: how far before the XY plane the 2D view begins.
	fn camera(&self, flat_depth: f32) -> (LocalTransform, Camera) {
		let angle = |deg: f32| Rad { rad: deg.to_radians() };
		let rotation = Quat::from_axis_angle(Vec3::new(0.0, 1.0, 0.0), angle(self.yaw_deg))
			* Quat::from_axis_angle(Vec3::new(1.0, 0.0, 0.0), angle(-self.pitch_deg));
		let distance = self.distance.max(0.5);
		let clear_color = Vec4::new(0.07, 0.08, 0.11, 1.0);
		let (back, camera) = if self.flat {
			let height = 2.0 * distance * (FOV_DEG.to_radians() * 0.5).tan();
			(flat_depth, Camera { clear_color, ..Camera::orthographic(height, 0.1, 1000.0) })
		} else {
			(distance, Camera { fov_deg: FOV_DEG, near: 0.1, far: 1000.0, clear_color, ..Default::default() })
		};
		let [x, y, z] = self.target;
		let z = if self.flat { 0.0 } else { z };
		let translation = Vec3::new(x, y, z) + rotation * Vec3::new(0.0, 0.0, back);
		(LocalTransform(Transform { translation, rotation, scale: Vec3::ONE }), camera)
	}
}


pub enum RenderCommand {
	Resize {
		width: u32,
		height: u32,
	},
	LoadScene {
		scene: Box<Document>,
		project_root: PathBuf,
		/// Baked `.mnav` to show, if the scene has navigation enabled.
		navmesh_path: Option<PathBuf>,
	},
	/// Replaces the preview navmesh with cooked `.mnav` bytes (`None` clears it).
	SetNavMesh(Option<Vec<u8>>),
	UpdateCamera(CameraView),
	/// Calls `reply` with the top-level entities under the ray, what is seen first in front.
	Pick {
		origin: Vec3<f32>,
		dir: Vec3<f32>,
		reply: Box<dyn FnOnce(Vec<usize>) + Send>,
	},
	/// Inserts or changes a component of a top-level entity.
	SetComponent {
		index: usize,
		name: &'static str,
		value: Value,
	},
	RemoveComponent {
		index: usize,
		name: &'static str,
	},
	RestartParticleEmitter {
		index: usize,
	},
	AddEntity(Box<EntityDocument>),
	/// Spawns a top-level entity again, for changes a component update cannot express (children, prefab instances).
	ReplaceEntity {
		index: usize,
		entity: Box<EntityDocument>,
	},
	RemoveEntity {
		index: usize,
	},
	SetSelection(Vec<usize>),
	SetOverlays(ViewportOverlayOptions),
	/// Runs the game of the loaded scene, with its scripts when `scripts` is set. `on_exit` is called when it ends itself.
	Play {
		scripts: bool,
		on_exit: Box<dyn FnOnce() + Send>,
	},
	Stop,
	/// Look through the editor's camera while playing.
	SetFreeView(bool),
	GameInput(GameInput),
	SetPlayPaused(bool),
	StepPlayFrame,
	/// Shows the scene as a timeline leaves it, until `None`.
	PoseTimeline(Option<Box<TimelinePose>>),
	/// Whether the editor window has the focus. Without it only changes are drawn, and nothing moves on its own.
	SetFocused(bool),
	Deactivate,
	Shutdown,
}

/// Input for the running game.
pub enum GameInput {
	/// Positions are in the viewport.
	Window(Box<nimbus::core::winit::event::WindowEvent>),
	Device(nimbus::core::winit::event::DeviceEvent),
	Captured(bool),
	/// The game lost the keyboard and mouse.
	Released,
}

enum RenderEvent {
	#[cfg(any(unix, windows))]
	ExportedTarget {
		handle: MochiExternalMemoryHandle,
		allocation_size: u64,
		width: u32,
		height: u32,
		adapter_luid: Option<[u8; 8]>,
	},
	FrameReady,
}

#[cfg(any(unix, windows))]
type PendingTarget = (MochiExternalMemoryHandle, u64, u32, u32, Option<[u8; 8]>);


type TickCallback = Box<dyn FnMut(&mut nimbus::core::UiTree, f32) + Send>;

#[derive(Clone, Debug, Default)]
pub struct ViewportFrameStats {
	pub cpu_ms: f32,
	pub gpu: GpuPassTimings,
	pub forward: DrawStats,
	pub shadow: DrawStats,
	pub vram_used_mb: f32,
	pub vram_reserved_mb: f32,
	pub vram_buffers_mb: f32,
	pub vram_images_mb: f32,
}

type FrameStatsSlot = Arc<Mutex<Option<ViewportFrameStats>>>;

/// Non-blocking handle used by the UI thread (`editor.rs`) to send scene, camera,
/// and incremental ECS delta commands to Mochi's dedicated background render thread.
#[derive(Clone)]
pub struct ViewportController {
	cmd_tx: Sender<RenderCommand>,
	viewport_node_id: Arc<Mutex<Option<ObjectID>>>,
	loading_node_id: Arc<Mutex<Option<ObjectID>>>,
	tick_cb: Arc<Mutex<Option<TickCallback>>>,
	frame_stats: FrameStatsSlot,
}

impl ViewportController {
	pub fn pose_timeline(&self, pose: Option<TimelinePose>) {
		let _ = self.cmd_tx.send(RenderCommand::PoseTimeline(pose.map(Box::new)));
	}

	pub fn take_frame_stats(&self) -> Option<ViewportFrameStats> {
		self.frame_stats.lock().unwrap().take()
	}

	pub fn set_tick_callback<F>(&self, cb: F)
	where
		F: FnMut(&mut nimbus::core::UiTree, f32) + Send + 'static,
	{
		*self.tick_cb.lock().unwrap() = Some(Box::new(cb));
	}

	pub fn set_viewport_node(&self, id: Option<ObjectID>) {
		*self.viewport_node_id.lock().unwrap() = id;
	}

	pub fn set_loading_node(&self, id: Option<ObjectID>) {
		*self.loading_node_id.lock().unwrap() = id;
	}

	pub fn resize(&self, width: u32, height: u32) {
		if width >= 2 && height >= 2 {
			let _ = self.cmd_tx.send(RenderCommand::Resize { width, height });
		}
	}

	pub fn load_scene(&self, scene: Document, project_root: PathBuf, navmesh_path: Option<PathBuf>) {
		let _ = self.cmd_tx.send(RenderCommand::LoadScene {
			scene: Box::new(scene),
			project_root,
			navmesh_path,
		});
	}

	pub fn set_navmesh(&self, bytes: Option<Vec<u8>>) {
		let _ = self.cmd_tx.send(RenderCommand::SetNavMesh(bytes));
	}

	pub fn update_camera(&self, view: CameraView) {
		let _ = self.cmd_tx.send(RenderCommand::UpdateCamera(view));
	}

	pub fn pick(&self, origin: Vec3<f32>, dir: Vec3<f32>, reply: impl FnOnce(Vec<usize>) + Send + 'static) {
		let _ = self.cmd_tx.send(RenderCommand::Pick { origin, dir, reply: Box::new(reply) });
	}

	pub fn set_component(&self, index: usize, name: &'static str, value: Value) {
		let _ = self.cmd_tx.send(RenderCommand::SetComponent { index, name, value });
	}

	pub fn remove_component(&self, index: usize, name: &'static str) {
		let _ = self.cmd_tx.send(RenderCommand::RemoveComponent { index, name });
	}

	pub fn set_transform(&self, index: usize, transform: &LocalTransform) {
		self.set_component(index, LocalTransform::NAME, transform.to_value());
	}

	pub fn restart_particle_emitter(&self, index: usize) {
		let _ = self.cmd_tx.send(RenderCommand::RestartParticleEmitter { index });
	}

	pub fn add_entity(&self, entity: EntityDocument) {
		let _ = self.cmd_tx.send(RenderCommand::AddEntity(Box::new(entity)));
	}

	pub fn replace_entity(&self, index: usize, entity: EntityDocument) {
		let _ = self.cmd_tx.send(RenderCommand::ReplaceEntity {
			index,
			entity: Box::new(entity),
		});
	}

	pub fn remove_entity(&self, index: usize) {
		let _ = self.cmd_tx.send(RenderCommand::RemoveEntity { index });
	}

	pub fn set_selection(&self, entities: impl IntoIterator<Item = usize>) {
		let _ = self.cmd_tx.send(RenderCommand::SetSelection(entities.into_iter().collect()));
	}

	pub fn set_overlays(&self, overlays: ViewportOverlayOptions) {
		let _ = self.cmd_tx.send(RenderCommand::SetOverlays(overlays));
	}

	pub fn play(&self, scripts: bool, on_exit: impl FnOnce() + Send + 'static) {
		let _ = self.cmd_tx.send(RenderCommand::Play { scripts, on_exit: Box::new(on_exit) });
	}

	/// Ends the game. The scene has to be loaded again, as the game changed it.
	pub fn stop(&self) {
		let _ = self.cmd_tx.send(RenderCommand::Stop);
	}

	pub fn set_free_view(&self, free: bool) {
		let _ = self.cmd_tx.send(RenderCommand::SetFreeView(free));
	}

	pub fn game_input(&self, input: GameInput) {
		let _ = self.cmd_tx.send(RenderCommand::GameInput(input));
	}

	pub fn set_play_paused(&self, paused: bool) {
		let _ = self.cmd_tx.send(RenderCommand::SetPlayPaused(paused));
	}

	pub fn step_play_frame(&self) {
		let _ = self.cmd_tx.send(RenderCommand::StepPlayFrame);
	}

	pub fn deactivate(&self) {
		*self.viewport_node_id.lock().unwrap() = None;
		*self.loading_node_id.lock().unwrap() = None;
		*self.tick_cb.lock().unwrap() = None;
		let _ = self.cmd_tx.send(RenderCommand::Deactivate);
	}

	#[cfg(test)]
	pub(crate) fn dummy() -> Self {
		let (cmd_tx, _cmd_rx) = mpsc::channel();
		Self {
			cmd_tx,
			viewport_node_id: Arc::new(Mutex::new(None)),
			loading_node_id: Arc::new(Mutex::new(None)),
			tick_cb: Arc::new(Mutex::new(None)),
			frame_stats: Arc::new(Mutex::new(None)),
		}
	}
}


pub struct StudioViewportBridge {
	imported: Option<Box<dyn ImportedTexture>>,
	viewport_node_id: Arc<Mutex<Option<ObjectID>>>,
	loading_node_id: Arc<Mutex<Option<ObjectID>>>,
	tick_cb: Arc<Mutex<Option<TickCallback>>>,
	last_tick: Instant,
	focused: bool,
	/// Set while a frame waits to be shown; the worker animates no further until then.
	frame_waiting: Arc<AtomicBool>,
	event_rx: Receiver<RenderEvent>,
	cmd_tx: Sender<RenderCommand>,
	worker: Option<JoinHandle<()>>,
}

impl StudioViewportBridge {
	pub fn spawn(ui_tasks: TaskQueue) -> (Self, ViewportController) {
		let (cmd_tx, cmd_rx) = mpsc::channel::<RenderCommand>();
		let (event_tx, event_rx) = mpsc::channel::<RenderEvent>();
		let viewport_node_id = Arc::new(Mutex::new(None));
		let loading_node_id = Arc::new(Mutex::new(None));
		let tick_cb = Arc::new(Mutex::new(None));
		let frame_stats: FrameStatsSlot = Arc::new(Mutex::new(None));
		let worker_stats = Arc::clone(&frame_stats);
		let frame_waiting = Arc::new(AtomicBool::new(false));
		let worker_waiting = Arc::clone(&frame_waiting);

		let worker = thread::Builder::new()
			.name("mochi-viewport-render".to_string())
			.spawn(move || {
				// The default panic hook only reaches stderr, which is invisible under Wine/Proton.
				let run = std::panic::AssertUnwindSafe(|| mochi_render_thread_main(cmd_rx, event_tx, ui_tasks, worker_stats, worker_waiting));
				if let Err(payload) = std::panic::catch_unwind(run) {
					let msg = payload
						.downcast_ref::<&str>()
						.map(|s| s.to_string())
						.or_else(|| payload.downcast_ref::<String>().cloned())
						.unwrap_or_else(|| "non-string panic payload".to_string());
					mochi_error!("Viewport render thread panicked: {msg}");
				}
			})
			.expect("Failed to spawn Mochi viewport render thread");

		let controller = ViewportController {
			cmd_tx: cmd_tx.clone(),
			viewport_node_id: Arc::clone(&viewport_node_id),
			loading_node_id: Arc::clone(&loading_node_id),
			tick_cb: Arc::clone(&tick_cb),
			frame_stats,
		};

		let bridge = Self {
			imported: None,
			viewport_node_id,
			loading_node_id,
			tick_cb,
			last_tick: Instant::now(),
			focused: true,
			frame_waiting,
			event_rx,
			cmd_tx,
			worker: Some(worker),
		};

		(bridge, controller)
	}

	/// Non-blocking poll called on Nimbus's `on_pre_render` hook.
	pub fn poll(&mut self, nimbus_device: &dyn NimbusDevice, nimbus_cmdmng: &dyn NimbusCommandManager, window: &mut Window) {
		let now = Instant::now();
		let dt = now.duration_since(self.last_tick).as_secs_f32().clamp(0.0, 0.05);
		self.last_tick = now;
		if window.is_focused() != self.focused {
			self.focused = window.is_focused();
			let _ = self.cmd_tx.send(RenderCommand::SetFocused(self.focused));
		}
		if let Some(cb) = &mut *self.tick_cb.lock().unwrap() {
			// A key held while the focus is lost must not keep the camera flying.
			cb(window.tree_mut(), if self.focused { dt } else { 0.0 });
		}
		#[cfg(any(unix, windows))]
		let mut latest_target: Option<PendingTarget> = None;
		let mut frame_ready = false;

		while let Ok(ev) = self.event_rx.try_recv() {
			match ev {
				#[cfg(any(unix, windows))]
				RenderEvent::ExportedTarget {
					handle,
					allocation_size,
					width,
					height,
					adapter_luid,
				} => {
					// If multiple resizes arrived before UI polled, close superseded handle to prevent leaks
					if let Some((old_handle, ..)) = latest_target.replace((handle, allocation_size, width, height, adapter_luid)) {
						close_external_handle(old_handle);
					}
				}
				RenderEvent::FrameReady => {
					frame_ready = true;
					self.frame_waiting.store(false, Ordering::Release);
				}
			}
		}

		let viewport_id = *self.viewport_node_id.lock().unwrap();

		#[cfg(any(unix, windows))]
		if let Some((handle, alloc_size, width, height, engine_luid)) = latest_target {
			'import: {
				if let (Some(engine_luid), Some(ui_luid)) = (engine_luid, nimbus_device.adapter_luid())
					&& engine_luid != ui_luid
				{
					mochi_error!(
						"Viewport GPU ({engine_luid:02x?}) differs from the editor UI GPU ({ui_luid:02x?}); the rendered image cannot be shared"
					);
					close_external_handle(handle);
					break 'import;
				}

				nimbus_device.wait_idle();
				let existing_tex_id = self.imported.as_ref().map(|t| t.texture_id());
				self.imported = None;

				let nimbus_handle = to_nimbus_external_handle(handle);

				let result =
					nimbus_device.import_external_texture(nimbus_handle, alloc_size, width, height, NimbusFormat::V4Norm8U, existing_tex_id);
				release_after_import(handle, result.is_ok());
				match result {
					Ok(imported) => {
						if let Err(e) = imported.transition_to_shader_read(nimbus_cmdmng) {
							mochi_error!("Imported image transition failed: {e}");
						}
						let tex_id = imported.texture_id();
						self.imported = Some(imported);

						if let Some(vp_id) = viewport_id
							&& let Some(vp) = window.tree_mut().get_widget_mut::<Viewport>(vp_id)
						{
							vp.set_texture_id(Some(tex_id));
						}
						window.tree_mut().needs_redraw = true;
					}
					Err(e) => {
						mochi_error!("External memory import failed: {e}");
					}
				}
			}
		}

		if frame_ready {
			if let (Some(vp_id), Some(imported)) = (viewport_id, &self.imported)
				&& let Some(vp) = window.tree_mut().get_widget_mut::<Viewport>(vp_id)
				&& vp.texture_id != Some(imported.texture_id())
			{
				vp.set_texture_id(Some(imported.texture_id()));
			}
			if let Some(loading_id) = *self.loading_node_id.lock().unwrap() {
				window.tree_mut().set_visible(loading_id, false);
			}
			window.tree_mut().needs_redraw = true;
		}
	}
}

impl Drop for StudioViewportBridge {
	fn drop(&mut self) {
		// Drop Nimbus's imported view/memory before shutting down Mochi's exported memory
		self.imported = None;
		let _ = self.cmd_tx.send(RenderCommand::Shutdown);
		if let Some(handle) = self.worker.take() {
			let _ = handle.join();
		}
	}
}

#[cfg(any(unix, windows))]
fn to_nimbus_external_handle(handle: MochiExternalMemoryHandle) -> NimbusExternalMemoryHandle {
	match handle {
		#[cfg(unix)]
		MochiExternalMemoryHandle::OpaqueFd(fd) => NimbusExternalMemoryHandle::OpaqueFd(fd),
		#[cfg(windows)]
		MochiExternalMemoryHandle::OpaqueWin32(h) => NimbusExternalMemoryHandle::OpaqueWin32(h),
		#[cfg(windows)]
		MochiExternalMemoryHandle::D3D12Resource(h) => NimbusExternalMemoryHandle::D3D12Resource(h),
	}
}

#[cfg(any(unix, windows))]
fn release_after_import(handle: MochiExternalMemoryHandle, imported: bool) {
	#[cfg(unix)]
	if imported {
		return;
	}
	#[cfg(windows)]
	let _ = imported;
	close_external_handle(handle);
}

#[cfg(any(unix, windows))]
fn close_external_handle(handle: MochiExternalMemoryHandle) {
	match handle {
		#[cfg(unix)]
		MochiExternalMemoryHandle::OpaqueFd(fd) => {
			use std::os::unix::io::FromRawFd;
			let _ = unsafe { std::fs::File::from_raw_fd(fd) };
		}
		#[cfg(windows)]
		MochiExternalMemoryHandle::OpaqueWin32(h) | MochiExternalMemoryHandle::D3D12Resource(h) => {
			use std::os::windows::io::{FromRawHandle, OwnedHandle};
			let _ = unsafe { OwnedHandle::from_raw_handle(h as *mut std::ffi::c_void) };
		}
	}
}
