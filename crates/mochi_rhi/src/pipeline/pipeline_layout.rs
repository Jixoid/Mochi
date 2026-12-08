// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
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
