// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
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
