// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::sync::Arc;

use mochi_rhi::{
	self as rhi, Format, PipelineCompute, PipelineComputeBuilder, PipelineLayout, PipelineLayoutBuilder, PushConstantSlot, ShaderStage, VT,
};
use crate::shaders::BuiltinShader;


/// A compute shader that takes push constants `P`.
pub(crate) struct Stage {
	_layout: Arc<dyn PipelineLayout>,
	pipeline: Arc<dyn PipelineCompute>,
}

impl Stage {
	pub(crate) fn new<P>(pipemng: &dyn rhi::PipelineManager, shader: BuiltinShader) -> Self {
		let shader = shader.build(pipemng).expect("compute shader");
		let layout = layout::<P>(pipemng, ShaderStage::Compute);
		let pipeline = PipelineComputeBuilder::new(layout.as_ref(), shader.as_ref()).build(pipemng).expect("compute pipeline");
		Self { _layout: layout, pipeline }
	}

	pub(crate) fn dispatch<P: rhi::NoUninit>(&self, cmd: &mut dyn rhi::Command, pc: &P, groups: [u32; 3]) {
		cmd.record_compute(|pass| {
			pass.bind_pipeline(self.pipeline.as_ref());
			pass.push_constant(ShaderStage::Compute, 0, pc);
			pass.dispatch(groups[0], groups[1], groups[2]);
		});
	}
}

pub(crate) fn layout<P>(pipemng: &dyn rhi::PipelineManager, stage: ShaderStage) -> Arc<dyn PipelineLayout> {
	PipelineLayoutBuilder::new(vec![PushConstantSlot {
		stage,
		types: vec![VT::new(std::mem::size_of::<P>() as u64, 4, Format::Undefined, 1)],
	}])
	.build(pipemng)
	.expect("pipeline layout")
}
