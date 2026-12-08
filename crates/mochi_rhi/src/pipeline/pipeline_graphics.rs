// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use std::{debug_assert_matches, sync::Arc};

use crate::{
	AsAny, ColorTargetState, CullMode, DepthState, FrontFace, MsaaSamples, PipelineLayout, PipelineManager, PolygonMode, PrimitiveTopology,
	RhiResult, Shader, StencilState,
};


/// Graphics Pipeline Object
pub trait PipelineGraphics: AsAny + Send + Sync {}


/// Graphics Pipeline Builder
pub struct PipelineGraphicsBuilder<'a> {
	pub layout: &'a dyn PipelineLayout,
	pub shaders: Vec<&'a dyn Shader>,
	pub polymode: Option<PolygonMode>,
	pub topology: Option<PrimitiveTopology>,
	pub cull_mode: Option<CullMode>,
	pub front_face: Option<FrontFace>,
	pub color_targets: Vec<ColorTargetState>,
	pub depth: Option<DepthState>,
	pub stencil: Option<StencilState>,
	pub samples: Option<MsaaSamples>,
	pub alpha_to_coverage: bool,
}

impl<'a> PipelineGraphicsBuilder<'a> {
	pub fn new(layout: &'a dyn PipelineLayout, shaders: Vec<&'a dyn Shader>) -> Self {
		Self {
			layout,
			shaders,
			polymode: None,
			topology: None,
			cull_mode: None,
			front_face: None,
			color_targets: Vec::new(),
			depth: None,
			stencil: None,
			samples: None,
			alpha_to_coverage: false,
		}
	}

	pub fn build(self, pipemng: &dyn PipelineManager) -> RhiResult<Arc<dyn PipelineGraphics>> {
		pipemng.create_pipeline_graphics(self)
	}


	pub fn polygon_mode(mut self, polymode: PolygonMode) -> Self {
		debug_assert_matches!(self.polymode, None);
		self.polymode = Some(polymode);
		self
	}

	pub fn topology(mut self, topology: PrimitiveTopology) -> Self {
		debug_assert_matches!(self.topology, None);
		self.topology = Some(topology);
		self
	}

	pub fn cull_mode(mut self, cull_mode: CullMode) -> Self {
		debug_assert_matches!(self.cull_mode, None);
		self.cull_mode = Some(cull_mode);
		self
	}

	pub fn front_face(mut self, front_face: FrontFace) -> Self {
		debug_assert_matches!(self.front_face, None);
		self.front_face = Some(front_face);
		self
	}

	pub fn color_targets(mut self, targets: &[ColorTargetState]) -> Self {
		debug_assert!(self.color_targets.is_empty());
		self.color_targets.extend_from_slice(targets);
		self
	}

	pub fn add_color_target(mut self, target: ColorTargetState) -> Self {
		self.color_targets.push(target);
		self
	}

	pub fn depth(mut self, depth: DepthState) -> Self {
		debug_assert!(self.depth.is_none());
		self.depth = Some(depth);
		self
	}

	pub fn stencil(mut self, stencil: StencilState) -> Self {
		debug_assert!(self.stencil.is_none());
		self.stencil = Some(stencil);
		self
	}

	pub fn samples(mut self, samples: MsaaSamples) -> Self {
		debug_assert_matches!(self.samples, None);
		self.samples = Some(samples);
		self
	}

	pub fn alpha_to_coverage(mut self, enable: bool) -> Self {
		self.alpha_to_coverage = enable;
		self
	}
}
