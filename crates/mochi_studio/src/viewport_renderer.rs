/*
	This file is part of QAOS

	This file is licensed under the GNU General Public License version 3 (GPL3).

	You should have received a copy of the GNU General Public License
	along with QAOS. If not, see <https://www.gnu.org/licenses/>.

	Copyright (c) 2025-2026 by Kadir Aydın.
*/


#[cfg(unix)]
use std::os::unix::io::RawFd;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Instant;

use mochi::asset::AssetManager;
use mochi::except::mochi_error;
use mochi::math::{Quat, Rad, Transform, Vec3, Vec4};
use mochi::rendering::RenderingSystem;
use mochi::rhi::{
	Allocator as MochiAllocator, CommandManager as MochiCommandManager, Device as MochiDevice, DeviceBuilder as MochiDeviceBuilder,
	DeviceOptions as MochiDeviceOptions, ExportableTarget, ExternalMemoryHandle as MochiExternalMemoryHandle, Format as MochiFormat,
	Image2Builder, ImageUsage, MsaaSamples, PipelineManager as MochiPipelineManager, Uploader as MochiUploader, View2Builder,
};
use mochi::scene::{
	CameraComponent, DirectionalLightComponent, Entity, MeshRendererComponent, PointLightComponent, Scene, SpotLightComponent,
	TransformComponent,
};
use mochi_files::masset_raw::RawAsset;
use mochi_files::mscene::MSceneReader;
use mochi_files::mscene_raw::{RawScene, RawTransform};
use mochi_rhi_vk::VkDeviceBuilder;
use nimbus::core::{ObjectID, TaskQueue, Window};
use nimbus::rhi::{
	CommandManager as NimbusCommandManager, Device as NimbusDevice, ExternalMemoryHandle as NimbusExternalMemoryHandle,
	Format as NimbusFormat, ImportedTexture,
};
use nimbus::ui::Viewport;


use crate::scene_overlays::{ViewportOverlayOptions, populate_scene_overlays};

pub enum RenderCommand {
	Resize {
		width: u32,
		height: u32,
	},
	LoadScene {
		asset: RawScene,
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
	AddEntity {
		transform: RawTransform,
	},
	RemoveEntity {
		index: usize,
	},
	SetSelection {
		index: Option<usize>,
	},
	SetOverlays(ViewportOverlayOptions),
	Deactivate,
	Shutdown,
}

enum RenderEvent {
	#[cfg(unix)]
	ExportedTarget {
		fd: RawFd,
		allocation_size: u64,
		width: u32,
		height: u32,
	},
	FrameReady,
}


type TickCallback = Box<dyn FnMut(&mut nimbus::core::UiTree, f32) + Send>;

/// Non-blocking handle used by the UI thread (`editor.rs`) to send scene, camera,
/// and incremental ECS delta commands to Mochi's dedicated background render thread.
#[derive(Clone)]
pub struct ViewportController {
	cmd_tx: Sender<RenderCommand>,
	viewport_node_id: Arc<Mutex<Option<ObjectID>>>,
	loading_node_id: Arc<Mutex<Option<ObjectID>>>,
	tick_cb: Arc<Mutex<Option<TickCallback>>>,
}

impl ViewportController {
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
			asset,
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

	pub fn update_point_light(&self, index: usize, color: [f32; 3], intensity: f32, radius: f32) {
		let _ = self.cmd_tx.send(RenderCommand::UpdatePointLight {
			index,
			color,
			intensity,
			radius,
		});
	}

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

	pub fn deactivate(&self) {
		*self.viewport_node_id.lock().unwrap() = None;
		*self.loading_node_id.lock().unwrap() = None;
		*self.tick_cb.lock().unwrap() = None;
		let _ = self.cmd_tx.send(RenderCommand::Deactivate);
	}
}


// Fields are ordered so child GPU resources drop BEFORE `cmdmng`, `alloc`, and `device`.
struct MochiGpuContext {
	depth_view: Option<Box<dyn mochi::rhi::View2>>,
	depth_image: Option<Box<dyn mochi::rhi::Image2>>,
	export_image: Option<Box<dyn ExportableTarget>>,
	entity_map: Vec<Vec<Entity>>,
	scene: Scene,
	rendering: RenderingSystem,
	uploader: Arc<dyn MochiUploader>,
	cmdmng: Arc<dyn MochiCommandManager>,
	alloc: Arc<dyn MochiAllocator>,
	device: Arc<dyn MochiDevice>,
}

impl Drop for MochiGpuContext {
	fn drop(&mut self) {
		self.device.wait_idle();
	}
}

impl MochiGpuContext {
	fn new() -> Result<Self, String> {
		let device: Arc<dyn MochiDevice> = VkDeviceBuilder {}
			.new("Mochi Studio Viewport", 0, 1, 0, MochiDeviceOptions { validation: false })
			.map_err(|e| format!("{e}"))?
			.into();
		let alloc: Arc<dyn MochiAllocator> = device.create_allocator().map_err(|e| format!("{e}"))?.into();
		let pipemng: Arc<dyn MochiPipelineManager> = device.create_pipeline_manager().map_err(|e| format!("{e}"))?.into();
		let cmdmng: Arc<dyn MochiCommandManager> = device.create_command_manager().map_err(|e| format!("{e}"))?.into();
		let uploader: Arc<dyn MochiUploader> = device
			.create_uploader(alloc.clone(), cmdmng.clone())
			.map_err(|e| format!("{e}"))?
			.into();
		device.init_descriptor_heap(alloc.as_ref());

		let mut rendering = RenderingSystem::new(cmdmng.as_ref())?;
		rendering.init_pipeline(
			device.as_ref(),
			alloc.as_ref(),
			pipemng.as_ref(),
			uploader.as_ref(),
			MochiFormat::V4Norm8U,
			MochiFormat::Depth32f,
			MsaaSamples::Off,
		);

		Ok(Self {
			depth_view: None,
			depth_image: None,
			export_image: None,
			entity_map: Vec::new(),
			scene: Scene::new(),
			rendering,
			uploader,
			cmdmng,
			alloc,
			device,
		})
	}

	#[cfg(unix)]
	fn recreate_export_target(&mut self, width: u32, height: u32) -> Result<(RawFd, u64), String> {
		self.device.wait_idle();
		self.export_image = None;
		self.depth_view = None;
		self.depth_image = None;

		let export_img = self
			.device
			.create_exportable_target(width, height, MochiFormat::V4Norm8U)
			.map_err(|e| format!("{e}"))?;

		let depth_img = Image2Builder::new(width, height, MochiFormat::Depth32f)
			.usage(ImageUsage::DepthStencilAttachment | ImageUsage::Sampled)
			.build(self.alloc.as_ref());
		let depth_view = View2Builder::new(depth_img.as_ref(), MochiFormat::Depth32f).build(self.alloc.as_ref());

		let fd = match export_img.export_handle().map_err(|e| format!("{e}"))? {
			MochiExternalMemoryHandle::OpaqueFd(fd) => fd,
		};
		let alloc_size = export_img.allocation_size();

		self.export_image = Some(export_img);
		self.depth_image = Some(depth_img);
		self.depth_view = Some(depth_view);

		Ok((fd, alloc_size))
	}
}


/// UI-thread side of the external-memory bridge. Never blocks on 3D rendering or asset loading.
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

		let worker = thread::Builder::new()
			.name("mochi-viewport-render".to_string())
			.spawn(move || {
				mochi_render_thread_main(cmd_rx, event_tx, ui_tasks);
			})
			.expect("Failed to spawn Mochi viewport render thread");

		let controller = ViewportController {
			cmd_tx: cmd_tx.clone(),
			viewport_node_id: Arc::clone(&viewport_node_id),
			loading_node_id: Arc::clone(&loading_node_id),
			tick_cb: Arc::clone(&tick_cb),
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
		#[cfg(unix)]
		let mut latest_target: Option<(RawFd, u64, u32, u32)> = None;
		let mut frame_ready = false;

		while let Ok(ev) = self.event_rx.try_recv() {
			match ev {
				#[cfg(unix)]
				RenderEvent::ExportedTarget {
					fd,
					allocation_size,
					width,
					height,
				} => {
					// If multiple resizes arrived before UI polled, close superseded fd to prevent leaks
					if let Some((old_fd, _, _, _)) = latest_target.replace((fd, allocation_size, width, height)) {
						close_raw_fd(old_fd);
					}
				}
				RenderEvent::FrameReady => {
					frame_ready = true;
				}
			}
		}

		let viewport_id = *self.viewport_node_id.lock().unwrap();

		#[cfg(unix)]
		if let Some((fd, alloc_size, width, height)) = latest_target {
			nimbus_device.wait_idle();
			let existing_tex_id = self.imported.as_ref().map(|t| t.texture_id());
			self.imported = None;

			match nimbus_device.import_external_texture(
				NimbusExternalMemoryHandle::OpaqueFd(fd),
				alloc_size,
				width,
				height,
				NimbusFormat::V4Norm8U,
				existing_tex_id,
			) {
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

#[cfg(unix)]
fn close_raw_fd(fd: RawFd) {
	use std::os::unix::io::FromRawFd;
	let _ = unsafe { std::fs::File::from_raw_fd(fd) };
}


fn mochi_render_thread_main(cmd_rx: Receiver<RenderCommand>, event_tx: Sender<RenderEvent>, ui_tasks: TaskQueue) {
	let mut mochi: Option<MochiGpuContext> = None;
	let mut current_size: (u32, u32) = (0, 0);
	let mut yaw_deg: f32 = 25.0;
	let mut pitch_deg: f32 = 20.0;
	let mut distance: f32 = 10.0;
	let mut target: [f32; 3] = [0.0, 0.0, 0.0];
	let mut selected_index: Option<usize> = None;
	let mut overlays = ViewportOverlayOptions::default();
	let mut active = false;
	let start_time = Instant::now();
	let mut last_frame_time = start_time;

	// Block until first command arrives
	while let Ok(first_cmd) = cmd_rx.recv() {
		let mut batch = vec![first_cmd];
		while let Ok(more) = cmd_rx.try_recv() {
			batch.push(more);
		}

		let mut pending_resize: Option<(u32, u32)> = None;
		let mut pending_scene: Option<(RawScene, Option<PathBuf>, Option<PathBuf>)> = None;
		let mut delta_cmds: Vec<RenderCommand> = Vec::new();
		let mut needs_render = false;
		let mut shutdown = false;

		for cmd in batch {
			match cmd {
				RenderCommand::Shutdown => {
					shutdown = true;
					break;
				}
				RenderCommand::Deactivate => {
					active = false;
					needs_render = false;
				}
				RenderCommand::Resize { width, height } => {
					active = true;
					pending_resize = Some((width, height));
				}
				RenderCommand::LoadScene {
					asset,
					scene_dir,
					project_root,
				} => {
					active = true;
					pending_scene = Some((asset, scene_dir, project_root));
					delta_cmds.clear();
				}
				RenderCommand::UpdateCamera {
					yaw_deg: y,
					pitch_deg: p,
					distance: d,
					target: t,
				} => {
					yaw_deg = y;
					pitch_deg = p;
					distance = d;
					target = t;
					needs_render = true;
				}
				RenderCommand::SetSelection { index } => {
					selected_index = index;
					needs_render = true;
				}
				RenderCommand::SetOverlays(opts) => {
					overlays = opts;
					needs_render = true;
				}
				other => {
					delta_cmds.push(other);
				}
			}
		}

		if shutdown {
			break;
		}

		if !active {
			continue;
		}

		// Lazily initialize Mochi's separate Vulkan device on the background thread
		if mochi.is_none() {
			match MochiGpuContext::new() {
				Ok(ctx) => {
					mochi = Some(ctx);
				}
				Err(e) => {
					mochi_error!("Mochi GPU context başlatılamadı: {e}");
					continue;
				}
			}
		}

		let Some(ctx) = mochi.as_mut() else {
			continue;
		};

		// Handle resize & external FD export
		if let Some((w, h)) = pending_resize
			&& (w, h) != current_size
		{
			#[cfg(unix)]
			match ctx.recreate_export_target(w, h) {
				Ok((fd, allocation_size)) => {
					current_size = (w, h);
					let _ = event_tx.send(RenderEvent::ExportedTarget {
						fd,
						allocation_size,
						width: w,
						height: h,
					});
					ui_tasks.push_tree(|tree| {
						tree.needs_redraw = true;
					});
					needs_render = true;
				}
				Err(e) => {
					mochi_error!("ExportableImage oluşturulamadı: {e}");
					continue;
				}
			}
		}

		// Full scene load (only when opening a new .mscene.ron file)
		if let Some((asset, scene_dir, project_root)) = pending_scene {
			ctx.device.wait_idle();
			ctx.scene = Scene::new();
			ctx.entity_map.clear();

			let root = project_root
				.or_else(|| scene_dir.clone())
				.unwrap_or_else(|| PathBuf::from("."));
			let base = scene_dir.unwrap_or_else(|| root.clone());
			let target_dir = root.join("target");

			match asset.compile(&root, &base) {
				Ok(mscene_bytes) => {
					// Eksik binary .masset dosyaları varsa anlık olarak target/ içine derle
					if let Ok(reader) = MSceneReader::load(&mscene_bytes) {
						for asset_rel in &reader.data().assets {
							let cooked = target_dir.join(asset_rel);
							if !cooked.exists() {
								let raw_ron = root.join(format!("{asset_rel}.ron"));
								if raw_ron.exists()
									&& let Ok(bytes) = RawAsset::compile_file(&root, &raw_ron)
								{
									if let Some(p) = cooked.parent() {
										let _ = std::fs::create_dir_all(p);
									}
									let _ = std::fs::write(&cooked, bytes);
								}
							}
						}
					}

					let mut assets = AssetManager::from_dir(&target_dir);
					match assets.load_scene_bytes_tracked(
						&mscene_bytes,
						ctx.device.as_ref(),
						ctx.alloc.as_ref(),
						ctx.uploader.as_ref(),
						&mut ctx.rendering,
						&mut ctx.scene,
					) {
						Ok((_data, map)) => {
							ctx.entity_map = map;
							needs_render = true;
						}
						Err(e) => {
							mochi_error!("3D sahne yüklenemedi: {e}");
						}
					}
				}
				Err(e) => {
					mochi_error!("3D sahne derlenemedi: {e}");
				}
			}
		}

		// Incremental in-memory ECS delta updates (ZERO disk I/O, ZERO scene reload!)
		for delta in delta_cmds {
			match delta {
				RenderCommand::UpdateTransform { index, transform } => {
					if let Some(entities) = ctx.entity_map.get(index) {
						let t = raw_to_transform(&transform);
						for &entity in entities {
							if let Ok(mut tc) = ctx.scene.world_mut().get::<&mut TransformComponent>(entity) {
								tc.0 = t;
							}
						}
						needs_render = true;
					}
				}
				RenderCommand::UpdateDirectionalLight {
					index,
					color,
					intensity,
					direction,
					cast_shadows,
				} => {
					if let Some(entities) = ctx.entity_map.get(index) {
						let dir = Vec3::new(direction[0], direction[1], direction[2]);
						let len_sq = dir.x * dir.x + dir.y * dir.y + dir.z * dir.z;
						let dir_norm = if len_sq > 1e-6 {
							dir.normalize()
						} else {
							Vec3::new(0.0, -1.0, 0.0)
						};
						for &entity in entities {
							if let Ok(mut dl) = ctx.scene.world_mut().get::<&mut DirectionalLightComponent>(entity) {
								dl.color = Vec3::new(color[0], color[1], color[2]);
								dl.intensity = intensity;
								dl.direction = dir_norm;
								dl.cast_shadows = cast_shadows;
							}
						}
						needs_render = true;
					}
				}
				RenderCommand::UpdatePointLight {
					index,
					color,
					intensity,
					radius,
				} => {
					if let Some(entities) = ctx.entity_map.get(index) {
						for &entity in entities {
							if let Ok(mut pl) = ctx.scene.world_mut().get::<&mut PointLightComponent>(entity) {
								pl.color = Vec3::new(color[0], color[1], color[2]);
								pl.intensity = intensity;
								pl.radius = radius;
							}
						}
						needs_render = true;
					}
				}
				RenderCommand::UpdateSpotLight {
					index,
					color,
					intensity,
					radius,
					inner_cone_angle_deg,
					outer_cone_angle_deg,
					cast_shadows,
				} => {
					if let Some(entities) = ctx.entity_map.get(index) {
						for &entity in entities {
							if let Ok(mut sl) = ctx.scene.world_mut().get::<&mut SpotLightComponent>(entity) {
								sl.color = Vec3::new(color[0], color[1], color[2]);
								sl.intensity = intensity;
								sl.radius = radius;
								sl.inner_cone_angle_deg = inner_cone_angle_deg;
								sl.outer_cone_angle_deg = outer_cone_angle_deg;
								sl.cast_shadows = cast_shadows;
							}
						}
						needs_render = true;
					}
				}
				RenderCommand::UpdateMeshFlags {
					index,
					is_visible,
					cast_shadows,
				} => {
					if let Some(entities) = ctx.entity_map.get(index) {
						for &entity in entities {
							if let Ok(mut mr) = ctx.scene.world_mut().get::<&mut MeshRendererComponent>(entity) {
								mr.is_visible = is_visible;
								mr.cast_shadows = cast_shadows;
							}
						}
						needs_render = true;
					}
				}
				RenderCommand::AddEntity { transform } => {
					let entity = ctx.scene.spawn((TransformComponent(raw_to_transform(&transform)),));
					ctx.entity_map.push(vec![entity]);
					needs_render = true;
				}
				RenderCommand::RemoveEntity { index } if index < ctx.entity_map.len() => {
					let removed = ctx.entity_map.remove(index);
					for entity in removed {
						let _ = ctx.scene.world_mut().despawn(entity);
					}
					needs_render = true;
				}
				_ => {}
			}
		}

		if !needs_render || current_size.0 < 2 || current_size.1 < 2 {
			continue;
		}

		let (Some(export_img), Some(depth_img), Some(depth_view)) = (&ctx.export_image, &ctx.depth_image, &ctx.depth_view) else {
			continue;
		};

		let now = Instant::now();
		let time = (now - start_time).as_secs_f32();
		let dt = (now - last_frame_time).as_secs_f32().clamp(0.001, 0.1);
		last_frame_time = now;

		let yaw = Rad { rad: yaw_deg.to_radians() };
		let pitch = Rad {
			rad: -pitch_deg.to_radians(),
		};
		let rotation = Quat::from_axis_angle(Vec3::new(0.0, 1.0, 0.0), yaw) * Quat::from_axis_angle(Vec3::new(1.0, 0.0, 0.0), pitch);
		let position = Vec3::new(target[0], target[1], target[2]) + rotation * Vec3::new(0.0, 0.0, distance.max(0.5));
		let cam_transform = TransformComponent(Transform {
			translation: position,
			rotation,
			scale: Vec3::ONE,
		});
		let camera = CameraComponent {
			fov_deg: 60.0,
			near: 0.1,
			far: 1000.0,
			is_active: true,
			clear_color: Vec4::new(0.07, 0.08, 0.11, 1.0),
		};

		let render_target = match export_img.as_render_target(depth_img.as_ref(), depth_view.as_ref(), MochiFormat::Depth32f) {
			Ok(rt) => rt,
			Err(e) => {
				mochi_error!("Render target oluşturulamadı: {e}");
				continue;
			}
		};

		let selected_entities = selected_index
			.and_then(|i| ctx.entity_map.get(i))
			.map(|v| v.as_slice())
			.unwrap_or(&[]);
		populate_scene_overlays(&ctx.scene, selected_entities, overlays, ctx.rendering.debug_draw_mut());

		ctx.rendering.render_to_target(
			ctx.cmdmng.as_ref(),
			ctx.device.as_ref(),
			ctx.alloc.as_ref(),
			ctx.uploader.as_ref(),
			render_target.as_ref(),
			current_size.0,
			current_size.1,
			&ctx.scene,
			&cam_transform,
			&camera,
			time,
			dt,
		);

		let _ = event_tx.send(RenderEvent::FrameReady);
		ui_tasks.push_tree(|tree| {
			tree.needs_redraw = true;
		});
	}

	// Explicitly drop MochiGpuContext on the worker thread before exiting
	drop(mochi);
}

fn raw_to_transform(t: &RawTransform) -> Transform<f32> {
	Transform {
		translation: Vec3::new(t.translation[0], t.translation[1], t.translation[2]),
		rotation: Quat::new(t.rotation[0], t.rotation[1], t.rotation[2], t.rotation[3]),
		scale: Vec3::new(t.scale[0], t.scale[1], t.scale[2]),
	}
}
