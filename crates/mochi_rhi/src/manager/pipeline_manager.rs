/*
	This file is part of QAOS

	This file is licensed under the GNU General Public License version 3 (GPL3).

	You should have received a copy of the GNU General Public License
	along with QAOS. If not, see <https://www.gnu.org/licenses/>.

	Copyright (c) 2025-2026 by Kadir Aydın.
*/


use std::sync::Arc;

use crate::{
	PipelineCompute, PipelineComputeBuilder, PipelineGraphics, PipelineGraphicsBuilder, PipelineLayout, PipelineLayoutBuilder, RhiResult,
	Shader, ShaderBuilder,
};


pub trait PipelineManager: Send + Sync {
	fn create_shader(&self, desc: ShaderBuilder) -> RhiResult<Box<dyn Shader>>;

	fn create_pipeline_layout(&self, desc: PipelineLayoutBuilder) -> RhiResult<Arc<dyn PipelineLayout>>;

	fn create_pipeline_graphics(&self, desc: PipelineGraphicsBuilder) -> RhiResult<Arc<dyn PipelineGraphics>>;
	fn create_pipeline_compute(&self, desc: PipelineComputeBuilder) -> RhiResult<Arc<dyn PipelineCompute>>;
}
