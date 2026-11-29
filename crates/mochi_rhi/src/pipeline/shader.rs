/*
	This file is part of QAOS

	This file is licensed under the GNU General Public License version 3 (GPL3).

	You should have received a copy of the GNU General Public License
	along with QAOS. If not, see <https://www.gnu.org/licenses/>.

	Copyright (c) 2025-2026 by Kadir Aydın.
*/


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
