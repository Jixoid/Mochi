// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use crate::{AsAny, PipelineManager, RhiResult, ShaderStage};


/// Shader File
pub trait Shader: AsAny + Send + Sync {}


// Shader Builder
pub struct ShaderBuilder<'a> {
	pub stage: ShaderStage,
	pub code: &'a [u8],
	pub entry: &'a str,
}

impl<'a> ShaderBuilder<'a> {
	pub fn new(stage: ShaderStage, code: &'a [u8], entry: &'a str) -> Self {
		Self { stage, code, entry }
	}

	pub fn build(self, pipemng: &dyn PipelineManager) -> RhiResult<Box<dyn Shader>> {
		pipemng.create_shader(self)
	}
}
