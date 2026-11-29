/*
	This file is part of QAOS

	This file is licensed under the GNU General Public License version 3 (GPL3).

	You should have received a copy of the GNU General Public License
	along with QAOS. If not, see <https://www.gnu.org/licenses/>.

	Copyright (c) 2025-2026 by Kadir Aydın.
*/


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
