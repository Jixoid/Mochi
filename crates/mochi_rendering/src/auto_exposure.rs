// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::sync::Arc;
use mochi_rhi::{
	self as rhi, AccessFlags, AllocationCreate, AllocationLocation, BufferBuilder, BufferUsage, MemoryBarrier, PipelineCompute,
	PipelineComputeBuilder, PipelineLayout, PipelineLayoutBuilder, PipelineStage, PushConstantSlot, ShaderStage, VT,
};
use crate::ExposureSettings;


use crate::shaders::{BuiltinShader, LUMINANCE_AVG_COMP, LUMINANCE_HISTOGRAM_COMP};

pub const HISTOGRAM_BINS: u32 = 256;
const HISTOGRAM_DOWNSCALE: u32 = 2;
const HISTOGRAM_GROUP_SIZE: u32 = 16;
const STATE_BUFFER_SIZE: u64 = (HISTOGRAM_BINS as u64 + 4) * 4;

type ComputePipeline = (Arc<dyn PipelineCompute>, Arc<dyn PipelineLayout>);

const MODE_ADAPT: u32 = 0;
const MODE_RESET: u32 = 1;


#[repr(C)]
#[derive(Copy, Clone, Debug)]
struct HistogramPushConstants {
	state_address: u64,
	hdr_tex_id: u32,
	_pad0: u32,
	sample_size: [u32; 2],
	inv_sample_size: [f32; 2],
}

#[repr(C)]
#[derive(Copy, Clone, Debug)]
struct AveragePushConstants {
	state_address: u64,
	mode: u32,
	pixel_count: u32,
	min_log_lum: f32,
	max_log_lum: f32,
	speed_up: f32,
	speed_down: f32,
	delta_time: f32,
	_pad: [f32; 3],
}

unsafe impl rhi::NoUninit for HistogramPushConstants {}
unsafe impl rhi::NoUninit for AveragePushConstants {}


/// How bright one view has got used to.
pub(crate) struct ExposureState {
	buffer: Box<dyn rhi::Buffer>,
	active: bool,
}

impl ExposureState {
	pub(crate) fn new(alloc: &dyn rhi::Allocator) -> Self {
		let buffer = BufferBuilder::new(STATE_BUFFER_SIZE)
			.usage(BufferUsage::StorageBuffer | BufferUsage::DeviceAddress)
			.create(AllocationCreate::Dedicated)
			.location(AllocationLocation::PreferDevice)
			.build(alloc);
		Self { buffer, active: false }
	}
}

pub struct AutoExposure {
	pub(crate) state: ExposureState,
	histogram_pipeline: Arc<dyn PipelineCompute>,
	_histogram_layout: Arc<dyn PipelineLayout>,
	avg_pipeline: Arc<dyn PipelineCompute>,
	_avg_layout: Arc<dyn PipelineLayout>,
}

impl AutoExposure {
	pub fn new(pipemng: &dyn rhi::PipelineManager, alloc: &dyn rhi::Allocator) -> Result<Self, String> {
		let (histogram_pipeline, histogram_layout) =
			Self::build_pipeline::<HistogramPushConstants>(pipemng, LUMINANCE_HISTOGRAM_COMP, "luminance histogram")?;
		let (avg_pipeline, avg_layout) =
			Self::build_pipeline::<AveragePushConstants>(pipemng, LUMINANCE_AVG_COMP, "luminance average")?;

		Ok(Self {
			state: ExposureState::new(alloc),
			histogram_pipeline,
			_histogram_layout: histogram_layout,
			avg_pipeline,
			_avg_layout: avg_layout,
		})
	}

	fn build_pipeline<P>(pipemng: &dyn rhi::PipelineManager, shader: BuiltinShader, name: &str) -> Result<ComputePipeline, String> {
		let shader = shader.build(pipemng).map_err(|e| format!("Failed to create {name} shader: {e}"))?;
		let layout = PipelineLayoutBuilder::new(vec![PushConstantSlot {
			stage: ShaderStage::Compute,
			types: vec![VT::new(std::mem::size_of::<P>() as u64, 4, rhi::Format::Undefined, 1)],
		}])
		.build(pipemng)
		.map_err(|e| format!("Failed to create {name} layout: {e}"))?;
		let pipeline = PipelineComputeBuilder::new(layout.as_ref(), shader.as_ref())
			.build(pipemng)
			.map_err(|e| format!("Failed to create {name} pipeline: {e}"))?;
		Ok((pipeline, layout))
	}

	pub fn state_address(&self) -> u64 {
		self.state.buffer.address()
	}

	pub fn record(
		&mut self,
		cmd: &mut dyn rhi::Command,
		hdr_tex_id: u32,
		width: u32,
		height: u32,
		delta_time: f32,
		settings: &ExposureSettings,
	) -> Option<u64> {
		if !settings.auto || width == 0 || height == 0 {
			self.state.active = false;
			return None;
		}

		cmd.pipeline_barrier(
			&[MemoryBarrier {
				src_stage: PipelineStage::ColorAttachmentOutput | PipelineStage::FragmentShader | PipelineStage::ComputeShader,
				src_access: AccessFlags::ColorAttachmentWrite | AccessFlags::ShaderWrite,
				dst_stage: PipelineStage::ComputeShader,
				dst_access: AccessFlags::ShaderRead | AccessFlags::ShaderWrite,
			}],
			&[],
		);

		let state_address = self.state_address();
		let sample_w = width.div_ceil(HISTOGRAM_DOWNSCALE).max(1);
		let sample_h = height.div_ceil(HISTOGRAM_DOWNSCALE).max(1);
		let min_ev = settings.min_ev;
		let avg_pc = |mode: u32| AveragePushConstants {
			state_address,
			mode,
			pixel_count: sample_w * sample_h,
			min_log_lum: min_ev,
			max_log_lum: settings.max_ev.max(min_ev),
			speed_up: settings.speed_up.max(0.0),
			speed_down: settings.speed_down.max(0.0),
			delta_time: delta_time.max(0.0),
			_pad: [0.0; 3],
		};

		let reset = !self.state.active;
		self.state.active = true;

		cmd.record_compute(|pass| {
			if reset {
				// Clears the (uninitialized) histogram and makes the next adaptation snap to its target
				pass.bind_pipeline(self.avg_pipeline.as_ref());
				pass.push_constant(ShaderStage::Compute, 0, &avg_pc(MODE_RESET));
				pass.dispatch(1, 1, 1);
				pass.barrier();
			}

			pass.bind_pipeline(self.histogram_pipeline.as_ref());
			let hist_pc = HistogramPushConstants {
				state_address,
				hdr_tex_id,
				_pad0: 0,
				sample_size: [sample_w, sample_h],
				inv_sample_size: [1.0 / sample_w as f32, 1.0 / sample_h as f32],
			};
			pass.push_constant(ShaderStage::Compute, 0, &hist_pc);
			pass.dispatch(sample_w.div_ceil(HISTOGRAM_GROUP_SIZE), sample_h.div_ceil(HISTOGRAM_GROUP_SIZE), 1);
			pass.barrier();

			pass.bind_pipeline(self.avg_pipeline.as_ref());
			pass.push_constant(ShaderStage::Compute, 0, &avg_pc(MODE_ADAPT));
			pass.dispatch(1, 1, 1);
			pass.barrier();
		});

		Some(state_address)
	}
}
