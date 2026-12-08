// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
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
