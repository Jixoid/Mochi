// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use bitflags::bitflags;

use crate::{Image2, ImageAspect, ImageSubresourceRange};


#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum CommandState {
	Initial,
	Recording,
	RecordingGraphics,
	RecordingCompute,
	Executable,
}

bitflags! {
	#[derive(Copy, Clone, Debug, PartialEq, Eq)]
	pub struct PipelineStage: u32 {
		const TopOfPipe             = 1 << 0;
		const DrawIndirect          = 1 << 1;
		const VertexInput           = 1 << 2;
		const VertexShader          = 1 << 3;
		const FragmentShader        = 1 << 4;
		const EarlyFragmentTests    = 1 << 5;
		const LateFragmentTests     = 1 << 6;
		const ColorAttachmentOutput = 1 << 7;
		const ComputeShader         = 1 << 8;
		const Transfer              = 1 << 9;
		const BottomOfPipe          = 1 << 10;
		const AllGraphics           = 1 << 11;
		const AllCommands           = 1 << 12;
	}
}

bitflags! {
	#[derive(Copy, Clone, Debug, PartialEq, Eq)]
	pub struct AccessFlags: u32 {
		const IndirectCommandRead         = 1 << 0;
		const IndexRead                   = 1 << 1;
		const VertexAttributeRead         = 1 << 2;
		const UniformRead                 = 1 << 3;
		const ShaderRead                  = 1 << 4;
		const ShaderWrite                 = 1 << 5;
		const ColorAttachmentRead         = 1 << 6;
		const ColorAttachmentWrite        = 1 << 7;
		const DepthStencilAttachmentRead  = 1 << 8;
		const DepthStencilAttachmentWrite = 1 << 9;
		const TransferRead                = 1 << 10;
		const TransferWrite               = 1 << 11;
		const MemoryRead                  = 1 << 12;
		const MemoryWrite                 = 1 << 13;
	}
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ImageLayout {
	Undefined,
	General,
	ColorAttachment,
	DepthAttachment,
	DepthStencilAttachment,
	DepthReadOnly,
	ShaderReadOnly,
	TransferSrc,
	TransferDst,
	PresentSrc,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct MemoryBarrier {
	pub src_stage: PipelineStage,
	pub src_access: AccessFlags,
	pub dst_stage: PipelineStage,
	pub dst_access: AccessFlags,
}

#[derive(Clone)]
pub struct ImageBarrier<'a> {
	pub image: &'a dyn Image2,
	pub src_stage: PipelineStage,
	pub src_access: AccessFlags,
	pub dst_stage: PipelineStage,
	pub dst_access: AccessFlags,
	pub old_layout: ImageLayout,
	pub new_layout: ImageLayout,
	pub range: ImageSubresourceRange,
	pub aspect: Option<ImageAspect>,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct ImageCopyRegion {
	pub src_mip_level: u32,
	pub src_array_layer: u32,
	pub src_offset: (i32, i32),
	pub dst_mip_level: u32,
	pub dst_array_layer: u32,
	pub dst_offset: (i32, i32),
	pub width: u32,
	pub height: u32,
	pub layer_count: u32,
}

impl Default for ImageCopyRegion {
	fn default() -> Self {
		Self {
			src_mip_level: 0,
			src_array_layer: 0,
			src_offset: (0, 0),
			dst_mip_level: 0,
			dst_array_layer: 0,
			dst_offset: (0, 0),
			width: 0,
			height: 0,
			layer_count: 1,
		}
	}
}

impl ImageCopyRegion {
	pub fn new(width: u32, height: u32) -> Self {
		Self {
			width,
			height,
			..Default::default()
		}
	}
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct ImageBlitRegion {
	pub src_mip_level: u32,
	pub src_array_layer: u32,
	pub src_bounds: [(i32, i32); 2],
	pub dst_mip_level: u32,
	pub dst_array_layer: u32,
	pub dst_bounds: [(i32, i32); 2],
	pub layer_count: u32,
}
