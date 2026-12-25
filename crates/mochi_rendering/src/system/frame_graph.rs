// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use super::*;
use super::effects::{EffectInputs, PreparedEffect, add_effects};
use super::nodes::{FrameInfo, NodeFrame, NodeGraph, NodeStage, RenderNode};
use mochi_files::mpost::{INPUT_VELOCITY, PostStage};
use crate::graph::{GraphTexture, Handle, PassContext, RenderGraph, TextureDesc};
use crate::{AmbientOcclusionSettings, GiInputs, GlobalIlluminationSettings, ExposureSettings, FogSettings, PostProcessSettings, SkySettings, SsaoTextures};


/// The camera a frame is rendered from.
pub(super) struct FrameView<'a> {
	pub transform: &'a LocalTransform,
	pub camera: &'a Camera,
}

/// Where a frame goes.
pub(super) struct FrameTargets<'a> {
	/// The image post-processing ends in, `width` x `height`.
	pub color: &'a dyn rhi::RenderTarget,
	/// With frame generation: the swapchain image the generated frame and the HUD go to.
	pub present: Option<&'a dyn rhi::RenderTarget>,
	pub width: u32,
	pub height: u32,
	/// Depth format of the scene (the swapchain's or the viewport's).
	pub depth_format: Format,
}

/// What a running pass gets besides its context.
pub(crate) struct PassState<'a> {
	r: &'a mut Renderers,
	addresses: FrameAddresses,
	view_proj: [f32; 16],
	slot: usize,
}

impl PassState<'_> {
	pub(super) fn info(&self) -> FrameInfo {
		let exposure_addr = self.r.post_process.as_ref().and_then(PostProcessManager::exposure_state_address).unwrap_or(0);
		FrameInfo { scene_addr: self.addresses.scene, slot: self.slot, exposure_addr }
	}
}

pub(crate) type FrameGraph<'g, 's> = RenderGraph<'g, PassState<'s>>;

#[derive(Copy, Clone)]
struct FrameGenInputs {
	has_history: bool,
	prev_color_id: u32,
	curr_color_id: u32,
	clear_color: [f32; 4],
}

/// Where a view keeps what the CPU writes for it.
#[derive(Copy, Clone)]
pub(super) struct ViewSlot {
	/// The frame's command buffer.
	pub(super) frame: usize,
	/// One of [`FRAME_SLOTS`].
	pub(super) slot: usize,
	/// The frame's own image, and not that of a [`SubViewport`](crate::SubViewport).
	pub(super) main: bool,
}

/// Everything [`build_frame_graph`] decides the frame's passes from.
struct FrameGraphInputs<'g> {
	scene: &'g Scene,
	exposure: ExposureSettings,
	ao: AmbientOcclusionSettings,
	gi_settings: GlobalIlluminationSettings,
	sky: &'g SkySettings,
	targets: &'g FrameTargets<'g>,
	effects: &'g [PreparedEffect],
	nodes: &'g [(NodeStage, Box<dyn RenderNode>)],
	render_w: u32,
	render_h: u32,
	output_format: Format,
	samples: rhi::MsaaSamples,
	aa_mode: AntiAliasingMode,
	frame_index: u64,
	jitter: (f32, f32),
	inv_proj: [f32; 16],
	near: f32,
	far: f32,
	orthographic: bool,
	time: f32,
	delta_time: f32,
	clear_color: [f32; 4],
	ssao: bool,
	gi: bool,
	/// The grids of the world's light are there.
	world_gi: bool,
	fog: bool,
	velocity: bool,
	debug: bool,
	hud: bool,
	frame_gen: Option<FrameGenInputs>,
}

/// Graph textures the CPU side needs before the passes run.
struct FrameHandles {
	/// SSAO's (downsampled depth, result).
	ssao: Option<(Handle, Handle)>,
	/// The indirect light.
	gi: Option<Handle>,
	/// The volumetric fog.
	fog: Option<Handle>,
}

#[derive(Default)]
struct ShadowViews {
	cascade_view_proj: [[[f32; 16]; 4]; MAX_DIRECTIONAL_LIGHTS],
	cascade_shadow_ids: [[u32; 4]; MAX_DIRECTIONAL_LIGHTS],
	spot_view_proj: [[f32; 16]; MAX_SHADOW_CASTING_SPOT_LIGHTS],
	spot_ids: [u32; MAX_SHADOW_CASTING_SPOT_LIGHTS],
	point_view_proj: [[[f32; 16]; 6]; MAX_SHADOW_CASTING_POINT_LIGHTS],
	point_ids: [[u32; 6]; MAX_SHADOW_CASTING_POINT_LIGHTS],
}

const CASCADE_SPLIT_DEPTHS: [f32; 4] = [2.5, 8.0, 24.0, 80.0];
const BLACK: [f32; 4] = [0.0, 0.0, 0.0, 1.0];

fn metrics(width: u32, height: u32) -> [f32; 4] {
	[1.0 / width as f32, 1.0 / height as f32, width as f32, height as f32]
}

/// Draws one fullscreen triangle into `target`.
fn fullscreen<P: rhi::NoUninit>(
	cmd: &mut dyn rhi::Command,
	target: &dyn rhi::RenderTarget,
	width: u32,
	height: u32,
	pipeline: &dyn rhi::PipelineGraphics,
	stages: ShaderStage,
	pc: &P,
) {
	cmd.record_graphics(target, |pass| {
		pass.set_viewport_and_scissor(width, height);
		pass.bind_pipeline(pipeline);
		pass.push_constant(stages, 0, pc);
		pass.draw(3, 1, 0, 0);
	});
}

/// An imported target without its depth, cleared (the fullscreen passes that end a frame).
fn output_target(ctx: &PassContext<'_>, handle: Handle) -> Box<dyn rhi::RenderTarget> {
	ctx.res.target(handle).without_depth().clear_color(BLACK)
}

impl RenderingSystem {
	/// The slot whose command buffer and buffers the next present uses. The surface waits for the present before the
	/// last one, so each present must take one.
	pub(super) fn next_slot(&mut self) -> usize {
		let slot = (self.presents % u64::from(Self::MAX_FRAMES_IN_FLIGHT)) as usize;
		self.presents += 1;
		slot
	}

	/// Records one frame into its slot's command buffer, which is left open; returns the slot.
	pub(super) fn record_frame(&mut self, scene: &Scene, view: &FrameView<'_>, targets: &FrameTargets<'_>, time: f32, delta_time: f32) -> usize {
		let gpu = Arc::clone(&self.gpu);
		let frame = self.next_slot();
		let cmd = self.cmd_buffers[frame].as_mut();
		cmd.begin();
		self.gpu_profiler.begin(gpu.device.as_ref(), cmd, frame);
		self.skins.update(scene.world(), gpu.allocator.as_ref(), gpu.uploader.as_ref(), frame);

		let output_format = targets.color.color_formats().first().copied().unwrap_or(Format::V4Norm8U);
		self.record_sub_viewports(scene, frame, output_format, time, delta_time);
		self.graph_pool.set_view("");
		self.record_view(scene, view, targets, time, delta_time, ViewSlot { frame, slot: frame, main: true });

		self.gpu_profiler.finish();
		self.renderers.debug_draw.clear();
		self.renderers.hud_draw.clear();
		frame
	}

	/// Records the image of one camera into the frame's command buffer.
	pub(super) fn record_view(&mut self, scene: &Scene, view: &FrameView<'_>, targets: &FrameTargets<'_>, time: f32, delta_time: f32, at: ViewSlot) {
		let gpu = Arc::clone(&self.gpu);
		let alloc = gpu.allocator.as_ref();
		let pipemng = gpu.pipeline_manager.as_ref();
		let uploader = gpu.uploader.as_ref();

		let ViewSlot { frame: frame_slot, slot: frame, main } = at;
		let (width, height) = (targets.width, targets.height);
		let aspect = if height > 0 { width as f32 / height as f32 } else { 1.0 };
		let (render_w, render_h) = self.aa_mode.render_extent(width, height);
		let (camera, cam_transform) = (view.camera, view.transform);

		let shadows = self.update_shadow_views(scene, camera, cam_transform, aspect);
		let (grid_addr, pt_index_addr, spot_index_addr) = self
			.renderers
			.cluster_manager
			.as_mut()
			.map_or((0, 0, 0), |cm| cm.addresses(alloc, frame));

		self.frame_index += 1;
		let jitter = if self.aa_mode.needs_camera_jitter() {
			crate::aa::get_subpixel_jitter(self.aa_mode, self.frame_index)
		} else {
			(0.0, 0.0)
		};
		// AMD FSR recommendation: log2(render_width / display_width)
		let mip_bias = if self.aa_mode.is_fsr() && render_w < width { (render_w as f32 / width as f32).log2() } else { 0.0 };

		let pp = mochi_ecs::environment::<PostProcessSettings>(scene.world());
		let exposure = mochi_ecs::environment::<ExposureSettings>(scene.world());
		let ao = mochi_ecs::environment::<AmbientOcclusionSettings>(scene.world());
		let gi_settings = mochi_ecs::environment::<GlobalIlluminationSettings>(scene.world());
		let sky = mochi_ecs::environment::<SkySettings>(scene.world());
		let (ibl_ids, ibl_params) = self.renderers.environment.as_ref().map_or(([0; 4], [0.0; 4]), |env| env.ibl_gpu_data(&sky));

		let output_format = targets.color.color_formats().first().copied().unwrap_or(Format::V4Norm8U);
		let samples = self.pipeline_samples;
		let debug = main && (self.renderers.debug_draw.draw_grid || !self.renderers.debug_draw.is_empty());
		let debug_depth_fmt = if (render_w, render_h) == (width, height) { targets.depth_format } else { Format::Undefined };
		let r = &mut self.renderers;
		if let Some(post) = &mut r.post_process {
			post.update_output_format(pipemng, output_format);
		}
		let effects = r.effects.as_mut().map_or_else(Vec::new, |e| {
			e.prepare(pipemng, alloc, uploader, frame, &pp, self.default_tonemap.as_ref(), output_format)
		});
		if let Some(env) = &mut r.environment {
			env.ensure_skybox_pipeline(pipemng, targets.depth_format, samples);
		}
		if self.aa_mode.is_taa()
			&& let Some(taa) = &mut r.taa_manager
		{
			taa.update_swapchain_format(pipemng, output_format);
		}
		if self.aa_mode.is_fsr()
			&& let Some(fsr) = &mut r.fsr_manager
		{
			fsr.update_swapchain_format(pipemng, output_format);
		}
		if self.aa_mode.is_smaa()
			&& let Some(smaa) = &mut r.smaa_manager
		{
			smaa.update_swapchain_format(pipemng, output_format);
		}
		if main && let Some(dr) = &mut r.debug_renderer {
			dr.ensure_format(pipemng, output_format, debug_depth_fmt, rhi::MsaaSamples::Off);
			dr.upload(alloc, uploader, frame, &r.debug_draw);
		}
		if main && let Some(hr) = &mut r.hud_renderer {
			hr.ensure_format(pipemng, targets.present.map_or(output_format, |t| t.color_formats().first().copied().unwrap_or(output_format)));
			hr.upload(alloc, uploader, frame, &r.hud_draw);
		}
		if let Some(pr) = &mut r.particle_renderer {
			pr.prepare(alloc, uploader, frame, scene, main);
		}

		let frame_gen = targets.present.and(r.frame_gen_manager.as_ref()).and_then(|fg| {
			fg.targets.as_ref().map(|t| FrameGenInputs {
				has_history: fg.has_history,
				prev_color_id: t.color_descriptor_ids[self.fg_prev_idx],
				curr_color_id: t.color_descriptor_ids[self.fg_curr_idx],
				clear_color: [camera.clear_color.x, camera.clear_color.y, camera.clear_color.z, camera.clear_color.w],
			})
		});
		let proj = camera.projection_matrix(aspect);
		let clear = camera.clear_color;
		let inputs = FrameGraphInputs {
			scene,
			exposure,
			ao,
			gi_settings,
			sky: &sky,
			targets,
			effects: &effects,
			nodes: &self.nodes,
			render_w,
			render_h,
			output_format,
			samples,
			aa_mode: self.aa_mode,
			frame_index: self.frame_index,
			jitter,
			inv_proj: proj.inverse().to_array(),
			near: camera.near,
			far: camera.far,
			orthographic: camera.is_orthographic(),
			time,
			delta_time,
			clear_color: srgb_to_linear_rgba([clear.x, clear.y, clear.z, clear.w]),
			ssao: SsaoManager::active(&ao) && r.ssao.is_some(),
			gi: GiManager::active(&gi_settings) && r.gi.is_some(),
			world_gi: false,
			fog: VolumetricFog::active(&mochi_ecs::environment::<FogSettings>(scene.world())) && r.fog.is_some(),
			velocity: self.aa_mode.needs_velocity() || frame_gen.is_some() || effects.iter().any(|e| e.reads(INPUT_VELOCITY)),
			debug,
			hud: main && !r.hud_draw.is_empty(),
			frame_gen,
		};
		let world_gi = self.renderers.world_gi.as_mut().map_or(0, |m| {
			if !main {
				return m.share(&gpu, frame);
			}
			m.update(&gpu, &mut self.graph_pool, &mut self.material_storage, frame, scene, cam_transform.translation, &gi_settings)
		});
		let inputs = FrameGraphInputs { world_gi: main && world_gi != 0, ..inputs };
		let (velocity, volumetric) = (inputs.velocity, inputs.fog);
		let (graph, handles) = build_frame_graph(&inputs);
		let graph = graph.compile(&gpu, &mut self.graph_pool, frame);

		let id = |h| graph.texture(h).map_or(0, GraphTexture::descriptor_id);
		let mut ssao_data = handles.ssao.map_or([0; 4], |(depth, ao)| [id(ao), 1, id(depth), 0]);
		ssao_data[3] = handles.gi.map_or(0, |gi| id(gi) + 1);
		let (curr_vp, curr_jitter) = self.frame_buffers[frame].update(
			alloc,
			uploader,
			scene,
			cam_transform,
			camera,
			aspect,
			time,
			delta_time,
			grid_addr,
			pt_index_addr,
			spot_index_addr,
			render_w,
			render_h,
			shadows.cascade_view_proj,
			CASCADE_SPLIT_DEPTHS,
			shadows.cascade_shadow_ids,
			shadows.spot_view_proj,
			shadows.spot_ids,
			shadows.point_view_proj,
			shadows.point_ids,
			jitter,
			mip_bias,
			self.prev_view_proj,
			self.prev_jitter,
			ibl_ids,
			ibl_params,
			ssao_data,
			handles.fog.map_or(0, id),
			world_gi,
		);
		self.prev_view_proj = Some(curr_vp);
		self.prev_jitter = curr_jitter;

		let camera_frustum = crate::queue::Frustum::from_view_proj(&curr_vp);
		let r = &mut self.renderers;
		if let Some(sprites) = &mut r.sprite_renderer {
			sprites.upload(alloc, uploader, frame, scene, &camera.view_matrix(cam_transform), &camera_frustum);
		}
		if volumetric && let Some(fog) = &mut r.fog {
			fog.upload(alloc, uploader, frame, scene, cam_transform.translation, &camera_frustum, time);
		}
		// Shadow casters are not culled by the camera: off-screen casters still cast shadows.
		r.shadow_queue
			.extract_from_scene(scene, PassKind::ShadowCaster, cam_transform.translation, None, &mut self.material_storage, &self.skins);
		r.render_queue.extract_from_scene(
			scene,
			PassKind::ForwardLit,
			cam_transform.translation,
			Some(&camera_frustum),
			&mut self.material_storage,
			&self.skins,
		);
		r.render_queue.find_moved(velocity, &self.skins);
		self.material_storage.update_gpu(alloc, uploader);
		if let Some(sm) = &r.shadow_manager {
			for view_proj in sm.shadow_view_projs() {
				r.shadow_queue.add_culled_view(&view_proj);
			}
		}
		r.shadow_queue.upload_instances(alloc, uploader, frame);
		r.render_queue.upload_instances(alloc, uploader, frame);

		let cmd = self.cmd_buffers[frame_slot].as_mut();
		let mut state = PassState {
			r: &mut self.renderers,
			addresses: FrameAddresses { scene: self.frame_buffers[frame].address(), materials: self.material_storage.buffer_address() },
			view_proj: curr_vp,
			slot: frame,
		};
		let profiler = &mut self.gpu_profiler;
		graph.execute(cmd, &gpu, &mut self.graph_pool, &mut state, |cmd, name| {
			if main {
				profiler.mark(cmd, name);
			}
		});
	}

	/// Places the shadow maps of the shadow-casting lights for this camera.
	fn update_shadow_views(&mut self, scene: &Scene, camera: &Camera, cam_transform: &LocalTransform, aspect: f32) -> ShadowViews {
		let identity = mochi_math::Mat4x4::IDENTITY.to_array();
		let mut views = ShadowViews {
			cascade_view_proj: [[identity; 4]; MAX_DIRECTIONAL_LIGHTS],
			spot_view_proj: [identity; MAX_SHADOW_CASTING_SPOT_LIGHTS],
			point_view_proj: [[identity; 6]; MAX_SHADOW_CASTING_POINT_LIGHTS],
			..Default::default()
		};
		let Some(sm) = &mut self.renderers.shadow_manager else {
			return views;
		};
		let gpu = Arc::clone(&self.gpu);
		let (device, alloc) = (gpu.device.as_ref(), gpu.allocator.as_ref());

		for (light_idx, (_e, (t, light))) in
			scene.world().query::<(&LocalTransform, &DirectionalLight)>().without::<&mochi_ecs::InactiveInHierarchy>().iter().take(MAX_DIRECTIONAL_LIGHTS).enumerate()
		{
			if light.cast_shadows {
				let dir = t.rotation * light.direction;
				sm.ensure_cascade_set(device, alloc, light_idx).ok();
				sm.update_cascades(light_idx, camera, cam_transform, aspect, dir);
				views.cascade_view_proj[light_idx] = sm.cascade_view_proj(light_idx);
				views.cascade_shadow_ids[light_idx] = sm.cascade_shadow_ids(light_idx);
			}
		}

		let mut spot_slot = 0;
		for (_e, (t, g, light)) in scene.world().query::<(&LocalTransform, Option<&WorldTransform>, &SpotLight)>().without::<&mochi_ecs::InactiveInHierarchy>().iter() {
			if light.cast_shadows && spot_slot < MAX_SHADOW_CASTING_SPOT_LIGHTS {
				let (pos, dir) = crate::frame::light_pose(t, g);
				sm.ensure_spot_shadow_set(device, alloc, spot_slot).ok();
				sm.update_spot_shadow(spot_slot, pos, dir, light.outer_cone_angle_deg, light.radius);
				views.spot_view_proj[spot_slot] = sm.spot_shadow_view_proj(spot_slot);
				views.spot_ids[spot_slot] = sm.spot_shadow_id(spot_slot);
				spot_slot += 1;
			}
		}
		sm.active_spot_count = spot_slot;

		let mut pt_slot = 0;
		for (_e, (t, g, light)) in scene.world().query::<(&LocalTransform, Option<&WorldTransform>, &PointLight)>().without::<&mochi_ecs::InactiveInHierarchy>().iter() {
			if light.cast_shadows && pt_slot < MAX_SHADOW_CASTING_POINT_LIGHTS {
				let (pos, _) = crate::frame::light_pose(t, g);
				sm.ensure_point_shadow_set(device, alloc, pt_slot).ok();
				sm.update_point_shadow(pt_slot, pos, light.radius);
				views.point_view_proj[pt_slot] = sm.point_shadow_view_projs(pt_slot);
				views.point_ids[pt_slot] = sm.point_shadow_ids(pt_slot);
				pt_slot += 1;
			}
		}
		sm.active_point_count = pt_slot;
		views
	}

	#[allow(clippy::too_many_arguments)]
	fn record_scene_packets_with_sky(
		pass: &mut dyn rhi::RecordGraphics,
		width: u32,
		height: u32,
		render_queue: &RenderQueue,
		frame: FrameAddresses,
		environment: Option<&EnvironmentManager>,
		sky: &SkySettings,
	) {
		pass.set_viewport_and_scissor(width, height);

		let mut bound = None;
		for batch in render_queue.batches.iter().filter(|b| !render_queue.batch_packet(b).is_transparent()) {
			Self::draw_batch(pass, render_queue, batch, frame, &mut bound);
		}

		// Depth LessOrEqual at z = 1: after the opaque pass for early-Z, before transparents so they blend over it.
		if let Some(env) = environment {
			env.record_skybox(pass, width, height, frame.scene, sky);
		}

		let mut bound = None;
		for batch in render_queue.batches.iter().filter(|b| render_queue.batch_packet(b).is_transparent()) {
			Self::draw_batch(pass, render_queue, batch, frame, &mut bound);
		}
	}

	fn draw_batch(
		pass: &mut dyn rhi::RecordGraphics,
		render_queue: &RenderQueue,
		batch: &crate::DrawBatch,
		frame: FrameAddresses,
		currently_bound_pipeline_id: &mut Option<u32>,
	) {
		let packet = render_queue.batch_packet(batch);
		let template = packet.material.template();
		let template_id = template.id();

		// Masked packets get their own pipeline; the high bit keeps the two apart in the bound-pipeline cache.
		let bind_key = (template_id as u32) | ((packet.alpha_masked as u32) << 16);
		if *currently_bound_pipeline_id != Some(bind_key) {
			let pipeline = if packet.alpha_masked { Some(template.masked_forward_pipeline()) } else { template.pipeline(PassKind::ForwardLit) };
			if let Some(pipeline) = pipeline {
				pass.bind_pipeline(pipeline.as_ref());
				*currently_bound_pipeline_id = Some(bind_key);
			}
		}

		let pc = render_queue.object_constants(batch, frame, frame.camera_view());
		pass.push_constant(rhi::ShaderStage::Vertex | rhi::ShaderStage::Pixel, 0, &pc);
		packet.record_draw(pass, batch.count);
	}
}

fn record_shadow_maps(cmd: &mut dyn rhi::Command, r: &Renderers, frame: FrameAddresses, slot: usize) {
	let Some(sm) = &r.shadow_manager else { return };
	let queue = &r.shadow_queue;
	let draw = |pass: &mut dyn rhi::RecordGraphics, view: usize, view_proj: [f32; 16]| {
		let view_addr = queue.view_address(view);
		record_depth(pass, queue, queue.view_batches(view).iter(), PassKind::ShadowCaster, sm.pipeline.as_ref(), frame, (view_proj, view_addr));
		if let Some(sprites) = &r.sprite_renderer {
			sprites.record_casters(pass, slot, view_proj);
		}
	};
	let signature = |view: usize, view_proj: &[f32; 16]| {
		let sprites = r.sprite_renderer.as_ref().map_or(0, |s| s.caster_signature(view_proj));
		queue.view_signature(view, view_proj).map(|s| s ^ sprites)
	};
	let mut shadow_view = 0usize;
	for set in sm.cascade_sets.iter().flatten() {
		for cascade in set.cascades.iter().take(CASCADE_COUNT) {
			cmd.record_graphics(cascade.render_target.as_ref(), |pass| {
				pass.set_viewport_and_scissor(SHADOW_MAP_SIZE, SHADOW_MAP_SIZE);
				draw(pass, shadow_view, cascade.view_proj);
			});
			shadow_view += 1;
		}
	}

	for spot in sm.spot_shadow_sets.iter().take(sm.active_spot_count).flatten() {
		if spot.needs_redraw(signature(shadow_view, &spot.view_proj)) {
			cmd.record_graphics(spot.render_target.as_ref(), |pass| {
				pass.set_viewport_and_scissor(SPOT_SHADOW_MAP_SIZE, SPOT_SHADOW_MAP_SIZE);
				draw(pass, shadow_view, spot.view_proj);
			});
		}
		shadow_view += 1;
	}

	for point in sm.point_shadow_sets.iter().take(sm.active_point_count).flatten() {
		for face in &point.faces {
			if face.needs_redraw(signature(shadow_view, &face.view_proj)) {
				cmd.record_graphics(face.render_target.as_ref(), |pass| {
					pass.set_viewport_and_scissor(POINT_SHADOW_MAP_SIZE, POINT_SHADOW_MAP_SIZE);
					draw(pass, shadow_view, face.view_proj);
				});
			}
			shadow_view += 1;
		}
	}
}

/// Adds the passes of the nodes at `stage`; returns the image after them.
#[allow(clippy::too_many_arguments)]
fn add_nodes<'g, 's>(
	g: &mut FrameGraph<'g, 's>,
	i: &FrameGraphInputs<'g>,
	stage: NodeStage,
	mut color: Handle,
	(width, height, format): (u32, u32, Format),
	depth: Handle,
	velocity: Option<Handle>,
) -> Handle {
	for (_, node) in i.nodes.iter().filter(|(s, _)| *s == stage) {
		let frame = NodeFrame {
			scene: i.scene,
			color,
			width,
			height,
			format,
			depth,
			velocity,
			time: i.time,
			delta_time: i.delta_time,
		};
		let out = node.add_passes(&mut NodeGraph::new(g), &frame);
		if stage != NodeStage::Output {
			color = out;
		}
	}
	color
}

/// The frame as render graph passes, in order. Passes whose output nothing uses are skipped by the graph.
fn build_frame_graph<'g, 's>(i: &FrameGraphInputs<'g>) -> (FrameGraph<'g, 's>, FrameHandles) {
	let mut g = FrameGraph::new();
	let (w, h) = (i.targets.width, i.targets.height);
	let (rw, rh) = (i.render_w, i.render_h);
	let (ao_settings, sky, scene) = (i.ao, i.sky, i.scene);

	let output = g.import_target("output", i.targets.color);
	let shadow_maps = g.marker("shadow maps");
	let light_clusters = g.marker("light clusters");
	let environment = g.marker("environment");
	let exposure = g.marker("exposure");

	let color = g.texture("scene color", TextureDesc::new(rw, rh, HDR_COLOR_FORMAT));
	let depth = g.texture("scene depth", TextureDesc::new(rw, rh, i.targets.depth_format));
	let msaa = (i.samples != rhi::MsaaSamples::Off).then(|| {
		(
			g.texture("scene color (msaa)", TextureDesc::new(rw, rh, HDR_COLOR_FORMAT).samples(i.samples)),
			g.texture("scene depth (msaa)", TextureDesc::new(rw, rh, i.targets.depth_format).samples(i.samples)),
		)
	});

	g.add_pass("shadows", |p| {
		p.write(shadow_maps);
	}, |ctx, s| record_shadow_maps(ctx.cmd, s.r, s.addresses, s.slot));

	let (inv_proj, near, far, orthographic) = (i.inv_proj, i.near, i.far, i.orthographic);
	g.add_pass("light clusters", |p| {
		p.write(light_clusters);
	}, move |ctx, s| {
		if let Some(cm) = &mut s.r.cluster_manager {
			cm.update_camera(ctx.cmd, s.slot, inv_proj, near, far, orthographic);
			cm.cull_lights(ctx.cmd, s.addresses.scene, s.slot);
		}
	});

	// BRDF LUT once, sky/IBL cubemaps when the sky or sun changes.
	g.add_pass("environment", |p| {
		p.write(environment);
	}, move |ctx, s| {
		if let Some(env) = &mut s.r.environment {
			env.bake_if_needed(ctx.cmd, ctx.res.device(), scene);
		}
	});

	g.add_pass("depth prepass", |p| {
		p.write(depth);
		if let Some((_, msaa_depth)) = msaa {
			p.write(msaa_depth);
		}
	}, move |ctx, s| {
		if let Some(prepass) = &mut s.r.depth_prepass {
			let msaa_depth = msaa.map(|(_, d)| ctx.res.texture(d));
			prepass.record(ctx.res.gpu.pipeline_manager.as_ref(), ctx.cmd, ctx.res.device(), ctx.res.texture(depth), msaa_depth, &s.r.render_queue, s.view_proj, s.addresses);
		}
	});

	let (half_w, half_h) = SsaoManager::extent(rw, rh);
	let half_depth = (i.ssao || i.gi).then(|| g.texture("half depth", TextureDesc::new(half_w, half_h, Format::Depth32f)));
	if let Some(half_depth) = half_depth {
		g.add_pass("half depth", |p| {
			p.read(depth).write(half_depth);
		}, move |ctx, s| {
			if let Some(m) = &s.r.ssao {
				m.record_half_depth(ctx.cmd, ctx.res.device(), ctx.res.texture(half_depth), ctx.res.texture(depth).descriptor_id());
			}
		});
	}

	let ssao = half_depth.filter(|_| i.ssao).map(|half_depth| {
		let mut ao = |name| g.texture(name, TextureDesc::new(half_w, half_h, Format::Norm8U));
		let (raw, blur_h, ao) = (ao("ssao raw"), ao("ssao blur"), ao("ssao"));
		g.add_pass("ssao", |p| {
			p.read(half_depth).write(raw).write(blur_h).write(ao);
		}, move |ctx, s| {
			if let Some(m) = &s.r.ssao {
				let textures = SsaoTextures { depth: ctx.res.texture(half_depth), raw: ctx.res.texture(raw), blur_h: ctx.res.texture(blur_h), ao: ctx.res.texture(ao) };
				m.record(ctx.cmd, ctx.res.device(), textures, s.addresses.scene, &ao_settings);
			}
		});
		(half_depth, ao)
	});

	let world_gi = g.marker("world gi");
	if i.world_gi {
		g.add_pass("world gi", |p| {
			p.read(environment).write(world_gi);
		}, |ctx, s| {
			if let Some(m) = &mut s.r.world_gi {
				m.record(ctx.cmd, s.addresses.scene, s.addresses.materials);
			}
		});
	}

	let particles = g.marker("particles");
	g.add_pass("particle simulation", |p| {
		p.read(world_gi).read(environment).read(depth).write(particles);
	}, move |ctx, s| {
		if let Some(pr) = &s.r.particle_renderer {
			pr.simulate(ctx.cmd, ctx.res.texture(depth).descriptor_id(), s.addresses.scene);
		}
	});

	// The lit image of this frame, for the next one, and the indirect light.
	let gi = half_depth.filter(|_| i.gi).map(|half_depth| {
		let desc = TextureDesc::new(half_w, half_h, HDR_COLOR_FORMAT);
		let (last_light, light) = g.history("gi light", desc);
		let (last_traced, traced) = g.history("gi", desc);
		let (half, out) = (g.texture("gi blur", desc), g.texture("gi blurred", desc));
		let (settings, frame) = (i.gi_settings, i.frame_index as u32);
		g.add_pass("global illumination", |p| {
			p.read(world_gi).read(environment).read(half_depth).read(last_light).read(last_traced).write(traced).write(half).write(out);
		}, move |ctx, s| {
			if let Some(m) = &s.r.gi {
				let device = ctx.res.device();
				let inputs = GiInputs { depth: ctx.res.texture(half_depth), light: ctx.res.texture(last_light), history: ctx.res.texture(last_traced) };
				let traced = ctx.res.texture(traced);
				m.record_trace(ctx.cmd, device, inputs, traced, s.addresses.scene, frame, &settings);
				m.record_blur(ctx.cmd, device, traced, ctx.res.texture(half), ctx.res.texture(out), &settings);
			}
		});
		(light, out)
	});

	let fog = i.fog.then(|| {
		let (last, cells) = g.history("fog cells", VolumetricFog::texture_desc());
		let out = g.texture("volumetric fog", VolumetricFog::texture_desc());
		let frame = i.frame_index as u32;
		g.add_pass("volumetric fog", |p| {
			p.read(world_gi).read(shadow_maps).read(light_clusters).read(environment).read(depth).read(last).write(cells).write(out);
		}, move |ctx, s| {
			if let Some(m) = &s.r.fog {
				m.record(ctx.cmd, s.slot, s.addresses.scene, frame, ctx.res.texture(depth), ctx.res.texture(last), ctx.res.texture(cells), ctx.res.texture(out));
			}
		});
		out
	});

	let clear_color = i.clear_color;
	g.add_pass("forward", |p| {
		p.read(world_gi).read(shadow_maps).read(light_clusters).read(environment).write(color).modify(depth);
		if let Some((_, ao)) = ssao {
			p.read(ao);
		}
		if let Some((_, gi)) = gi {
			p.read(gi);
		}
		if let Some(fog) = fog {
			p.read(fog);
		}
		if let Some((msaa_color, msaa_depth)) = msaa {
			p.write(msaa_color).modify(msaa_depth);
		}
	}, move |ctx, s| {
		let (color, depth) = (ctx.res.texture(color), ctx.res.texture(depth));
		let rt = match msaa {
			Some((msaa_color, msaa_depth)) => {
				let (msaa_color, msaa_depth) = (ctx.res.texture(msaa_color), ctx.res.texture(msaa_depth));
				RenderTargetBuilder::new(rw, rh)
					.samples(msaa_color.desc.samples)
					.colors(&[msaa_color
						.color_attachment()
						.resolve(color.image(), color.view())
						.load_op(LoadOp::Clear)
						.store_op(StoreOp::DontCare)
						.clear_color(clear_color)
						.build()])
					.depth(msaa_depth.depth_attachment().resolve(depth.image(), depth.view()).load_op(LoadOp::Load).store_op(StoreOp::DontCare).build())
			}
			None => RenderTargetBuilder::new(rw, rh)
				.colors(&[color.color_attachment().load_op(LoadOp::Clear).store_op(StoreOp::Store).clear_color(clear_color).build()])
				.depth(depth.depth_attachment().load_op(LoadOp::Load).store_op(StoreOp::Store).build()),
		}
		.build(ctx.res.device());
		let r = &*s.r;
		ctx.cmd.record_graphics(rt.as_ref(), |pass| {
			RenderingSystem::record_scene_packets_with_sky(pass, rw, rh, &r.render_queue, s.addresses, r.environment.as_ref(), sky);
		});
	});

	g.add_pass("sprites", |p| {
		p.modify(color).read(depth);
		if let Some(fog) = fog {
			p.read(fog);
		}
	}, move |ctx, s| {
		if let Some(sprites) = &s.r.sprite_renderer {
			sprites.record(ctx.cmd, ctx.res.device(), s.slot, ctx.res.texture(color), ctx.res.texture(depth).descriptor_id(), s.addresses.scene);
		}
	});

	g.add_pass("particles", |p| {
		p.read(particles).modify(color).read(depth);
		if let Some(fog) = fog {
			p.read(fog);
		}
	}, move |ctx, s| {
		if let Some(pr) = &s.r.particle_renderer {
			pr.record(ctx.cmd, ctx.res.device(), ctx.res.texture(color), ctx.res.texture(depth).descriptor_id(), s.addresses.scene);
		}
	});

	if let Some((light, _)) = gi {
		g.add_pass("gi light", |p| {
			p.read(color).write(light);
		}, move |ctx, s| {
			if let Some(m) = &s.r.gi {
				m.record_keep_light(ctx.cmd, ctx.res.device(), ctx.res.texture(color), ctx.res.texture(light));
			}
		});
	}

	if i.world_gi && i.gi_settings.show_cells {
		g.add_pass("gi cells", |p| {
			p.read(world_gi).read(environment).modify(color);
		}, move |ctx, s| {
			if let Some(m) = &mut s.r.world_gi {
				m.record_debug(ctx.cmd, ctx.res.gpu, ctx.res.texture(color), s.addresses.scene);
			}
		});
	}

	let velocity = i.velocity.then(|| g.texture("velocity", TextureDesc::new(rw, rh, Format::V2Float16)));
	if let Some(velocity) = velocity {
		g.add_pass("velocity", |p| {
			p.read(depth).write(velocity);
		}, move |ctx, s| {
			let Some(vm) = &s.r.velocity_manager else { return };
			let rt = ctx.res.texture(velocity).render_target(ctx.res.device(), Some([0.0; 4]));
			let pc = VelocityPushConstants { scene_addr: s.addresses.scene, depth_tex_id: ctx.res.texture(depth).descriptor_id(), _pad: 0 };
			ctx.cmd.record_graphics(rt.as_ref(), |pass| {
				pass.set_viewport_and_scissor(rw, rh);
				pass.bind_pipeline(vm.pipeline.as_ref());
				pass.push_constant(ShaderStage::Pixel, 0, &pc);
				pass.draw(3, 1, 0, 0);
				vm.record_objects(pass, &s.r.render_queue, pc.scene_addr, pc.depth_tex_id);
			});
		});
	}
	let read_velocity = |p: &mut crate::graph::PassBuilder| {
		if let Some(v) = velocity {
			p.read(v);
		}
	};

	let mut exports = std::collections::HashMap::new();
	let effect_inputs = |color, width, height, target| EffectInputs {
		color,
		width,
		height,
		depth,
		velocity,
		exposure_marker: exposure,
		exposure: i.exposure.exposure.max(0.0),
		target,
		ldr_format: i.output_format,
		time: i.time,
		delta_time: i.delta_time,
		frame: i.frame_index as u32,
	};
	let color = add_effects(&mut g, i.effects, PostStage::Scene, &effect_inputs(color, rw, rh, None), &mut exports);
	let color = add_nodes(&mut g, i, NodeStage::Scene, color, (rw, rh, HDR_COLOR_FORMAT), depth, velocity);

	// Temporal AA and upscaling run in linear HDR.
	let (mut hdr, mut hdr_w, mut hdr_h) = (color, rw, rh);
	if i.aa_mode.is_taa() {
		let (previous, current) = g.history("taa", TextureDesc::new(w, h, HDR_COLOR_FORMAT));
		g.add_pass("taa", |p| {
			p.read(color).read(depth).read(previous).write(current);
			read_velocity(p);
		}, move |ctx, s| {
			let Some(taa) = &s.r.taa_manager else { return };
			let rt = ctx.res.texture(current).render_target(ctx.res.device(), Some([0.0; 4]));
			let pc = TaaPushConstants {
				rt_metrics: metrics(w, h),
				color_tex_id: ctx.res.texture(color).descriptor_id(),
				history_tex_id: ctx.res.texture(previous).descriptor_id(),
				velocity_tex_id: ctx.res.descriptor_id(velocity),
				depth_tex_id: ctx.res.texture(depth).descriptor_id(),
				has_history: u32::from(ctx.res.has_history(previous)),
				blend_factor: taa.blend_factor,
				_pad: 0.0,
			};
			fullscreen(ctx.cmd, rt.as_ref(), w, h, taa.resolve_pipeline.as_ref(), ShaderStage::Pixel, &pc);
		});
		(hdr, hdr_w, hdr_h) = (current, w, h);
	} else if i.aa_mode.is_fsr() {
		let (previous, current) = g.history("fsr", TextureDesc::new(w, h, HDR_COLOR_FORMAT));
		let jitter = i.jitter;
		g.add_pass("fsr upscale", |p| {
			p.read(color).read(depth).read(previous).write(current);
			read_velocity(p);
		}, move |ctx, s| {
			let Some(fsr) = &s.r.fsr_manager else { return };
			let rt = ctx.res.texture(current).render_target(ctx.res.device(), Some([0.0; 4]));
			let jitter_ndc_x = if jitter.0 != 0.0 { 2.0 * jitter.0 / rw as f32 } else { 0.0 };
			let jitter_ndc_y = if jitter.1 != 0.0 { -2.0 * jitter.1 / rh as f32 } else { 0.0 };
			let pc = Fsr3UpscalePushConstants {
				render_metrics: metrics(rw, rh),
				display_metrics: metrics(w, h),
				jitter: [jitter_ndc_x, jitter_ndc_y, jitter.0, jitter.1],
				color_tex_id: ctx.res.texture(color).descriptor_id(),
				velocity_tex_id: ctx.res.descriptor_id(velocity),
				depth_tex_id: ctx.res.texture(depth).descriptor_id(),
				history_tex_id: ctx.res.texture(previous).descriptor_id(),
				has_history: u32::from(ctx.res.has_history(previous)),
				blend_factor: fsr.blend_factor,
				_pad0: 0.0,
				_pad1: 0.0,
			};
			fullscreen(ctx.cmd, rt.as_ref(), w, h, fsr.upscale_pipeline.as_ref(), ShaderStage::Pixel, &pc);
		});
		(hdr, hdr_w, hdr_h) = (current, w, h);
	}

	hdr = add_effects(&mut g, i.effects, PostStage::Hdr, &effect_inputs(hdr, hdr_w, hdr_h, None), &mut exports);
	let hdr = add_nodes(&mut g, i, NodeStage::Hdr, hdr, (hdr_w, hdr_h, HDR_COLOR_FORMAT), depth, velocity);

	let (src, delta_time, exposure_settings) = (hdr, i.delta_time, i.exposure);
	g.add_pass("auto exposure", |p| {
		p.read(src).write(exposure);
	}, move |ctx, s| {
		if let Some(post) = &mut s.r.post_process {
			post.record_auto_exposure(ctx.cmd, ctx.res.texture(src).descriptor_id(), hdr_w, hdr_h, delta_time, &exposure_settings);
		}
	});

	let aa = i.aa_mode;
	let has_nodes = |stage| i.nodes.iter().any(|(s, _)| *s == stage);
	let needs_ldr =
		aa.is_fxaa() || aa.is_smaa() || aa.is_taa() || aa.is_fsr() || i.debug || has_nodes(NodeStage::Ldr)
		|| i.effects.iter().any(|e| e.stage() == PostStage::Ldr);
	let target = (!needs_ldr).then_some(output);
	let tonemapped = add_effects(&mut g, i.effects, PostStage::Tonemap, &effect_inputs(hdr, w, h, target), &mut exports);
	// Without a tonemapping effect (or one that ends elsewhere) the image is copied as it is.
	let ldr = if tonemapped == hdr || (target.is_some() && tonemapped != output) {
		let dst = target.unwrap_or_else(|| g.texture("ldr", TextureDesc::new(w, h, i.output_format)));
		g.add_pass("copy to ldr", |p| {
			p.read(tonemapped).write(dst);
		}, move |ctx, s| {
			if let Some(post) = &s.r.post_process {
				let id = ctx.res.texture(tonemapped).descriptor_id();
				match target {
					Some(t) => post.record_blit(ctx.cmd, ctx.res.target(t), w, h, id),
					None => post.record_blit(ctx.cmd, ctx.res.texture(dst).render_target(ctx.res.device(), None).as_ref(), w, h, id),
				}
			}
		});
		dst
	} else {
		tonemapped
	};
	if needs_ldr {
		let ldr = add_effects(&mut g, i.effects, PostStage::Ldr, &effect_inputs(ldr, w, h, None), &mut exports);
		let ldr = add_nodes(&mut g, i, NodeStage::Ldr, ldr, (w, h, i.output_format), depth, velocity);

		// Grid, gizmos and billboards go on the LDR image so they are not bloomed or tonemapped.
		if i.debug {
			let with_depth = (rw, rh) == (w, h);
			g.add_pass("debug overlay", |p| {
				p.modify(ldr);
				if with_depth {
					p.read(depth);
				}
			}, move |ctx, s| {
				let Some(dr) = &s.r.debug_renderer else { return };
				let mut rt = RenderTargetBuilder::new(w, h)
					.colors(&[ctx.res.texture(ldr).color_attachment().load_op(LoadOp::Load).store_op(StoreOp::Store).build()]);
				if with_depth {
					rt = rt.depth(ctx.res.texture(depth).depth_attachment().load_op(LoadOp::Load).store_op(StoreOp::Store).build());
				}
				let rt = rt.build(ctx.res.device());
				let (scene_addr, slot, grid) = (s.addresses.scene, s.slot, s.r.debug_draw.draw_grid);
				ctx.cmd.record_graphics(rt.as_ref(), |pass| dr.record(pass, w, h, scene_addr, slot, grid));
			});
		}

		add_output_aa(&mut g, i, ldr, velocity, output);
	}

	add_nodes(&mut g, i, NodeStage::Output, output, (w, h, i.output_format), depth, velocity);

	let present = match i.targets.present {
		Some(target) => g.import_target("swapchain", target),
		None => output,
	};
	if let Some(fg) = i.frame_gen {
		g.add_pass("frame generation", |p| {
			p.read(output).read(depth).write(present);
			read_velocity(p);
		}, move |ctx, s| {
			let Some(fgm) = &s.r.frame_gen_manager else { return };
			let rt = ctx.res.target(present).without_depth().clear_color(fg.clear_color);
			if fg.has_history {
				let pc = Fsr3FrameGenPushConstants {
					display_metrics: metrics(w, h),
					prev_color_tex_id: fg.prev_color_id,
					curr_color_tex_id: fg.curr_color_id,
					velocity_tex_id: ctx.res.descriptor_id(velocity),
					depth_tex_id: ctx.res.texture(depth).descriptor_id(),
					interpolation_factor: fgm.interpolation_factor,
					disocclusion_threshold: fgm.disocclusion_threshold,
					has_history: 1,
					_pad0: 0.0,
				};
				fullscreen(ctx.cmd, rt.as_ref(), w, h, fgm.frame_gen_pipeline.as_ref(), ShaderStage::Pixel, &pc);
			} else {
				let pc = FullscreenBlitPushConstants { texture_id: fg.curr_color_id, to_linear: 0, _pad1: 0, _pad2: 0 };
				fullscreen(ctx.cmd, rt.as_ref(), w, h, fgm.blit_pipeline.as_ref(), ShaderStage::Pixel, &pc);
			}
		});
	}

	if i.hud {
		g.add_pass("hud", |p| {
			p.modify(present);
		}, move |ctx, s| {
			if let Some(hr) = &s.r.hud_renderer {
				let rt = ctx.res.target(present).preserve_color();
				let slot = s.slot;
				ctx.cmd.record_graphics(rt.as_ref(), |pass| hr.record(pass, w, h, slot));
			}
		});
	}

	(g, FrameHandles { ssao, gi: gi.map(|(_, out)| out), fog })
}

/// A fullscreen pass from the LDR image to the output: (cmd, renderers, mode, LDR texture id, target, width, height).
type OutputPass = fn(&mut dyn rhi::Command, &Renderers, AntiAliasingMode, u32, &dyn rhi::RenderTarget, u32, u32);

/// The pass from the tonemapped image to `output`: post-tonemap anti-aliasing, TAA/FSR sharpening, or a copy.
fn add_output_aa<'g, 's>(g: &mut FrameGraph<'g, 's>, i: &FrameGraphInputs<'g>, ldr: Handle, velocity: Option<Handle>, output: Handle) {
	let (w, h) = (i.targets.width, i.targets.height);
	let aa = i.aa_mode;
	let fullscreen_out = |g: &mut FrameGraph<'g, 's>, name: &str, record: OutputPass| {
		g.add_pass(name, |p| {
			p.read(ldr).write(output);
		}, move |ctx, s| {
			let rt = output_target(ctx, output);
			let ldr_id = ctx.res.texture(ldr).descriptor_id();
			record(ctx.cmd, s.r, aa, ldr_id, rt.as_ref(), w, h);
		});
	};

	if aa.is_fxaa() {
		fullscreen_out(g, "fxaa", |cmd, r, _, ldr_id, rt, w, h| {
			if let Some(pipeline) = &r.fxaa_pipeline {
				let pc = FxaaPushConstants { texture_id: ldr_id, texel_w: 1.0 / w as f32, texel_h: 1.0 / h as f32, _pad: 0.0 };
				fullscreen(cmd, rt, w, h, pipeline.as_ref(), ShaderStage::Pixel, &pc);
			}
		});
	} else if aa.is_smaa() {
		let edges = g.texture("smaa edges", TextureDesc::new(w, h, Format::V2Norm8U));
		let weights = g.texture("smaa weights", TextureDesc::new(w, h, Format::V4Norm8U));
		let stages = ShaderStage::Vertex | ShaderStage::Pixel;
		g.add_pass("smaa edges", |p| {
			p.read(ldr).write(edges);
		}, move |ctx, s| {
			let Some(smaa) = &s.r.smaa_manager else { return };
			let rt = ctx.res.texture(edges).render_target(ctx.res.device(), Some([0.0; 4]));
			let pc = SmaaEdgePushConstants { rt_metrics: metrics(w, h), color_tex_id: ctx.res.texture(ldr).descriptor_id(), _pad0: 0, _pad1: 0, _pad2: 0 };
			fullscreen(ctx.cmd, rt.as_ref(), w, h, smaa.edge_pipeline.as_ref(), stages, &pc);
		});
		let frame_index = i.frame_index;
		g.add_pass("smaa weights", |p| {
			p.read(edges).write(weights);
		}, move |ctx, s| {
			let Some(smaa) = &s.r.smaa_manager else { return };
			let rt = ctx.res.texture(weights).render_target(ctx.res.device(), Some([0.0; 4]));
			let subsample_indices = match aa {
				AntiAliasingMode::SmaaT2x | AntiAliasingMode::Smaa4x if frame_index % 2 == 0 => [1.0, 1.0, 1.0, 0.0],
				AntiAliasingMode::SmaaT2x | AntiAliasingMode::Smaa4x => [2.0, 2.0, 2.0, 0.0],
				_ => [0.0; 4],
			};
			let pc = SmaaBlendPushConstants {
				rt_metrics: metrics(w, h),
				subsample_indices,
				edges_tex_id: ctx.res.texture(edges).descriptor_id(),
				area_tex_id: smaa.area_descriptor_id,
				search_tex_id: smaa.search_descriptor_id,
				_pad: 0,
			};
			fullscreen(ctx.cmd, rt.as_ref(), w, h, smaa.blend_pipeline.as_ref(), stages, &pc);
		});
		if aa.needs_history() {
			let (previous, current) = g.history("smaa", TextureDesc::new(w, h, i.output_format));
			g.add_pass("smaa blend", |p| {
				p.read(ldr).read(weights).write(current);
				if let Some(v) = velocity {
					p.read(v);
				}
			}, move |ctx, s| {
				let Some(smaa) = &s.r.smaa_manager else { return };
				let rt = ctx.res.texture(current).render_target(ctx.res.device(), Some([0.0; 4]));
				let pc = SmaaNeighborPushConstants {
					rt_metrics: metrics(w, h),
					color_tex_id: ctx.res.texture(ldr).descriptor_id(),
					blend_tex_id: ctx.res.texture(weights).descriptor_id(),
					velocity_tex_id: ctx.res.descriptor_id(velocity),
					_pad: 0,
				};
				fullscreen(ctx.cmd, rt.as_ref(), w, h, smaa.neighbor_reproject_pipeline.as_ref(), stages, &pc);
			});
			g.add_pass("smaa resolve", |p| {
				p.read(current).read(previous).write(output);
				if let Some(v) = velocity {
					p.read(v);
				}
			}, move |ctx, s| {
				let Some(smaa) = &s.r.smaa_manager else { return };
				let rt = output_target(ctx, output);
				let pc = SmaaResolvePushConstants {
					rt_metrics: metrics(w, h),
					current_color_tex_id: ctx.res.texture(current).descriptor_id(),
					previous_color_tex_id: ctx.res.texture(previous).descriptor_id(),
					velocity_tex_id: ctx.res.descriptor_id(velocity),
					has_history: u32::from(ctx.res.has_history(previous)),
				};
				fullscreen(ctx.cmd, rt.as_ref(), w, h, smaa.resolve_pipeline.as_ref(), ShaderStage::Pixel, &pc);
			});
		} else {
			g.add_pass("smaa blend", |p| {
				p.read(ldr).read(weights).write(output);
			}, move |ctx, s| {
				let Some(smaa) = &s.r.smaa_manager else { return };
				let rt = output_target(ctx, output);
				let pc = SmaaNeighborPushConstants {
					rt_metrics: metrics(w, h),
					color_tex_id: ctx.res.texture(ldr).descriptor_id(),
					blend_tex_id: ctx.res.texture(weights).descriptor_id(),
					velocity_tex_id: 0,
					_pad: 0,
				};
				fullscreen(ctx.cmd, rt.as_ref(), w, h, smaa.neighbor_pipeline.as_ref(), stages, &pc);
			});
		}
	} else if aa.is_taa() {
		fullscreen_out(g, "taa sharpen", |cmd, r, _, ldr_id, rt, w, h| {
			if let Some(taa) = &r.taa_manager {
				let pc = TaaSharpenPushConstants { rt_metrics: metrics(w, h), texture_id: ldr_id, sharpness: taa.sharpness, _pad0: 0.0, _pad1: 0.0 };
				fullscreen(cmd, rt, w, h, taa.sharpen_pipeline.as_ref(), ShaderStage::Pixel, &pc);
			}
		});
	} else if aa.is_fsr() {
		fullscreen_out(g, "fsr sharpen", |cmd, r, aa, ldr_id, rt, w, h| {
			if let Some(fsr) = &r.fsr_manager {
				let sharpness = match aa {
					AntiAliasingMode::FsrNativeAa => 0.25,
					AntiAliasingMode::FsrQuality => 0.35,
					AntiAliasingMode::FsrBalanced => 0.40,
					AntiAliasingMode::FsrPerformance => 0.45,
					AntiAliasingMode::FsrUltraPerformance => 0.55,
					_ => fsr.sharpness,
				};
				let pc = FsrRcasPushConstants { rt_metrics: metrics(w, h), texture_id: ldr_id, sharpness, _pad0: 0.0, _pad1: 0.0 };
				fullscreen(cmd, rt, w, h, fsr.rcas_pipeline.as_ref(), ShaderStage::Pixel, &pc);
			}
		});
	} else {
		g.add_pass("copy to output", |p| {
			p.read(ldr).write(output);
		}, move |ctx, s| {
			if let Some(post) = &s.r.post_process {
				post.record_blit(ctx.cmd, ctx.res.target(output), w, h, ctx.res.texture(ldr).descriptor_id());
			}
		});
	}
}
