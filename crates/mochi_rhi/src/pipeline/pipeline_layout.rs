// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::sync::Arc;

use crate::{AsAny, PipelineManager, PushConstantSlot, RhiResult};


/// Pipeline Layout Object
pub trait PipelineLayout: AsAny + Send + Sync {}


/// Pipeline Layout Builder
pub struct PipelineLayoutBuilder {
	pub push: Vec<PushConstantSlot>,
}

impl PipelineLayoutBuilder {
	pub fn new(push: Vec<PushConstantSlot>) -> Self {
		Self { push }
	}

	pub fn build(self, pipemng: &dyn PipelineManager) -> RhiResult<Arc<dyn PipelineLayout>> {
		pipemng.create_pipeline_layout(self)
	}
}
