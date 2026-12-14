// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime};

use mochi::asset::AssetManager;
use mochi::except::mochi_error;
use mochi::math::{Quat, Rad, Transform, Vec3, Vec4};
use mochi::phi::{BodyHandle, ColliderHandle, JointHandle, PhysicsConfig, PhysicsWorld, SpringJointDef};
use mochi::rendering::{DrawStats, GpuPassTimings, RenderingSystem};
use mochi::rhi::{
	Allocator as MochiAllocator, CommandManager as MochiCommandManager, Device as MochiDevice, DeviceBuilder as MochiDeviceBuilder,
	DeviceOptions as MochiDeviceOptions, ExportableTarget, ExternalMemoryHandle as MochiExternalMemoryHandle, Format as MochiFormat,
	Image2Builder, ImageUsage, MsaaSamples, PipelineManager as MochiPipelineManager, Uploader as MochiUploader, View2Builder,
};
use mochi::scene::{
	CameraComponent, ColliderComponent, DirectionalLightComponent, Entity, MeshRendererComponent, NameComponent, ParticleEmitterComponent,
	PointLightComponent, RigidBodyComponent, Scene, SpotLightComponent, SpringJointsComponent, TransformComponent,
};
use mochi_files::masset_raw::{RawAsset, TextureCompression};
use mochi_files::mscene::MSceneReader;
use mochi_files::mscene_raw::{RawScene, RawTransform};
use mochi_phi_baryon::BaryonBackend;
use mochi_rhi_vk::VkDeviceBuilder;
use nimbus::core::{ObjectID, TaskQueue, Window};
use nimbus::rhi::{
	CommandManager as NimbusCommandManager, Device as NimbusDevice, ExternalMemoryHandle as NimbusExternalMemoryHandle,
	Format as NimbusFormat, ImportedTexture,
};
use nimbus::ui::Viewport;


use crate::scene_overlays::{ViewportOverlayOptions, populate_scene_overlays};
mod gpu_context;
mod worker;

use gpu_context::MochiGpuContext;
use worker::mochi_render_thread_main;


pub enum RenderCommand {
	Resize {
		width: u32,
		height: u32,
	},
	LoadScene {
		asset: Box<RawScene>,
		scene_dir: Option<PathBuf>,
		project_root: Option<PathBuf>,
	},
	UpdateCamera {
		yaw_deg: f32,
		pitch_deg: f32,
		distance: f32,
		target: [f32; 3],
	},
	UpdateTransform {
		index: usize,
		transform: RawTransform,
	},
	UpdateDirectionalLight {
		index: usize,
		color: [f32; 3],
		intensity: f32,
		direction: [f32; 3],
		cast_shadows: bool,
	},
	UpdatePointLight {
		index: usize,
		color: [f32; 3],
		intensity: f32,
		radius: f32,
		cast_shadows: bool,
	},
	UpdateSpotLight {
		index: usize,
		color: [f32; 3],
		intensity: f32,
		radius: f32,
		inner_cone_angle_deg: f32,
		outer_cone_angle_deg: f32,
		cast_shadows: bool,
	},
	UpdateMeshFlags {
		index: usize,
		is_visible: bool,
		cast_shadows: bool,
	},
	/// Live emitter settings edit; the texture and the live particle pool are kept.
	UpdateParticleEmitter {
		index: usize,
		desc: mochi_files::mscene::ParticleEmitterDesc,
	},
	UpdateCharacterController {
		index: usize,
		desc: mochi_files::mscene::CharacterControllerDesc,
	},
	RestartParticleEmitter {
		index: usize,
	},
	AddEntity {
		transform: RawTransform,
	},
	RemoveEntity {
		index: usize,
	},
	SetSelection {
		index: Option<usize>,
	},
	UpdatePostProcess(mochi_files::mscene::PostProcessSettings),
	UpdateSky(mochi_files::mscene::SkySettings),
	UpdateFog(mochi_files::mscene::FogSettings),
	SetOverlays(ViewportOverlayOptions),
	SetPlaying(bool),
	SetPlayPaused(bool),
	StepPlayFrame,
	Deactivate,
	Shutdown,
}

enum RenderEvent {
	#[cfg(any(unix, windows))]
	ExportedTarget {
		handle: MochiExternalMemoryHandle,
		allocation_size: u64,
		width: u32,
		height: u32,
	},
	FrameReady,
}


type TickCallback = Box<dyn FnMut(&mut nimbus::core::UiTree, f32) + Send>;

#[derive(Clone, Copy, Debug, Default)]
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

	pub fn load_scene(&self, asset: RawScene, scene_dir: Option<PathBuf>, project_root: Option<PathBuf>) {
		let _ = self.cmd_tx.send(RenderCommand::LoadScene {
			asset: Box::new(asset),
			scene_dir,
			project_root,
		});
	}

	pub fn update_camera(&self, yaw_deg: f32, pitch_deg: f32, distance: f32, target: [f32; 3]) {
		let _ = self.cmd_tx.send(RenderCommand::UpdateCamera {
			yaw_deg,
			pitch_deg,
			distance,
			target,
		});
	}

	pub fn update_transform(&self, index: usize, transform: RawTransform) {
		let _ = self.cmd_tx.send(RenderCommand::UpdateTransform { index, transform });
	}

	pub fn update_directional_light(&self, index: usize, color: [f32; 3], intensity: f32, direction: [f32; 3], cast_shadows: bool) {
		let _ = self.cmd_tx.send(RenderCommand::UpdateDirectionalLight {
			index,
			color,
			intensity,
			direction,
			cast_shadows,
		});
	}

	pub fn update_point_light(&self, index: usize, color: [f32; 3], intensity: f32, radius: f32, cast_shadows: bool) {
		let _ = self.cmd_tx.send(RenderCommand::UpdatePointLight {
			index,
			color,
			intensity,
			radius,
			cast_shadows,
		});
	}

	#[allow(clippy::too_many_arguments)]
	pub fn update_spot_light(
		&self,
		index: usize,
		color: [f32; 3],
		intensity: f32,
		radius: f32,
		inner_cone_angle_deg: f32,
		outer_cone_angle_deg: f32,
		cast_shadows: bool,
	) {
		let _ = self.cmd_tx.send(RenderCommand::UpdateSpotLight {
			index,
			color,
			intensity,
			radius,
			inner_cone_angle_deg,
			outer_cone_angle_deg,
			cast_shadows,
		});
	}

	pub fn update_mesh_flags(&self, index: usize, is_visible: bool, cast_shadows: bool) {
		let _ = self.cmd_tx.send(RenderCommand::UpdateMeshFlags {
			index,
			is_visible,
			cast_shadows,
		});
	}

	pub fn update_character_controller(&self, index: usize, desc: mochi_files::mscene::CharacterControllerDesc) {
		let _ = self.cmd_tx.send(RenderCommand::UpdateCharacterController { index, desc });
	}

	pub fn update_particle_emitter(&self, index: usize, desc: mochi_files::mscene::ParticleEmitterDesc) {
		let _ = self.cmd_tx.send(RenderCommand::UpdateParticleEmitter { index, desc });
	}

	pub fn restart_particle_emitter(&self, index: usize) {
		let _ = self.cmd_tx.send(RenderCommand::RestartParticleEmitter { index });
	}

	pub fn add_entity(&self, transform: RawTransform) {
		let _ = self.cmd_tx.send(RenderCommand::AddEntity { transform });
	}

	pub fn remove_entity(&self, index: usize) {
		let _ = self.cmd_tx.send(RenderCommand::RemoveEntity { index });
	}

	pub fn set_selection(&self, index: Option<usize>) {
		let _ = self.cmd_tx.send(RenderCommand::SetSelection { index });
	}

	pub fn set_overlays(&self, overlays: ViewportOverlayOptions) {
		let _ = self.cmd_tx.send(RenderCommand::SetOverlays(overlays));
	}

	pub fn update_post_process(&self, settings: mochi_files::mscene::PostProcessSettings) {
		let _ = self.cmd_tx.send(RenderCommand::UpdatePostProcess(settings));
	}

	pub fn update_fog(&self, settings: mochi_files::mscene::FogSettings) {
		let _ = self.cmd_tx.send(RenderCommand::UpdateFog(settings));
	}

	pub fn update_sky(&self, settings: mochi_files::mscene::SkySettings) {
		let _ = self.cmd_tx.send(RenderCommand::UpdateSky(settings));
	}

	pub fn set_playing(&self, playing: bool) {
		let _ = self.cmd_tx.send(RenderCommand::SetPlaying(playing));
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

		let worker = thread::Builder::new()
			.name("mochi-viewport-render".to_string())
			.spawn(move || {
				mochi_render_thread_main(cmd_rx, event_tx, ui_tasks, worker_stats);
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
		if let Some(cb) = &mut *self.tick_cb.lock().unwrap() {
			cb(window.tree_mut(), dt);
		}
		#[cfg(any(unix, windows))]
		let mut latest_target: Option<(MochiExternalMemoryHandle, u64, u32, u32)> = None;
		let mut frame_ready = false;

		while let Ok(ev) = self.event_rx.try_recv() {
			match ev {
				#[cfg(any(unix, windows))]
				RenderEvent::ExportedTarget {
					handle,
					allocation_size,
					width,
					height,
				} => {
					// If multiple resizes arrived before UI polled, close superseded handle to prevent leaks
					if let Some((old_handle, _, _, _)) = latest_target.replace((handle, allocation_size, width, height)) {
						close_external_handle(old_handle);
					}
				}
				RenderEvent::FrameReady => {
					frame_ready = true;
				}
			}
		}

		let viewport_id = *self.viewport_node_id.lock().unwrap();

		#[cfg(any(unix, windows))]
		if let Some((handle, alloc_size, width, height)) = latest_target {
			nimbus_device.wait_idle();
			let existing_tex_id = self.imported.as_ref().map(|t| t.texture_id());
			self.imported = None;

			let nimbus_handle = to_nimbus_external_handle(handle);

			match nimbus_device.import_external_texture(nimbus_handle, alloc_size, width, height, NimbusFormat::V4Norm8U, existing_tex_id) {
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
	}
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
		MochiExternalMemoryHandle::OpaqueWin32(h) => {
			use std::os::windows::io::{FromRawHandle, OwnedHandle};
			let _ = unsafe { OwnedHandle::from_raw_handle(h as *mut std::ffi::c_void) };
		}
	}
}
