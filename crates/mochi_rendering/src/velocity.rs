// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with QW. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use std::sync::Arc;
use mochi_rhi::{
	self as rhi, BlendState, ColorAttachmentBuilder, Format, Image2Builder, LoadOp, PipelineGraphics, PipelineGraphicsBuilder, PipelineLayout,
	PipelineLayoutBuilder, PushConstantSlot, RenderTargetBuilder, Sampler2Builder, ShaderBuilder, ShaderStage, StoreOp, VT, View2Builder,
};


static FULLSCREEN_VERT_SPV: &[u8] = include_bytes!("../../../res/shaders/fullscreen.vert.spv");
static VELOCITY_FRAG_SPV: &[u8] = include_bytes!("../../../res/shaders/velocity.frag.spv");


#[repr(C)]
#[derive(Copy, Clone, Debug)]
pub struct VelocityPushConstants {
	pub scene_addr: u64,
	pub depth_tex_id: u32,
	pub _pad: u32,
}

unsafe impl rhi::NoUninit for VelocityPushConstants {}

pub struct VelocityTarget {
	pub width: u32,
	pub height: u32,
	pub image: Box<dyn rhi::Image2>,
	pub view: Box<dyn rhi::View2>,
	pub render_target: Box<dyn rhi::RenderTarget>,
	pub descriptor_id: u32,
}

pub struct VelocityManager {
	pub pipeline: Arc<dyn PipelineGraphics>,
	pub layout: Arc<dyn PipelineLayout>,
	pub sampler: Box<dyn rhi::Sampler2>,
	pub targets: [Option<VelocityTarget>; 2],
}

impl VelocityManager {
	pub fn new(pipemng: &dyn rhi::PipelineManager, alloc: &dyn rhi::Allocator) -> Self {
		let vert = ShaderBuilder::new(ShaderStage::Vertex, FULLSCREEN_VERT_SPV, "main")
			.build(pipemng)
			.expect("Failed to create velocity vertex shader");
		let frag = ShaderBuilder::new(ShaderStage::Pixel, VELOCITY_FRAG_SPV, "main")
			.build(pipemng)
			.expect("Failed to create velocity fragment shader");
		let layout = PipelineLayoutBuilder::new(vec![PushConstantSlot {
			stage: ShaderStage::Pixel,
			types: vec![VT::new(
				std::mem::size_of::<VelocityPushConstants>() as u64,
				4,
				Format::Undefined,
				1,
			)],
		}])
		.build(pipemng)
		.expect("Failed to create velocity pipeline layout");
		let pipeline = PipelineGraphicsBuilder::new(layout.as_ref(), vec![vert.as_ref(), frag.as_ref()])
			.color_targets(&[rhi::ColorTargetState::new(Format::V2Float16, BlendState::DISABLED)])
			.build(pipemng)
			.expect("Failed to create velocity pipeline");

		let sampler = Sampler2Builder::new(
			[rhi::SamplerAddressMode::ClampToEdge; 3],
			rhi::SamplerFilter::Nearest,
			rhi::SamplerFilter::Nearest,
		)
		.build(alloc);

		Self {
			pipeline,
			layout,
			sampler,
			targets: [None, None],
		}
	}

	pub fn ensure_target(&mut self, device: &dyn rhi::Device, alloc: &dyn rhi::Allocator, width: u32, height: u32, frame_idx: usize) {
		if let Some(target) = &self.targets[frame_idx]
			&& target.width == width
			&& target.height == height
		{
			return;
		}

		let image = Image2Builder::new(width, height, Format::V2Float16)
			.usage(rhi::ImageUsage::ColorAttachment | rhi::ImageUsage::Sampled)
			.build(alloc);
		let view = View2Builder::new(image.as_ref(), Format::V2Float16).build(alloc);
		let render_target = RenderTargetBuilder::new(width, height)
			.colors(
				&[ColorAttachmentBuilder::new(image.as_ref(), view.as_ref(), Format::V2Float16)
					.load_op(LoadOp::Clear)
					.store_op(StoreOp::Store)
					.build()],
			)
			.build(device);
		let descriptor_id = device.write_texture_descriptor(view.as_ref(), self.sampler.as_ref());

		self.targets[frame_idx] = Some(VelocityTarget {
			width,
			height,
			image,
			view,
			render_target,
			descriptor_id,
		});
	}

	pub fn target(&self, frame_idx: usize) -> Option<&VelocityTarget> {
		self.targets[frame_idx].as_ref()
	}

	pub fn free_target(&mut self) {
		self.targets = [None, None];
	}
}
