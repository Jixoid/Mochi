/*
	This file is part of QAOS

	This file is licensed under the GNU General Public License version 3 (GPL3).

	You should have received a copy of the GNU General Public License
	along with QAOS. If not, see <https://www.gnu.org/licenses/>.

	Copyright (c) 2025-2026 by Kadir Aydın.
*/


use bitflags::bitflags;

use crate::VT;


#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum PolygonMode {
	Fill,
	Line,
	Point,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum PrimitiveTopology {
	PointList,
	LineList,
	LineStrip,
	TriangleList,
	TriangleStrip,
	TriangleFan,
	PatchList,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Default)]
pub enum CullMode {
	#[default]
	None,
	Front,
	Back,
}


#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PushConstantSlot {
	pub stage: ShaderStage,
	pub types: Vec<VT>,
}

bitflags! {
	#[derive(Copy, Clone, Debug, PartialEq, Eq)]
	pub struct ShaderStage: u32 {
		const Vertex       = 1 << 0;
		const Pixel        = 1 << 1;
		const Compute      = 1 << 2;
		const Task         = 1 << 3;
		const Mesh         = 1 << 4;
		const RayGen       = 1 << 5;
		const AnyHit       = 1 << 6;
		const ClosestHit   = 1 << 7;
		const Miss         = 1 << 8;
		const Intersection = 1 << 9;
		const Callable     = 1 << 10;
	}
}
