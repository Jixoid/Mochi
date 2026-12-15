// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::sync::Arc;

use crate::{AsAny, PipelineLayout, PipelineManager, RhiResult, Shader};


/// Compute Pipeline Object
pub trait PipelineCompute: AsAny + Send + Sync {}


/// Compute Pipeline Builder
pub struct PipelineComputeBuilder<'a> {
	pub layout: &'a dyn PipelineLayout,
	pub shader: &'a dyn Shader,
}

impl<'a> PipelineComputeBuilder<'a> {
	pub fn new(layout: &'a dyn PipelineLayout, shader: &'a dyn Shader) -> Self {
		Self { layout, shader }
	}

	pub fn build(self, pipemng: &dyn PipelineManager) -> RhiResult<Arc<dyn PipelineCompute>> {
		pipemng.create_pipeline_compute(self)
	}
}
