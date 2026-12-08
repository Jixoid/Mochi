// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use bitflags::bitflags;


bitflags! {
	#[derive(Copy, Clone, Debug, PartialEq, Eq)]
	pub struct BufferUsage: u32 {
		const TransferSrc              = 1 << 0;
		const TransferDst              = 1 << 1;
		const UniformBuffer            = 1 << 2;
		const StorageBuffer            = 1 << 3;
		const IndexBuffer              = 1 << 4;
		const VertexBuffer             = 1 << 5;
		const IndirectBuffer           = 1 << 6;
		const DeviceAddress            = 1 << 7;
		const SamplerDescriptorBuffer  = 1 << 8;
		const ResourceDescriptorBuffer = 1 << 9;
		const DescriptorHeap           = 1 << 10;
	}
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ImageTiling {
	Optimal,
	Linear,
}

bitflags! {
	#[derive(Copy, Clone, Debug, PartialEq, Eq)]
	pub struct ImageUsage: u32 {
		const TransferSrc                   = 1 << 0;
		const TransferDst                   = 1 << 1;
		const Sampled                       = 1 << 2;
		const Storage                       = 1 << 3;
		const ColorAttachment               = 1 << 4;
		const DepthStencilAttachment        = 1 << 5;
		const TransientAttachment           = 1 << 6;
		const InputAttachment               = 1 << 7;
		const HostTransfer                  = 1 << 8;
		const VideoDecodeDst                = 1 << 9;
		const VideoDecodeSrc                = 1 << 10;
		const VideoDecodeDpb                = 1 << 11;
		const FragmentDensityMap            = 1 << 12;
		const FragmentShadingRateAttachment = 1 << 13;
		const VideoEncodeDst                = 1 << 14;
		const VideoEncodeSrc                = 1 << 15;
		const VideoEncodeDpb                = 1 << 16;
		const AttachmentFeedbackLoop        = 1 << 17;
	}
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum SamplerAddressMode {
	Repeat,
	MirroredRepeat,
	ClampToEdge,
	ClampToBorder,
	MirrorClampToEdge,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum SamplerFilter {
	Nearest,
	Linear,
	Cubic,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Default)]
pub enum SamplerMipmapMode {
	Nearest,
	#[default]
	Linear,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Default)]
pub enum BorderColor {
	#[default]
	FloatTransparentBlack,
	FloatOpaqueBlack,
	FloatOpaqueWhite,
	IntTransparentBlack,
	IntOpaqueBlack,
	IntOpaqueWhite,
}

bitflags! {
	#[derive(Copy, Clone, Debug, PartialEq, Eq, Default)]
	pub struct ImageCreateFlags: u32 {
		const CubeCompatible = 1 << 0;
		const MutableFormat  = 1 << 1;
	}
}

bitflags! {
	#[derive(Copy, Clone, Debug, PartialEq, Eq)]
	pub struct ImageAspect: u32 {
		const Color   = 1 << 0;
		const Depth   = 1 << 1;
		const Stencil = 1 << 2;
	}
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Default)]
pub enum View2Type {
	#[default]
	D2,
	D2Array,
	Cube,
	CubeArray,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Default)]
pub struct ImageSubresourceRange {
	pub base_mip_level: u32,
	pub level_count: Option<u32>,
	pub base_array_layer: u32,
	pub layer_count: Option<u32>,
}
