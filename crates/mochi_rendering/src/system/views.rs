// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::collections::{BTreeMap, HashMap};

use mochi_ecs::InactiveInHierarchy;
use mochi_math::{Quat, Transform, Vec3};
use mochi_rhi::{Image2, Image2Builder, ImageUsage, View2, View2Builder};
use crate::auto_exposure::ExposureState;
use crate::{SubViewport, ViewUpdate};
use super::frame_graph::{FrameTargets, FrameView, ViewSlot};
use super::*;


/// The most [`SubViewport`]s that a scene draws.
pub(crate) const MAX_SUB_VIEWPORTS: usize = 8;

/// Frames until temporal anti-aliasing, indirect light and exposure have settled.
const SETTLE_FRAMES: u32 = 24;

/// Holds linear colors, for materials. The shader's output is encoded on the way in.
const COLOR_FORMAT: Format = Format::RGBA8Srgb;


struct ViewTexture {
	image: Box<dyn Image2>,
	view: Box<dyn View2>,
	format: Format,
	descriptor_id: u32,
}

impl ViewTexture {
	/// Takes the place of `old` in the shaders.
	fn new(gpu: &rhi::GpuContext, [width, height]: [u32; 2], format: Format, old: Option<&Self>) -> Self {
		let alloc = gpu.allocator.as_ref();
		let image = Image2Builder::new(width, height, format).usage(ImageUsage::ColorAttachment | ImageUsage::Sampled).build(alloc);
		let view = View2Builder::new(image.as_ref(), format).build(alloc);
		let descriptor_id = match old {
			Some(old) => {
				gpu.device.update_texture_descriptor(old.descriptor_id, view.as_ref());
				old.descriptor_id
			}
			None => gpu.device.write_texture_descriptor(view.as_ref()),
		};
		Self { image, view, format, descriptor_id }
	}

	fn target(&self, device: &dyn rhi::Device, [width, height]: [u32; 2]) -> Box<dyn rhi::RenderTarget> {
		RenderTargetBuilder::new(width, height)
			.colors(&[ColorAttachmentBuilder::new(self.image.as_ref(), self.view.as_ref(), self.format)
				.load_op(LoadOp::Clear)
				.store_op(StoreOp::Store)
				.build()])
			.build(device)
	}
}

/// What a view remembers of its last frame.
struct ViewState {
	prev_view_proj: Option<[f32; 16]>,
	prev_jitter: [f32; 2],
	frame_index: u64,
	last_matrices: HashMap<mochi_ecs::Entity, [f32; 16]>,
	exposure: ExposureState,
}

/// The image of a [`SubViewport`].
struct ViewImage {
	size: [u32; 2],
	/// As the window shows it, for the HUD.
	shown: ViewTexture,
	color: ViewTexture,
	/// Whether there is something in it.
	filled: bool,
	state: ViewState,
	/// Frames drawn since the last redraw.
	drawn: u32,
	redraws: u32,
	/// Frames and seconds since it was last drawn.
	waited: u32,
	waited_time: f32,
}

impl ViewImage {
	fn new(gpu: &rhi::GpuContext, size: [u32; 2], format: Format) -> Self {
		Self {
			size,
			shown: ViewTexture::new(gpu, size, format, None),
			color: ViewTexture::new(gpu, size, COLOR_FORMAT, None),
			filled: false,
			state: ViewState {
				prev_view_proj: None,
				prev_jitter: [0.0; 2],
				frame_index: 0,
				last_matrices: HashMap::new(),
				exposure: ExposureState::new(gpu.allocator.as_ref()),
			},
			drawn: 0,
			redraws: 0,
			waited: 0,
			waited_time: 0.0,
		}
	}

	fn resize(&mut self, gpu: &rhi::GpuContext, size: [u32; 2], format: Format) {
		if self.size == size && self.shown.format == format {
			return;
		}
		// Materials keep the ids of the textures, so the new ones have to get the same.
		gpu.device.wait_idle();
		self.shown = ViewTexture::new(gpu, size, format, Some(&self.shown));
		self.color = ViewTexture::new(gpu, size, COLOR_FORMAT, Some(&self.color));
		(self.size, self.filled, self.drawn) = (size, false, 0);
	}

	/// Whether `view` draws in this frame.
	fn is_due(&mut self, view: &SubViewport, delta_time: f32) -> bool {
		self.waited = self.waited.saturating_add(1);
		self.waited_time += delta_time;
		if self.redraws != view.redraws() {
			(self.redraws, self.drawn) = (view.redraws(), 0);
		}
		match view.update {
			ViewUpdate::Always => !self.filled || self.waited >= view.every,
			ViewUpdate::Once => self.drawn < SETTLE_FRAMES,
			ViewUpdate::Never => false,
		}
	}
}

#[derive(Default)]
pub(super) struct Views {
	images: BTreeMap<String, ViewImage>,
	copy: Option<(Arc<dyn PipelineLayout>, Arc<dyn PipelineGraphics>)>,
	format: Option<Format>,
	warned: bool,
}

impl Views {
	/// The pass that turns an image as the window shows it into linear colors.
	fn copy_pipeline(&mut self, pipemng: &dyn rhi::PipelineManager) -> Arc<dyn PipelineGraphics> {
		let (_, pipeline) = self.copy.get_or_insert_with(|| {
			let layout = crate::compute::layout::<FullscreenBlitPushConstants>(pipemng, ShaderStage::Pixel);
			let vert = FULLSCREEN_VERT.build(pipemng).expect("fullscreen shader");
			let frag = crate::shaders::FULLSCREEN_BLIT_FRAG.build(pipemng).expect("blit shader");
			let pipeline = PipelineGraphicsBuilder::new(layout.as_ref(), vec![vert.as_ref(), frag.as_ref()])
				.color_targets(&[rhi::ColorTargetState::new(COLOR_FORMAT, BlendState::DISABLED)])
				.build(pipemng)
				.expect("view copy pipeline");
			(layout, pipeline)
		});
		Arc::clone(pipeline)
	}
}


impl RenderingSystem {
	/// The texture that shows the [`SubViewport`] called `name`, black until there is one: with linear colors, or as the
	/// window would show them.
	pub fn view_texture(&mut self, name: &str, linear: bool) -> u32 {
		let gpu = Arc::clone(&self.gpu);
		let format = self.views.format.unwrap_or(Format::V4Norm8U);
		let image = self.views.images.entry(name.to_string()).or_insert_with(|| ViewImage::new(&gpu, [8, 8], format));
		if linear { image.color.descriptor_id } else { image.shown.descriptor_id }
	}

	/// Draws the images anew that update [`ViewUpdate::Once`], for a scene that has been loaded or edited.
	pub fn redraw_sub_viewports(&mut self) {
		for image in self.views.images.values_mut() {
			image.drawn = 0;
		}
	}

	/// Records the images of the scene's [`SubViewport`]s that are due.
	pub(super) fn record_sub_viewports(&mut self, scene: &Scene, frame: usize, format: Format, time: f32, delta_time: f32) {
		self.views.format = Some(format);
		let gpu = Arc::clone(&self.gpu);
		let mut views: Vec<(SubViewport, LocalTransform, Camera)> = scene
			.world()
			.query::<(&SubViewport, &Camera, &LocalTransform, Option<&WorldTransform>)>()
			.without::<&InactiveInHierarchy>()
			.iter()
			.filter(|(_, (view, camera, ..))| camera.is_active && !view.name.is_empty())
			.map(|(_, (view, camera, local, world))| (view.clone(), world.map_or(*local, placed), *camera))
			.collect();
		views.sort_by(|a, b| a.0.name.cmp(&b.0.name));
		views.dedup_by(|a, b| a.0.name == b.0.name);
		if views.len() > MAX_SUB_VIEWPORTS {
			if !std::mem::replace(&mut self.views.warned, true) {
				mochi_warn!("Only {MAX_SUB_VIEWPORTS} of {} SubViewports are drawn", views.len());
			}
			views.truncate(MAX_SUB_VIEWPORTS);
		}

		let mut any = false;
		for (index, (view, transform, camera)) in views.iter().enumerate() {
			let size = [view.width, view.height].map(|n| n.clamp(8, 4096));
			let mut image = self.views.images.remove(&view.name).unwrap_or_else(|| ViewImage::new(&gpu, size, format));
			image.resize(&gpu, size, format);
			if image.is_due(view, delta_time) {
				let slot = frame + Self::MAX_FRAMES_IN_FLIGHT as usize * (1 + index);
				self.record_sub_viewport(scene, &view.name, &mut image, &FrameView { transform, camera }, time, ViewSlot { frame, slot, main: false });
				any = true;
			}
			self.views.images.insert(view.name.clone(), image);
		}

		let cmd = self.cmd_buffers[frame].as_mut();
		for image in self.views.images.values_mut().filter(|i| !i.filled) {
			for texture in [&image.shown, &image.color] {
				cmd.record_graphics(texture.target(gpu.device.as_ref(), image.size).as_ref(), |_| {});
			}
			image.filled = true;
		}
		if any {
			self.gpu_profiler.mark(cmd, "sub viewports");
		}
	}

	fn record_sub_viewport(&mut self, scene: &Scene, name: &str, image: &mut ViewImage, view: &FrameView<'_>, time: f32, slot: ViewSlot) {
		let gpu = Arc::clone(&self.gpu);
		let device = gpu.device.as_ref();
		let delta_time = std::mem::take(&mut image.waited_time);
		image.waited = 0;

		let aa_mode = self.aa_mode;
		if aa_mode.is_fsr() {
			self.aa_mode = AntiAliasingMode::Taa;
		}
		self.swap_view(&mut image.state);
		self.graph_pool.set_view(name);
		let shown = image.shown.target(device, image.size);
		let [width, height] = image.size;
		let targets = FrameTargets { color: shown.as_ref(), present: None, width, height, depth_format: self.pipeline_depth_format };
		self.record_view(scene, view, &targets, time, delta_time, slot);
		self.swap_view(&mut image.state);
		self.aa_mode = aa_mode;

		let pipeline = self.views.copy_pipeline(gpu.pipeline_manager.as_ref());
		let pc = FullscreenBlitPushConstants { texture_id: image.shown.descriptor_id, to_linear: 1, _pad1: 0, _pad2: 0 };
		self.cmd_buffers[slot.frame].record_graphics(image.color.target(device, image.size).as_ref(), |pass| {
			pass.set_viewport_and_scissor(width, height);
			pass.bind_pipeline(pipeline.as_ref());
			pass.push_constant(ShaderStage::Pixel, 0, &pc);
			pass.draw(3, 1, 0, 0);
		});
		image.filled = true;
		image.drawn = image.drawn.saturating_add(1);
	}

	/// Goes on with the last frame of another view, and the other way round.
	fn swap_view(&mut self, state: &mut ViewState) {
		std::mem::swap(&mut self.prev_view_proj, &mut state.prev_view_proj);
		std::mem::swap(&mut self.prev_jitter, &mut state.prev_jitter);
		std::mem::swap(&mut self.frame_index, &mut state.frame_index);
		self.renderers.render_queue.swap_last_matrices(&mut state.last_matrices);
		if let Some(post) = &mut self.renderers.post_process {
			post.swap_exposure(&mut state.exposure);
		}
	}
}


/// A camera's place in the world, without scale.
fn placed(world: &WorldTransform) -> LocalTransform {
	let r = &world.0.rows;
	let at = world.translation();
	let (up, back) = (Vec3::new(r[0].y, r[1].y, r[2].y), Vec3::new(r[0].z, r[1].z, r[2].z));
	LocalTransform(Transform { translation: at, rotation: Quat::look_at(at, at - back, up), ..Transform::from_translation(at) })
}


#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn a_camera_looks_where_its_parent_turns_it() {
		let turn = Transform { rotation: Quat::from_rotation_y(mochi_math::Rad::new(0.7)), ..Transform::from_translation(Vec3::new(1.0, 2.0, 3.0)) };
		let camera = placed(&WorldTransform::from_transform(&turn));
		let (a, b) = (camera.rotation * Vec3::new(0.0, 0.0, -1.0), turn.rotation * Vec3::new(0.0, 0.0, -1.0));
		assert!((a - b).length() < 1e-4 && (camera.translation - turn.translation).length() < 1e-5);
	}
}
