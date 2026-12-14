// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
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
