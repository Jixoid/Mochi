// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::sync::Arc;

use crate::{
	PipelineCompute, PipelineComputeBuilder, PipelineGraphics, PipelineGraphicsBuilder, PipelineLayout, PipelineLayoutBuilder, RhiResult,
	Shader, ShaderBuilder,
};


pub trait PipelineManager: Send + Sync {
	fn shader_format(&self) -> crate::ShaderFormat {
		crate::ShaderFormat::Spirv
	}

	fn create_shader(&self, desc: ShaderBuilder) -> RhiResult<Box<dyn Shader>>;

	fn create_pipeline_layout(&self, desc: PipelineLayoutBuilder) -> RhiResult<Arc<dyn PipelineLayout>>;

	fn create_pipeline_graphics(&self, desc: PipelineGraphicsBuilder) -> RhiResult<Arc<dyn PipelineGraphics>>;
	fn create_pipeline_compute(&self, desc: PipelineComputeBuilder) -> RhiResult<Arc<dyn PipelineCompute>>;
}
