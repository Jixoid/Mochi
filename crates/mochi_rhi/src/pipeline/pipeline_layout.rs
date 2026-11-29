/*
	This file is part of QAOS

	This file is licensed under the GNU General Public License version 3 (GPL3).

	You should have received a copy of the GNU General Public License
	along with QAOS. If not, see <https://www.gnu.org/licenses/>.

	Copyright (c) 2025-2026 by Kadir Aydın.
*/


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
