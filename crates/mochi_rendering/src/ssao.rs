// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use std::sync::Arc;
use mochi_material::BlendMode;
use mochi_math::Mat4x4;
use mochi_rhi::{
	self as rhi, BlendState, ColorAttachmentBuilder, CompareOp, DepthAttachmentBuilder, DepthStateBuilder, Format, Image2Builder, LoadOp,
	PipelineGraphics, PipelineGraphicsBuilder, PipelineLayout, PipelineLayoutBuilder, PushConstantSlot, RenderTargetBuilder, Sampler2Builder,
	SamplerAddressMode, SamplerFilter, ShaderBuilder, ShaderStage, StoreOp, VT, View2Builder,
};
use mochi_scene::PostProcessSettings;

use crate::queue::RenderQueue;
use crate::shadow::{SHADOW_VERT_SPV, ShadowPushConstants};


static FULLSCREEN_VERT_SPV: &[u8] = include_bytes!("../../../res/shaders/fullscreen.vert.spv");
static SSAO_FRAG_SPV: &[u8] = include_bytes!("../../../res/shaders/ssao.frag.spv");
static SSAO_BLUR_FRAG_SPV: &[u8] = include_bytes!("../../../res/shaders/ssao_blur.frag.spv");


#[repr(C)]
#[derive(Copy, Clone, Debug)]
struct SsaoPushConstants {
	scene_address: u64,
	depth_tex_id: u32,
	_pad: u32,
	texel_size: [f32; 2],
	radius: f32,
	bias: f32,
	intensity: f32,
	_pad1: f32,
}

#[repr(C)]
#[derive(Copy, Clone, Debug)]
struct SsaoBlurPushConstants {
	direction_texel: [f32; 2],
	ssao_tex_id: u32,
	depth_tex_id: u32,
}

unsafe impl rhi::NoUninit for SsaoPushConstants {}
unsafe impl rhi::NoUninit for SsaoBlurPushConstants {}


pub struct SsaoFrameTargets {
	pub width: u32,
	pub height: u32,

	pub depth_image: Box<dyn rhi::Image2>,
	pub depth_view: Box<dyn rhi::View2>,
	pub depth_descriptor_id: u32,

	pub raw_image: Box<dyn rhi::Image2>,
	pub raw_view: Box<dyn rhi::View2>,
	pub raw_descriptor_id: u32,

	pub blur_h_image: Box<dyn rhi::Image2>,
	pub blur_h_view: Box<dyn rhi::View2>,
	pub blur_h_descriptor_id: u32,

	pub final_image: Box<dyn rhi::Image2>,
	pub final_view: Box<dyn rhi::View2>,
	pub final_descriptor_id: u32,
}

pub struct SsaoManager {
	point_sampler: Box<dyn rhi::Sampler2>,
	linear_sampler: Box<dyn rhi::Sampler2>,

	_depth_layout: Arc<dyn PipelineLayout>,
	depth_pipeline: Arc<dyn PipelineGraphics>,

	_ssao_layout: Arc<dyn PipelineLayout>,
	ssao_pipeline: Arc<dyn PipelineGraphics>,

	_blur_layout: Arc<dyn PipelineLayout>,
	blur_pipeline: Arc<dyn PipelineGraphics>,

	targets: [Option<SsaoFrameTargets>; 2],
}

impl SsaoManager {
	pub fn new(pipemng: &dyn rhi::PipelineManager, alloc: &dyn rhi::Allocator) -> Self {
		let point_sampler =
			Sampler2Builder::new([SamplerAddressMode::ClampToEdge; 3], SamplerFilter::Nearest, SamplerFilter::Nearest).build(alloc);
		let linear_sampler =
			Sampler2Builder::new([SamplerAddressMode::ClampToEdge; 3], SamplerFilter::Linear, SamplerFilter::Linear).build(alloc);

		// Opaque Depth Prepass pipeline (reuses shadow.vert with skinning support, no depth bias)
		let depth_vert = ShaderBuilder::new(ShaderStage::Vertex, SHADOW_VERT_SPV, "main")
			.build(pipemng)
			.expect("Failed to create SSAO depth prepass vert shader");
		let depth_layout = PipelineLayoutBuilder::new(vec![PushConstantSlot {
			stage: ShaderStage::Vertex,
			types: vec![VT::new(std::mem::size_of::<ShadowPushConstants>() as u64, 4, Format::Undefined, 1)],
		}])
		.build(pipemng)
		.expect("Failed to create SSAO depth prepass layout");
		let depth_pipeline = PipelineGraphicsBuilder::new(depth_layout.as_ref(), vec![depth_vert.as_ref()])
			.depth(
				DepthStateBuilder::new(Format::Depth32f, true)
					.compare_op(CompareOp::LessOrEqual)
					.build(),
			)
			.build(pipemng)
			.expect("Failed to create SSAO depth prepass pipeline");

		let fs_vert = ShaderBuilder::new(ShaderStage::Vertex, FULLSCREEN_VERT_SPV, "main")
			.build(pipemng)
			.expect("Failed to create SSAO fullscreen vert shader");

		// SSAO Evaluation pipeline (R8_UNORM)
		let ssao_frag = ShaderBuilder::new(ShaderStage::Pixel, SSAO_FRAG_SPV, "main")
			.build(pipemng)
			.expect("Failed to create SSAO frag shader");
		let ssao_layout = PipelineLayoutBuilder::new(vec![PushConstantSlot {
			stage: ShaderStage::Pixel,
			types: vec![VT::new(std::mem::size_of::<SsaoPushConstants>() as u64, 4, Format::Undefined, 1)],
		}])
		.build(pipemng)
		.expect("Failed to create SSAO layout");
		let ssao_pipeline = PipelineGraphicsBuilder::new(ssao_layout.as_ref(), vec![fs_vert.as_ref(), ssao_frag.as_ref()])
			.color_targets(&[rhi::ColorTargetState::new(Format::Norm8U, BlendState::DISABLED)])
			.build(pipemng)
			.expect("Failed to create SSAO pipeline");

		// Separable Bilateral Blur pipeline (R8_UNORM)
		let blur_frag = ShaderBuilder::new(ShaderStage::Pixel, SSAO_BLUR_FRAG_SPV, "main")
			.build(pipemng)
			.expect("Failed to create SSAO blur frag shader");
		let blur_layout = PipelineLayoutBuilder::new(vec![PushConstantSlot {
			stage: ShaderStage::Pixel,
			types: vec![VT::new(
				std::mem::size_of::<SsaoBlurPushConstants>() as u64,
				4,
				Format::Undefined,
				1,
			)],
		}])
		.build(pipemng)
		.expect("Failed to create SSAO blur layout");
		let blur_pipeline = PipelineGraphicsBuilder::new(blur_layout.as_ref(), vec![fs_vert.as_ref(), blur_frag.as_ref()])
			.color_targets(&[rhi::ColorTargetState::new(Format::Norm8U, BlendState::DISABLED)])
			.build(pipemng)
			.expect("Failed to create SSAO blur pipeline");

		Self {
			point_sampler,
			linear_sampler,
			_depth_layout: depth_layout,
			depth_pipeline,
			_ssao_layout: ssao_layout,
			ssao_pipeline,
			_blur_layout: blur_layout,
			blur_pipeline,
			targets: [None, None],
		}
	}

	/// Ensures per-frame SSAO targets exist for `(width, height)` and returns the final blurred AO texture descriptor ID.
	pub fn ensure_targets(&mut self, device: &dyn rhi::Device, alloc: &dyn rhi::Allocator, width: u32, height: u32, frame: usize) -> u32 {
		if let Some(t) = &self.targets[frame]
			&& t.width == width
			&& t.height == height
		{
			return t.final_descriptor_id;
		}

		let depth_image = Image2Builder::new(width, height, Format::Depth32f)
			.usage(rhi::ImageUsage::DepthStencilAttachment | rhi::ImageUsage::Sampled)
			.build(alloc);
		let depth_view = View2Builder::new(depth_image.as_ref(), Format::Depth32f).build(alloc);
		let depth_descriptor_id = device.write_texture_descriptor(depth_view.as_ref(), self.point_sampler.as_ref());

		let raw_image = Image2Builder::new(width, height, Format::Norm8U)
			.usage(rhi::ImageUsage::ColorAttachment | rhi::ImageUsage::Sampled)
			.build(alloc);
		let raw_view = View2Builder::new(raw_image.as_ref(), Format::Norm8U).build(alloc);
		let raw_descriptor_id = device.write_texture_descriptor(raw_view.as_ref(), self.linear_sampler.as_ref());

		let blur_h_image = Image2Builder::new(width, height, Format::Norm8U)
			.usage(rhi::ImageUsage::ColorAttachment | rhi::ImageUsage::Sampled)
			.build(alloc);
		let blur_h_view = View2Builder::new(blur_h_image.as_ref(), Format::Norm8U).build(alloc);
		let blur_h_descriptor_id = device.write_texture_descriptor(blur_h_view.as_ref(), self.linear_sampler.as_ref());

		let final_image = Image2Builder::new(width, height, Format::Norm8U)
			.usage(rhi::ImageUsage::ColorAttachment | rhi::ImageUsage::Sampled)
			.build(alloc);
		let final_view = View2Builder::new(final_image.as_ref(), Format::Norm8U).build(alloc);
		let final_descriptor_id = device.write_texture_descriptor(final_view.as_ref(), self.linear_sampler.as_ref());

		self.targets[frame] = Some(SsaoFrameTargets {
			width,
			height,
			depth_image,
			depth_view,
			depth_descriptor_id,
			raw_image,
			raw_view,
			raw_descriptor_id,
			blur_h_image,
			blur_h_view,
			blur_h_descriptor_id,
			final_image,
			final_view,
			final_descriptor_id,
		});

		final_descriptor_id
	}

	/// Records Opaque Depth Prepass -> SSAO Evaluation -> Separable Depth-Aware Bilateral Blur (H + V).
	#[allow(clippy::too_many_arguments)]
	pub fn record(
		&self,
		cmd: &mut dyn rhi::Command,
		device: &dyn rhi::Device,
		frame: usize,
		render_queue: &RenderQueue,
		view_proj_arr: [f32; 16],
		scene_addr: u64,
		settings: &PostProcessSettings,
	) {
		if !settings.ssao_enabled || settings.ssao_intensity <= 0.0 {
			return;
		}
		let Some(t) = &self.targets[frame] else {
			return;
		};

		let view_proj = Mat4x4::from_array(view_proj_arr);

		// Opaque Depth Prepass
		let depth_rt = RenderTargetBuilder::new(t.width, t.height)
			.depth(
				DepthAttachmentBuilder::new(t.depth_image.as_ref(), t.depth_view.as_ref(), Format::Depth32f)
					.load_op(LoadOp::Clear)
					.store_op(StoreOp::Store)
					.build(),
			)
			.build(device);

		cmd.record_graphics(depth_rt.as_ref(), |pass| {
			pass.set_viewport_and_scissor(t.width, t.height);
			pass.bind_pipeline(self.depth_pipeline.as_ref());

			for packet in &render_queue.packets {
				if matches!(packet.material.blend_mode(), BlendMode::Transparent | BlendMode::Additive) {
					continue;
				}
				let model = Mat4x4::from_array(packet.model_matrix);
				let mvp = (view_proj * model).to_array();
				let pc = ShadowPushConstants {
					mvp,
					vertex_addr: packet.vertex_buffer_addr,
					joint_addr: packet.joint_buffer_addr,
				};
				pass.push_constant(ShaderStage::Vertex, 0, &pc);

				if packet.is_indexed && packet.index_count > 0 {
					if let Some(idx_buf) = packet.mesh.index_buffer() {
						pass.bind_index_buffer(idx_buf, 0, rhi::IndexType::Uint32);
						pass.draw_indexed(packet.index_count, 1, 0, 0, 0);
					} else {
						pass.draw(packet.vertex_count, 1, 0, 0);
					}
				} else {
					pass.draw(packet.vertex_count, 1, 0, 0);
				}
			}
		});

		let texel_w = 1.0 / t.width as f32;
		let texel_h = 1.0 / t.height as f32;

		// SSAO Evaluation Pass
		let raw_rt = RenderTargetBuilder::new(t.width, t.height)
			.colors(&[
				ColorAttachmentBuilder::new(t.raw_image.as_ref(), t.raw_view.as_ref(), Format::Norm8U)
					.load_op(LoadOp::Clear)
					.store_op(StoreOp::Store)
					.clear_color([1.0, 1.0, 1.0, 1.0])
					.build(),
			])
			.build(device);

		cmd.record_graphics(raw_rt.as_ref(), |pass| {
			pass.set_viewport_and_scissor(t.width, t.height);
			pass.bind_pipeline(self.ssao_pipeline.as_ref());

			let pc = SsaoPushConstants {
				scene_address: scene_addr,
				depth_tex_id: t.depth_descriptor_id,
				_pad: 0,
				texel_size: [texel_w, texel_h],
				radius: settings.ssao_radius.max(0.01),
				bias: settings.ssao_bias.max(0.001),
				intensity: settings.ssao_intensity.max(0.01),
				_pad1: 0.0,
			};
			pass.push_constant(ShaderStage::Pixel, 0, &pc);
			pass.draw(3, 1, 0, 0);
		});

		// Bilateral Blur (Horizontal)
		let blur_h_rt = RenderTargetBuilder::new(t.width, t.height)
			.colors(&[
				ColorAttachmentBuilder::new(t.blur_h_image.as_ref(), t.blur_h_view.as_ref(), Format::Norm8U)
					.load_op(LoadOp::Clear)
					.store_op(StoreOp::Store)
					.clear_color([1.0, 1.0, 1.0, 1.0])
					.build(),
			])
			.build(device);

		cmd.record_graphics(blur_h_rt.as_ref(), |pass| {
			pass.set_viewport_and_scissor(t.width, t.height);
			pass.bind_pipeline(self.blur_pipeline.as_ref());

			let pc = SsaoBlurPushConstants {
				direction_texel: [texel_w, 0.0],
				ssao_tex_id: t.raw_descriptor_id,
				depth_tex_id: t.depth_descriptor_id,
			};
			pass.push_constant(ShaderStage::Pixel, 0, &pc);
			pass.draw(3, 1, 0, 0);
		});

		// Bilateral Blur (Vertical -> Final)
		let final_rt = RenderTargetBuilder::new(t.width, t.height)
			.colors(&[
				ColorAttachmentBuilder::new(t.final_image.as_ref(), t.final_view.as_ref(), Format::Norm8U)
					.load_op(LoadOp::Clear)
					.store_op(StoreOp::Store)
					.clear_color([1.0, 1.0, 1.0, 1.0])
					.build(),
			])
			.build(device);

		cmd.record_graphics(final_rt.as_ref(), |pass| {
			pass.set_viewport_and_scissor(t.width, t.height);
			pass.bind_pipeline(self.blur_pipeline.as_ref());

			let pc = SsaoBlurPushConstants {
				direction_texel: [0.0, texel_h],
				ssao_tex_id: t.blur_h_descriptor_id,
				depth_tex_id: t.depth_descriptor_id,
			};
			pass.push_constant(ShaderStage::Pixel, 0, &pc);
			pass.draw(3, 1, 0, 0);
		});
	}
}
