// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use mochi_rhi::{
	BlendFactor, BlendOp, BorderColor, ColorWriteMask, CompareOp, CullMode, Format, ImageLayout, IndexType, MsaaSamples,
	PrimitiveTopology, SamplerAddressMode, SamplerFilter, SamplerMipmapMode, StencilOp,
};
use windows::Win32::Graphics::{
	Direct3D::{
		D3D_PRIMITIVE_TOPOLOGY, D3D_PRIMITIVE_TOPOLOGY_LINELIST, D3D_PRIMITIVE_TOPOLOGY_LINESTRIP,
		D3D_PRIMITIVE_TOPOLOGY_POINTLIST, D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST, D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP,
	},
	Direct3D12::{
		D3D12_BLEND, D3D12_BLEND_DEST_ALPHA, D3D12_BLEND_INV_DEST_ALPHA, D3D12_BLEND_INV_SRC_ALPHA, D3D12_BLEND_INV_SRC_COLOR,
		D3D12_BLEND_OP, D3D12_BLEND_OP_ADD, D3D12_BLEND_OP_MAX, D3D12_BLEND_OP_MIN, D3D12_BLEND_OP_REV_SUBTRACT,
		D3D12_BLEND_OP_SUBTRACT, D3D12_BLEND_ONE, D3D12_BLEND_SRC_ALPHA, D3D12_BLEND_SRC_COLOR, D3D12_BLEND_ZERO,
		D3D12_COLOR_WRITE_ENABLE_ALL, D3D12_COLOR_WRITE_ENABLE_ALPHA, D3D12_COLOR_WRITE_ENABLE_BLUE,
		D3D12_COLOR_WRITE_ENABLE_GREEN, D3D12_COLOR_WRITE_ENABLE_RED, D3D12_COMPARISON_FUNC, D3D12_COMPARISON_FUNC_ALWAYS,
		D3D12_COMPARISON_FUNC_EQUAL, D3D12_COMPARISON_FUNC_GREATER, D3D12_COMPARISON_FUNC_GREATER_EQUAL,
		D3D12_COMPARISON_FUNC_LESS, D3D12_COMPARISON_FUNC_LESS_EQUAL, D3D12_COMPARISON_FUNC_NEVER,
		D3D12_COMPARISON_FUNC_NOT_EQUAL, D3D12_CULL_MODE, D3D12_CULL_MODE_BACK, D3D12_CULL_MODE_FRONT, D3D12_CULL_MODE_NONE,
		D3D12_FILTER, D3D12_FILTER_COMPARISON_MIN_MAG_LINEAR_MIP_POINT, D3D12_FILTER_COMPARISON_MIN_MAG_MIP_LINEAR,
		D3D12_FILTER_COMPARISON_MIN_MAG_MIP_POINT, D3D12_FILTER_MIN_MAG_LINEAR_MIP_POINT, D3D12_FILTER_MIN_MAG_MIP_LINEAR,
		D3D12_FILTER_MIN_MAG_MIP_POINT, D3D12_FILTER_MIN_MAG_POINT_MIP_LINEAR, D3D12_FILTER_MIN_POINT_MAG_LINEAR_MIP_POINT,
		D3D12_FILTER_MIN_POINT_MAG_MIP_LINEAR, D3D12_PRIMITIVE_TOPOLOGY_TYPE, D3D12_PRIMITIVE_TOPOLOGY_TYPE_LINE,
		D3D12_PRIMITIVE_TOPOLOGY_TYPE_PATCH, D3D12_PRIMITIVE_TOPOLOGY_TYPE_POINT, D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
		D3D12_RESOURCE_STATE_ALL_SHADER_RESOURCE, D3D12_RESOURCE_STATE_COMMON, D3D12_RESOURCE_STATE_COPY_DEST,
		D3D12_RESOURCE_STATE_COPY_SOURCE, D3D12_RESOURCE_STATE_DEPTH_READ, D3D12_RESOURCE_STATE_DEPTH_WRITE,
		D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE,
		D3D12_RESOURCE_STATE_PRESENT, D3D12_RESOURCE_STATE_RENDER_TARGET, D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
		D3D12_RESOURCE_STATES, D3D12_STENCIL_OP, D3D12_STENCIL_OP_DECR, D3D12_STENCIL_OP_DECR_SAT, D3D12_STENCIL_OP_INCR,
		D3D12_STENCIL_OP_INCR_SAT, D3D12_STENCIL_OP_INVERT, D3D12_STENCIL_OP_KEEP, D3D12_STENCIL_OP_REPLACE,
		D3D12_STENCIL_OP_ZERO, D3D12_TEXTURE_ADDRESS_MODE, D3D12_TEXTURE_ADDRESS_MODE_BORDER,
		D3D12_TEXTURE_ADDRESS_MODE_CLAMP, D3D12_TEXTURE_ADDRESS_MODE_MIRROR, D3D12_TEXTURE_ADDRESS_MODE_MIRROR_ONCE,
		D3D12_TEXTURE_ADDRESS_MODE_WRAP,
	},
	Dxgi::Common::{
		DXGI_FORMAT, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_B8G8R8A8_UNORM_SRGB, DXGI_FORMAT_BC5_UNORM,
		DXGI_FORMAT_BC7_UNORM, DXGI_FORMAT_BC7_UNORM_SRGB, DXGI_FORMAT_D16_UNORM, DXGI_FORMAT_D24_UNORM_S8_UINT,
		DXGI_FORMAT_D32_FLOAT, DXGI_FORMAT_D32_FLOAT_S8X24_UINT, DXGI_FORMAT_R16_FLOAT, DXGI_FORMAT_R16_SINT,
		DXGI_FORMAT_R16_SNORM, DXGI_FORMAT_R16_TYPELESS, DXGI_FORMAT_R16_UINT, DXGI_FORMAT_R16_UNORM,
		DXGI_FORMAT_R16G16_FLOAT, DXGI_FORMAT_R16G16_SINT, DXGI_FORMAT_R16G16_SNORM, DXGI_FORMAT_R16G16_UINT,
		DXGI_FORMAT_R16G16_UNORM, DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_FORMAT_R16G16B16A16_SINT,
		DXGI_FORMAT_R16G16B16A16_SNORM, DXGI_FORMAT_R16G16B16A16_UINT, DXGI_FORMAT_R16G16B16A16_UNORM,
		DXGI_FORMAT_R24_UNORM_X8_TYPELESS, DXGI_FORMAT_R24G8_TYPELESS, DXGI_FORMAT_R32_FLOAT,
		DXGI_FORMAT_R32_FLOAT_X8X24_TYPELESS, DXGI_FORMAT_R32_SINT, DXGI_FORMAT_R32_TYPELESS, DXGI_FORMAT_R32_UINT,
		DXGI_FORMAT_R32G32_FLOAT, DXGI_FORMAT_R32G32_SINT, DXGI_FORMAT_R32G32_UINT, DXGI_FORMAT_R32G32B32_FLOAT,
		DXGI_FORMAT_R32G32B32_SINT, DXGI_FORMAT_R32G32B32_UINT, DXGI_FORMAT_R32G32B32A32_FLOAT,
		DXGI_FORMAT_R32G32B32A32_SINT, DXGI_FORMAT_R32G32B32A32_UINT, DXGI_FORMAT_R32G8X24_TYPELESS, DXGI_FORMAT_R8_SINT,
		DXGI_FORMAT_R8_SNORM, DXGI_FORMAT_R8_UINT, DXGI_FORMAT_R8_UNORM, DXGI_FORMAT_R8G8_SINT, DXGI_FORMAT_R8G8_SNORM,
		DXGI_FORMAT_R8G8_UINT, DXGI_FORMAT_R8G8_UNORM, DXGI_FORMAT_R8G8B8A8_SINT, DXGI_FORMAT_R8G8B8A8_SNORM,
		DXGI_FORMAT_R8G8B8A8_UINT, DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_FORMAT_R8G8B8A8_UNORM_SRGB, DXGI_FORMAT_UNKNOWN,
	},
};


pub(crate) fn to_dxgi_format(format: Format) -> DXGI_FORMAT {
	match format {
		Format::Undefined => DXGI_FORMAT_UNKNOWN,

		Format::Int8U => DXGI_FORMAT_R8_UINT,
		Format::Int8S => DXGI_FORMAT_R8_SINT,
		Format::Norm8U => DXGI_FORMAT_R8_UNORM,
		Format::Norm8S => DXGI_FORMAT_R8_SNORM,

		Format::V2Int8U => DXGI_FORMAT_R8G8_UINT,
		Format::V2Int8S => DXGI_FORMAT_R8G8_SINT,
		Format::V2Norm8U => DXGI_FORMAT_R8G8_UNORM,
		Format::V2Norm8S => DXGI_FORMAT_R8G8_SNORM,

		Format::V3Int8U | Format::V3Int8S | Format::V3Norm8U | Format::V3Norm8S => DXGI_FORMAT_UNKNOWN,

		Format::V4Int8U => DXGI_FORMAT_R8G8B8A8_UINT,
		Format::V4Int8S => DXGI_FORMAT_R8G8B8A8_SINT,
		Format::V4Norm8U => DXGI_FORMAT_R8G8B8A8_UNORM,
		Format::V4Norm8S => DXGI_FORMAT_R8G8B8A8_SNORM,

		Format::Int16U => DXGI_FORMAT_R16_UINT,
		Format::Int16S => DXGI_FORMAT_R16_SINT,
		Format::Norm16U => DXGI_FORMAT_R16_UNORM,
		Format::Norm16S => DXGI_FORMAT_R16_SNORM,
		Format::Float16 => DXGI_FORMAT_R16_FLOAT,

		Format::V2Int16U => DXGI_FORMAT_R16G16_UINT,
		Format::V2Int16S => DXGI_FORMAT_R16G16_SINT,
		Format::V2Norm16U => DXGI_FORMAT_R16G16_UNORM,
		Format::V2Norm16S => DXGI_FORMAT_R16G16_SNORM,
		Format::V2Float16 => DXGI_FORMAT_R16G16_FLOAT,

		Format::V3Int16U | Format::V3Int16S | Format::V3Norm16U | Format::V3Norm16S | Format::V3Float16 => DXGI_FORMAT_UNKNOWN,

		Format::V4Int16U => DXGI_FORMAT_R16G16B16A16_UINT,
		Format::V4Int16S => DXGI_FORMAT_R16G16B16A16_SINT,
		Format::V4Norm16U => DXGI_FORMAT_R16G16B16A16_UNORM,
		Format::V4Norm16S => DXGI_FORMAT_R16G16B16A16_SNORM,
		Format::V4Float16 => DXGI_FORMAT_R16G16B16A16_FLOAT,

		Format::Int32U => DXGI_FORMAT_R32_UINT,
		Format::Int32S => DXGI_FORMAT_R32_SINT,
		Format::Float32 => DXGI_FORMAT_R32_FLOAT,

		Format::V2Int32U => DXGI_FORMAT_R32G32_UINT,
		Format::V2Int32S => DXGI_FORMAT_R32G32_SINT,
		Format::V2Float32 => DXGI_FORMAT_R32G32_FLOAT,

		Format::V3Int32U => DXGI_FORMAT_R32G32B32_UINT,
		Format::V3Int32S => DXGI_FORMAT_R32G32B32_SINT,
		Format::V3Float32 => DXGI_FORMAT_R32G32B32_FLOAT,

		Format::V4Int32U => DXGI_FORMAT_R32G32B32A32_UINT,
		Format::V4Int32S => DXGI_FORMAT_R32G32B32A32_SINT,
		Format::V4Float32 => DXGI_FORMAT_R32G32B32A32_FLOAT,

		Format::Int64U
		| Format::Int64S
		| Format::Float64
		| Format::V2Int64U
		| Format::V2Int64S
		| Format::V2Float64
		| Format::V3Int64U
		| Format::V3Int64S
		| Format::V3Float64
		| Format::V4Int64U
		| Format::V4Int64S
		| Format::V4Float64 => DXGI_FORMAT_UNKNOWN,

		Format::RGBA8Srgb => DXGI_FORMAT_R8G8B8A8_UNORM_SRGB,
		Format::BGRA8Unorm => DXGI_FORMAT_B8G8R8A8_UNORM,
		Format::BGRA8Srgb => DXGI_FORMAT_B8G8R8A8_UNORM_SRGB,

		Format::Bc5Unorm => DXGI_FORMAT_BC5_UNORM,
		Format::Bc7Unorm => DXGI_FORMAT_BC7_UNORM,
		Format::Bc7Srgb => DXGI_FORMAT_BC7_UNORM_SRGB,
		Format::Astc4x4Unorm | Format::Astc4x4Srgb => DXGI_FORMAT_UNKNOWN,

		Format::Depth16 => DXGI_FORMAT_D16_UNORM,
		Format::Depth32f => DXGI_FORMAT_D32_FLOAT,
		Format::Depth24Stencil8 => DXGI_FORMAT_D24_UNORM_S8_UINT,
		Format::Depth32fStencil8 => DXGI_FORMAT_D32_FLOAT_S8X24_UINT,
	}
}

pub(crate) fn is_depth_format(format: Format) -> bool {
	matches!(
		format,
		Format::Depth16 | Format::Depth32f | Format::Depth24Stencil8 | Format::Depth32fStencil8
	)
}

pub(crate) fn to_dxgi_typeless_depth(format: Format) -> DXGI_FORMAT {
	match format {
		Format::Depth16 => DXGI_FORMAT_R16_TYPELESS,
		Format::Depth32f => DXGI_FORMAT_R32_TYPELESS,
		Format::Depth24Stencil8 => DXGI_FORMAT_R24G8_TYPELESS,
		Format::Depth32fStencil8 => DXGI_FORMAT_R32G8X24_TYPELESS,
		_ => to_dxgi_format(format),
	}
}

pub(crate) fn to_dxgi_srv_format(format: Format) -> DXGI_FORMAT {
	match format {
		Format::Depth16 => DXGI_FORMAT_R16_UNORM,
		Format::Depth32f => DXGI_FORMAT_R32_FLOAT,
		Format::Depth24Stencil8 => DXGI_FORMAT_R24_UNORM_X8_TYPELESS,
		Format::Depth32fStencil8 => DXGI_FORMAT_R32_FLOAT_X8X24_TYPELESS,
		_ => to_dxgi_format(format),
	}
}

pub(crate) fn format_bytes_per_pixel(format: Format) -> u32 {
	match format {
		Format::Int8U | Format::Int8S | Format::Norm8U | Format::Norm8S => 1,
		Format::V2Int8U
		| Format::V2Int8S
		| Format::V2Norm8U
		| Format::V2Norm8S
		| Format::Int16U
		| Format::Int16S
		| Format::Norm16U
		| Format::Norm16S
		| Format::Float16
		| Format::Depth16 => 2,
		Format::V4Int8U
		| Format::V4Int8S
		| Format::V4Norm8U
		| Format::V4Norm8S
		| Format::V2Int16U
		| Format::V2Int16S
		| Format::V2Norm16U
		| Format::V2Norm16S
		| Format::V2Float16
		| Format::Int32U
		| Format::Int32S
		| Format::Float32
		| Format::RGBA8Srgb
		| Format::BGRA8Unorm
		| Format::BGRA8Srgb
		| Format::Depth32f
		| Format::Depth24Stencil8 => 4,
		Format::V4Int16U
		| Format::V4Int16S
		| Format::V4Norm16U
		| Format::V4Norm16S
		| Format::V4Float16
		| Format::V2Int32U
		| Format::V2Int32S
		| Format::V2Float32
		| Format::Depth32fStencil8 => 8,
		Format::V3Int32U | Format::V3Int32S | Format::V3Float32 => 12,
		Format::V4Int32U | Format::V4Int32S | Format::V4Float32 => 16,
		_ => 4,
	}
}

pub(crate) fn to_d3d12_state(layout: ImageLayout) -> D3D12_RESOURCE_STATES {
	match layout {
		ImageLayout::Undefined => D3D12_RESOURCE_STATE_COMMON,
		ImageLayout::General => D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
		ImageLayout::ColorAttachment => D3D12_RESOURCE_STATE_RENDER_TARGET,
		ImageLayout::DepthAttachment | ImageLayout::DepthStencilAttachment => D3D12_RESOURCE_STATE_DEPTH_WRITE,
		ImageLayout::DepthReadOnly => D3D12_RESOURCE_STATE_DEPTH_READ | D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE,
		ImageLayout::ShaderReadOnly => D3D12_RESOURCE_STATE_ALL_SHADER_RESOURCE,
		ImageLayout::TransferSrc => D3D12_RESOURCE_STATE_COPY_SOURCE,
		ImageLayout::TransferDst => D3D12_RESOURCE_STATE_COPY_DEST,
		ImageLayout::PresentSrc => D3D12_RESOURCE_STATE_PRESENT,
	}
}

pub(crate) fn to_d3d12_filter(
	mag: SamplerFilter,
	min: SamplerFilter,
	mip: SamplerMipmapMode,
	has_compare: bool,
) -> D3D12_FILTER {
	let is_min_lin = min != SamplerFilter::Nearest;
	let is_mag_lin = mag != SamplerFilter::Nearest;
	let is_mip_lin = mip != SamplerMipmapMode::Nearest;

	if has_compare {
		match (is_min_lin, is_mag_lin, is_mip_lin) {
			(false, false, false) => D3D12_FILTER_COMPARISON_MIN_MAG_MIP_POINT,
			(true, true, false) => D3D12_FILTER_COMPARISON_MIN_MAG_LINEAR_MIP_POINT,
			_ => D3D12_FILTER_COMPARISON_MIN_MAG_MIP_LINEAR,
		}
	} else {
		match (is_min_lin, is_mag_lin, is_mip_lin) {
			(false, false, false) => D3D12_FILTER_MIN_MAG_MIP_POINT,
			(false, true, false) => D3D12_FILTER_MIN_POINT_MAG_LINEAR_MIP_POINT,
			(false, true, true) => D3D12_FILTER_MIN_POINT_MAG_MIP_LINEAR,
			(true, false, true) => D3D12_FILTER_MIN_MAG_POINT_MIP_LINEAR,
			(true, true, false) => D3D12_FILTER_MIN_MAG_LINEAR_MIP_POINT,
			_ => D3D12_FILTER_MIN_MAG_MIP_LINEAR,
		}
	}
}

pub(crate) fn to_d3d12_address_mode(mode: SamplerAddressMode) -> D3D12_TEXTURE_ADDRESS_MODE {
	match mode {
		SamplerAddressMode::Repeat => D3D12_TEXTURE_ADDRESS_MODE_WRAP,
		SamplerAddressMode::MirroredRepeat => D3D12_TEXTURE_ADDRESS_MODE_MIRROR,
		SamplerAddressMode::ClampToEdge => D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
		SamplerAddressMode::ClampToBorder => D3D12_TEXTURE_ADDRESS_MODE_BORDER,
		SamplerAddressMode::MirrorClampToEdge => D3D12_TEXTURE_ADDRESS_MODE_MIRROR_ONCE,
	}
}

pub(crate) fn to_d3d12_compare_func(op: CompareOp) -> D3D12_COMPARISON_FUNC {
	match op {
		CompareOp::Never => D3D12_COMPARISON_FUNC_NEVER,
		CompareOp::Less => D3D12_COMPARISON_FUNC_LESS,
		CompareOp::Equal => D3D12_COMPARISON_FUNC_EQUAL,
		CompareOp::LessOrEqual => D3D12_COMPARISON_FUNC_LESS_EQUAL,
		CompareOp::Greater => D3D12_COMPARISON_FUNC_GREATER,
		CompareOp::NotEqual => D3D12_COMPARISON_FUNC_NOT_EQUAL,
		CompareOp::GreaterOrEqual => D3D12_COMPARISON_FUNC_GREATER_EQUAL,
		CompareOp::Always => D3D12_COMPARISON_FUNC_ALWAYS,
	}
}

pub(crate) fn to_d3d12_border_color(color: BorderColor) -> [f32; 4] {
	match color {
		BorderColor::FloatTransparentBlack | BorderColor::IntTransparentBlack => [0.0, 0.0, 0.0, 0.0],
		BorderColor::FloatOpaqueBlack | BorderColor::IntOpaqueBlack => [0.0, 0.0, 0.0, 1.0],
		BorderColor::FloatOpaqueWhite | BorderColor::IntOpaqueWhite => [1.0, 1.0, 1.0, 1.0],
	}
}

pub(crate) fn to_d3d12_blend(f: BlendFactor) -> D3D12_BLEND {
	match f {
		BlendFactor::Zero => D3D12_BLEND_ZERO,
		BlendFactor::One => D3D12_BLEND_ONE,
		BlendFactor::SrcAlpha => D3D12_BLEND_SRC_ALPHA,
		BlendFactor::OneMinusSrcAlpha => D3D12_BLEND_INV_SRC_ALPHA,
		BlendFactor::DstAlpha => D3D12_BLEND_DEST_ALPHA,
		BlendFactor::OneMinusDstAlpha => D3D12_BLEND_INV_DEST_ALPHA,
		BlendFactor::SrcColor => D3D12_BLEND_SRC_COLOR,
		BlendFactor::OneMinusSrcColor => D3D12_BLEND_INV_SRC_COLOR,
	}
}

pub(crate) fn to_d3d12_blend_op(op: BlendOp) -> D3D12_BLEND_OP {
	match op {
		BlendOp::Add => D3D12_BLEND_OP_ADD,
		BlendOp::Subtract => D3D12_BLEND_OP_SUBTRACT,
		BlendOp::ReverseSubtract => D3D12_BLEND_OP_REV_SUBTRACT,
		BlendOp::Min => D3D12_BLEND_OP_MIN,
		BlendOp::Max => D3D12_BLEND_OP_MAX,
	}
}

pub(crate) fn to_d3d12_write_mask(mask: ColorWriteMask) -> u8 {
	let mut out = 0u8;
	if mask.contains(ColorWriteMask::R) {
		out |= D3D12_COLOR_WRITE_ENABLE_RED.0 as u8;
	}
	if mask.contains(ColorWriteMask::G) {
		out |= D3D12_COLOR_WRITE_ENABLE_GREEN.0 as u8;
	}
	if mask.contains(ColorWriteMask::B) {
		out |= D3D12_COLOR_WRITE_ENABLE_BLUE.0 as u8;
	}
	if mask.contains(ColorWriteMask::A) {
		out |= D3D12_COLOR_WRITE_ENABLE_ALPHA.0 as u8;
	}
	if out == 0xF {
		return D3D12_COLOR_WRITE_ENABLE_ALL.0 as u8;
	}
	out
}

pub(crate) fn to_d3d12_cull_mode(mode: CullMode) -> D3D12_CULL_MODE {
	match mode {
		CullMode::None => D3D12_CULL_MODE_NONE,
		CullMode::Front => D3D12_CULL_MODE_FRONT,
		CullMode::Back => D3D12_CULL_MODE_BACK,
	}
}

pub(crate) fn to_d3d12_topology_type(t: PrimitiveTopology) -> D3D12_PRIMITIVE_TOPOLOGY_TYPE {
	match t {
		PrimitiveTopology::PointList => D3D12_PRIMITIVE_TOPOLOGY_TYPE_POINT,
		PrimitiveTopology::LineList | PrimitiveTopology::LineStrip => D3D12_PRIMITIVE_TOPOLOGY_TYPE_LINE,
		PrimitiveTopology::TriangleList | PrimitiveTopology::TriangleStrip | PrimitiveTopology::TriangleFan => {
			D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE
		}
		PrimitiveTopology::PatchList => D3D12_PRIMITIVE_TOPOLOGY_TYPE_PATCH,
	}
}

pub(crate) fn to_d3d12_primitive_topology(t: PrimitiveTopology) -> D3D_PRIMITIVE_TOPOLOGY {
	match t {
		PrimitiveTopology::PointList => D3D_PRIMITIVE_TOPOLOGY_POINTLIST,
		PrimitiveTopology::LineList => D3D_PRIMITIVE_TOPOLOGY_LINELIST,
		PrimitiveTopology::LineStrip => D3D_PRIMITIVE_TOPOLOGY_LINESTRIP,
		PrimitiveTopology::TriangleList | PrimitiveTopology::TriangleFan => D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST,
		PrimitiveTopology::TriangleStrip => D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP,
		PrimitiveTopology::PatchList => D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST,
	}
}

pub(crate) fn to_d3d12_stencil_op(op: StencilOp) -> D3D12_STENCIL_OP {
	match op {
		StencilOp::Keep => D3D12_STENCIL_OP_KEEP,
		StencilOp::Zero => D3D12_STENCIL_OP_ZERO,
		StencilOp::Replace => D3D12_STENCIL_OP_REPLACE,
		StencilOp::IncrementAndClamp => D3D12_STENCIL_OP_INCR_SAT,
		StencilOp::DecrementAndClamp => D3D12_STENCIL_OP_DECR_SAT,
		StencilOp::Invert => D3D12_STENCIL_OP_INVERT,
		StencilOp::IncrementAndWrap => D3D12_STENCIL_OP_INCR,
		StencilOp::DecrementAndWrap => D3D12_STENCIL_OP_DECR,
	}
}

pub(crate) fn msaa_count(samples: MsaaSamples) -> u32 {
	samples.count()
}

pub(crate) fn to_dxgi_index_format(ty: IndexType) -> DXGI_FORMAT {
	match ty {
		IndexType::Uint16 => DXGI_FORMAT_R16_UINT,
		IndexType::Uint32 => DXGI_FORMAT_R32_UINT,
	}
}
