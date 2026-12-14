// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use std::debug_assert_matches;

use bitflags::bitflags;

use crate::{Format, VT};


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

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum LoadOp {
	Load,
	Clear,
	DontCare,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum StoreOp {
	Store,
	DontCare,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum CompareOp {
	Never,
	Less,
	Equal,
	LessOrEqual,
	Greater,
	GreaterOrEqual,
	NotEqual,
	Always,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum FrontFace {
	CounterClockwise,
	Clockwise,
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct DepthBias {
	pub constant_factor: f32,
	pub slope_factor: f32,
	pub clamp: f32,
}

impl DepthBias {
	pub fn new(constant_factor: f32, slope_factor: f32, clamp: f32) -> Self {
		Self {
			constant_factor,
			slope_factor,
			clamp,
		}
	}
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct DepthState {
	pub format: Format,
	pub test_enable: bool,
	pub write_enable: bool,
	pub compare_op: CompareOp,
	pub depth_clamp: bool,
	pub bias: Option<DepthBias>,
}

impl DepthState {
	pub fn builder(format: Format, write_enable: bool) -> DepthStateBuilder {
		DepthStateBuilder::new(format, write_enable)
	}
}

pub struct DepthStateBuilder {
	pub format: Format,
	pub test_enable: Option<bool>,
	pub write_enable: bool,
	pub compare_op: Option<CompareOp>,
	pub depth_clamp: Option<bool>,
	pub bias: Option<DepthBias>,
}

impl DepthStateBuilder {
	pub fn new(format: Format, write_enable: bool) -> Self {
		Self {
			format,
			write_enable,
			test_enable: None,
			compare_op: None,
			depth_clamp: None,
			bias: None,
		}
	}

	pub fn build(self) -> DepthState {
		DepthState {
			format: self.format,
			write_enable: self.write_enable,
			test_enable: self.test_enable.unwrap_or(true),
			compare_op: self.compare_op.unwrap_or(CompareOp::LessOrEqual),
			depth_clamp: self.depth_clamp.unwrap_or(false),
			bias: self.bias,
		}
	}


	pub fn test_enable(mut self, test_enable: bool) -> Self {
		debug_assert_matches!(self.test_enable, None);
		self.test_enable = Some(test_enable);
		self
	}

	pub fn compare_op(mut self, compare_op: CompareOp) -> Self {
		debug_assert_matches!(self.compare_op, None);
		self.compare_op = Some(compare_op);
		self
	}

	pub fn depth_clamp(mut self, depth_clamp: bool) -> Self {
		debug_assert_matches!(self.depth_clamp, None);
		self.depth_clamp = Some(depth_clamp);
		self
	}

	pub fn bias(mut self, bias: DepthBias) -> Self {
		debug_assert_matches!(self.bias, None);
		self.bias = Some(bias);
		self
	}
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum BlendFactor {
	Zero,
	One,
	SrcAlpha,
	OneMinusSrcAlpha,
	DstAlpha,
	OneMinusDstAlpha,
	SrcColor,
	OneMinusSrcColor,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum BlendOp {
	Add,
	Subtract,
	ReverseSubtract,
	Min,
	Max,
}

bitflags! {
	#[derive(Copy, Clone, Debug, PartialEq, Eq)]
	pub struct ColorWriteMask: u8 {
		const R = 1 << 0;
		const G = 1 << 1;
		const B = 1 << 2;
		const A = 1 << 3;
	}
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct BlendState {
	pub enable: bool,
	pub src_color: BlendFactor,
	pub dst_color: BlendFactor,
	pub color_op: BlendOp,
	pub src_alpha: BlendFactor,
	pub dst_alpha: BlendFactor,
	pub alpha_op: BlendOp,
	pub write_mask: ColorWriteMask,
}

impl BlendState {
	pub const DISABLED: Self = Self {
		enable: false,
		src_color: BlendFactor::One,
		dst_color: BlendFactor::Zero,
		color_op: BlendOp::Add,
		src_alpha: BlendFactor::One,
		dst_alpha: BlendFactor::Zero,
		alpha_op: BlendOp::Add,
		write_mask: ColorWriteMask::all(),
	};

	pub const ALPHA_BLEND: Self = Self {
		enable: true,
		src_color: BlendFactor::SrcAlpha,
		dst_color: BlendFactor::OneMinusSrcAlpha,
		color_op: BlendOp::Add,
		src_alpha: BlendFactor::One,
		dst_alpha: BlendFactor::OneMinusSrcAlpha,
		alpha_op: BlendOp::Add,
		write_mask: ColorWriteMask::all(),
	};

	pub const ADDITIVE: Self = Self {
		enable: true,
		src_color: BlendFactor::One,
		dst_color: BlendFactor::One,
		color_op: BlendOp::Add,
		src_alpha: BlendFactor::One,
		dst_alpha: BlendFactor::One,
		alpha_op: BlendOp::Add,
		write_mask: ColorWriteMask::all(),
	};

	pub const PREMULTIPLIED: Self = Self {
		enable: true,
		src_color: BlendFactor::One,
		dst_color: BlendFactor::OneMinusSrcAlpha,
		color_op: BlendOp::Add,
		src_alpha: BlendFactor::One,
		dst_alpha: BlendFactor::OneMinusSrcAlpha,
		alpha_op: BlendOp::Add,
		write_mask: ColorWriteMask::all(),
	};
}

impl Default for BlendState {
	fn default() -> Self {
		Self::DISABLED
	}
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct ColorTargetState {
	pub format: Format,
	pub blend: BlendState,
}

impl ColorTargetState {
	pub fn new(format: Format, blend: BlendState) -> Self {
		Self { format, blend }
	}
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum StencilOp {
	Keep,
	Zero,
	Replace,
	IncrementAndClamp,
	DecrementAndClamp,
	Invert,
	IncrementAndWrap,
	DecrementAndWrap,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct StencilOpState {
	pub fail_op: StencilOp,
	pub pass_op: StencilOp,
	pub depth_fail_op: StencilOp,
	pub compare_op: CompareOp,
	pub compare_mask: u32,
	pub write_mask: u32,
	pub reference: u32,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum ShaderFormat {
	Spirv,
	Dxil,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct StencilState {
	pub front: StencilOpState,
	pub back: StencilOpState,
}
