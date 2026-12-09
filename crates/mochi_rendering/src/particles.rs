// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use std::sync::Arc;

use mochi_except::*;
use mochi_math::Vec3;
use mochi_rhi::{
	self as rhi, AllocationCreate, AllocationLocation, BufferBuilder, BufferUsage, ColorAttachmentBuilder, Format, LoadOp, PipelineGraphics,
	PipelineGraphicsBuilder, PipelineLayout, PipelineLayoutBuilder, PushConstantSlot, RenderTargetBuilder, ShaderBuilder, ShaderStage,
	StoreOp, TransferTime, UploadBufferBuilder, VT,
};
use mochi_scene::{ParticleBlendMode, ParticleEmitterComponent, Scene};

use crate::{HDR_COLOR_FORMAT, OffscreenSceneTarget};


static PARTICLE_VERT_SPV: &[u8] = include_bytes!("../../../res/shaders/particle.vert.spv");
static PARTICLE_FRAG_SPV: &[u8] = include_bytes!("../../../res/shaders/particle.frag.spv");

pub const PARTICLE_NO_TEXTURE: u32 = u32::MAX;

const FLAG_ADDITIVE: u32 = 1;


#[repr(C, align(16))]
#[derive(Copy, Clone, Debug, Default)]
pub struct GpuParticle {
	/// xyz = world position, w = billboard diameter
	pub position_size: [f32; 4],
	pub color: [f32; 4],
	pub texture_id: u32,
	pub soft_fade: f32,
	pub _pad: [u32; 2],
}

const _: () = {
	assert!(std::mem::size_of::<GpuParticle>() == 48);
};


#[repr(C)]
#[derive(Copy, Clone, Debug, Default)]
struct ParticlePushConstants {
	scene_address: u64,
	data_address: u64,
	depth_tex_id: u32,
	flags: u32,
	inv_screen_size: [f32; 2],
}

unsafe impl rhi::NoUninit for ParticlePushConstants {}

const _: () = {
	assert!(std::mem::size_of::<ParticlePushConstants>() == 32);
};


pub struct ParticleRenderer {
	_layout: Arc<dyn PipelineLayout>,
	additive_pipeline: Arc<dyn PipelineGraphics>,
	alpha_pipeline: Arc<dyn PipelineGraphics>,
	buffers: [Option<Box<dyn rhi::Buffer>>; 2],
	capacities: [usize; 2],
	counts: [(u32, u32); 2],
	additive: Vec<GpuParticle>,
	alpha: Vec<(f32, GpuParticle)>,
}

impl ParticleRenderer {
	pub fn new(pipemng: &dyn rhi::PipelineManager) -> Self {
		let layout = PipelineLayoutBuilder::new(vec![PushConstantSlot {
			stage: ShaderStage::Vertex | ShaderStage::Pixel,
			types: vec![VT::new(
				std::mem::size_of::<ParticlePushConstants>() as u64,
				4,
				Format::Undefined,
				1,
			)],
		}])
		.build(pipemng)
		.expect("Failed to create particle pipeline layout");

		let vert = ShaderBuilder::new(ShaderStage::Vertex, PARTICLE_VERT_SPV, "main")
			.build(pipemng)
			.expect("Failed to create particle vert shader");
		let frag = ShaderBuilder::new(ShaderStage::Pixel, PARTICLE_FRAG_SPV, "main")
			.build(pipemng)
			.expect("Failed to create particle frag shader");

		let build = |blend: rhi::BlendState| {
			PipelineGraphicsBuilder::new(layout.as_ref(), vec![vert.as_ref(), frag.as_ref()])
				.topology(rhi::PrimitiveTopology::TriangleList)
				.color_targets(&[rhi::ColorTargetState::new(HDR_COLOR_FORMAT, blend)])
				.build(pipemng)
				.expect("Failed to create particle pipeline")
		};
		let additive_pipeline = build(rhi::BlendState::ADDITIVE);
		let alpha_pipeline = build(rhi::BlendState::ALPHA_BLEND);

		Self {
			_layout: layout,
			additive_pipeline,
			alpha_pipeline,
			buffers: [None, None],
			capacities: [0, 0],
			counts: [(0, 0); 2],
			additive: Vec::new(),
			alpha: Vec::new(),
		}
	}

	pub fn particle_count(&self, frame: usize) -> u32 {
		let (a, b) = self.counts[frame];
		a + b
	}

	pub fn upload(&mut self, alloc: &dyn rhi::Allocator, uploader: &dyn rhi::Uploader, frame: usize, scene: &Scene, camera_pos: Vec3<f32>) {
		self.additive.clear();
		self.alpha.clear();

		for (_entity, emitter) in scene.world().query::<&ParticleEmitterComponent>().iter() {
			let s = &emitter.settings;
			let texture_id = emitter.texture_id.unwrap_or(PARTICLE_NO_TEXTURE);
			for p in emitter.particles() {
				let pos = emitter.world_position(p);
				let gpu = GpuParticle {
					position_size: [pos.x, pos.y, pos.z, emitter.particle_size(p).max(0.0)],
					color: emitter.particle_color(p),
					texture_id,
					soft_fade: s.soft_fade_distance.max(0.0),
					_pad: [0; 2],
				};
				match s.blend_mode {
					ParticleBlendMode::Additive => self.additive.push(gpu),
					ParticleBlendMode::AlphaBlend => {
						let d = pos - camera_pos;
						self.alpha.push((d.dot(&d), gpu));
					}
				}
			}
		}

		self.alpha.sort_unstable_by(|a, b| b.0.total_cmp(&a.0));
		self.counts[frame] = (self.additive.len() as u32, self.alpha.len() as u32);

		let total = self.additive.len() + self.alpha.len();
		if total == 0 {
			return;
		}
		self.additive.extend(self.alpha.iter().map(|(_, p)| *p));

		let elem_size = std::mem::size_of::<GpuParticle>();
		let buffer = &mut self.buffers[frame];
		if buffer.is_none() || self.capacities[frame] < total {
			let new_cap = total.max(256).next_power_of_two();
			*buffer = Some(
				BufferBuilder::new((new_cap * elem_size) as u64)
					.usage(BufferUsage::StorageBuffer | BufferUsage::DeviceAddress)
					.create(AllocationCreate::Mapped)
					.location(AllocationLocation::Auto)
					.build(alloc),
			);
			self.capacities[frame] = new_cap;
		}
		if let Some(buf) = buffer.as_mut() {
			let items = &self.additive[..total];
			let bytes = unsafe { std::slice::from_raw_parts(items.as_ptr() as *const u8, std::mem::size_of_val(items)) };
			UploadBufferBuilder::new(buf.as_mut(), bytes)
				.time(TransferTime::Now)
				.upload(uploader);
		}
	}

	#[allow(clippy::too_many_arguments)]
	pub fn record(
		&self,
		cmd: &mut dyn rhi::Command,
		device: &dyn rhi::Device,
		frame: usize,
		offscreen: &OffscreenSceneTarget,
		width: u32,
		height: u32,
		scene_addr: u64,
	) {
		let (additive_count, alpha_count) = self.counts[frame];
		if additive_count + alpha_count == 0 || width == 0 || height == 0 {
			return;
		}
		let Some(buf) = &self.buffers[frame] else { return };
		if offscreen.color_format != HDR_COLOR_FORMAT {
			mochi_warn!(
				"ParticleRenderer: unexpected scene color format {:?}, skipping",
				offscreen.color_format
			);
			return;
		}

		let target = RenderTargetBuilder::new(width, height)
			.colors(&[ColorAttachmentBuilder::new(
				offscreen.color_image.as_ref(),
				offscreen.color_view.as_ref(),
				offscreen.color_format,
			)
			.load_op(LoadOp::Load)
			.store_op(StoreOp::Store)
			.build()])
			.build(device);

		let base = ParticlePushConstants {
			scene_address: scene_addr,
			data_address: buf.address(),
			depth_tex_id: offscreen.depth_descriptor_id,
			flags: 0,
			inv_screen_size: [1.0 / width as f32, 1.0 / height as f32],
		};
		let stages = ShaderStage::Vertex | ShaderStage::Pixel;

		cmd.record_graphics(target.as_ref(), |pass| {
			pass.set_viewport_and_scissor(width, height);

			if additive_count > 0 {
				pass.bind_pipeline(self.additive_pipeline.as_ref());
				let pc = ParticlePushConstants {
					flags: FLAG_ADDITIVE,
					..base
				};
				pass.push_constant(stages, 0, &pc);
				pass.draw(additive_count * 6, 1, 0, 0);
			}

			if alpha_count > 0 {
				pass.bind_pipeline(self.alpha_pipeline.as_ref());
				let pc = ParticlePushConstants {
					data_address: base.data_address + (additive_count as u64) * std::mem::size_of::<GpuParticle>() as u64,
					..base
				};
				pass.push_constant(stages, 0, &pc);
				pass.draw(alpha_count * 6, 1, 0, 0);
			}
		});
	}
}
