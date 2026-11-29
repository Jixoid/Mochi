/*
	This file is part of QAOS

	This file is licensed under the GNU General Public License version 3 (GPL3).

	You should have received a copy of the GNU General Public License
	along with QAOS. If not, see <https://www.gnu.org/licenses/>.

	Copyright (c) 2025-2026 by Kadir Aydın.
*/


use ash::vk;

use mochi_rhi::{
	BufferUsage, CullMode, Format, ImageTiling, ImageUsage, IndexType, MsaaSamples, PolygonMode, PrimitiveTopology, SamplerAddressMode,
	SamplerFilter, ShaderStage,
};


#[inline]
pub fn to_vk_format(f: Format) -> vk::Format {
	match f {
		Format::Undefined => vk::Format::UNDEFINED,

		// 8-bit
		Format::Int8U => vk::Format::R8_UINT,
		Format::Int8S => vk::Format::R8_SINT,
		Format::Norm8U => vk::Format::R8_UNORM,
		Format::Norm8S => vk::Format::R8_SNORM,

		Format::V2Int8U => vk::Format::R8G8_UINT,
		Format::V2Int8S => vk::Format::R8G8_SINT,
		Format::V2Norm8U => vk::Format::R8G8_UNORM,
		Format::V2Norm8S => vk::Format::R8G8_SNORM,

		Format::V3Int8U => vk::Format::R8G8B8_UINT,
		Format::V3Int8S => vk::Format::R8G8B8_SINT,
		Format::V3Norm8U => vk::Format::R8G8B8_UNORM,
		Format::V3Norm8S => vk::Format::R8G8B8_SNORM,

		Format::V4Int8U => vk::Format::R8G8B8A8_UINT,
		Format::V4Int8S => vk::Format::R8G8B8A8_SINT,
		Format::V4Norm8U => vk::Format::R8G8B8A8_UNORM,
		Format::V4Norm8S => vk::Format::R8G8B8A8_SNORM,

		// 16-bit
		Format::Int16U => vk::Format::R16_UINT,
		Format::Int16S => vk::Format::R16_SINT,
		Format::Norm16U => vk::Format::R16_UNORM,
		Format::Norm16S => vk::Format::R16_SNORM,
		Format::Float16 => vk::Format::R16_SFLOAT,

		Format::V2Int16U => vk::Format::R16G16_UINT,
		Format::V2Int16S => vk::Format::R16G16_SINT,
		Format::V2Norm16U => vk::Format::R16G16_UNORM,
		Format::V2Norm16S => vk::Format::R16G16_SNORM,
		Format::V2Float16 => vk::Format::R16G16_SFLOAT,

		Format::V3Int16U => vk::Format::R16G16B16_UINT,
		Format::V3Int16S => vk::Format::R16G16B16_SINT,
		Format::V3Norm16U => vk::Format::R16G16B16_UNORM,
		Format::V3Norm16S => vk::Format::R16G16B16_SNORM,
		Format::V3Float16 => vk::Format::R16G16B16_SFLOAT,

		Format::V4Int16U => vk::Format::R16G16B16A16_UINT,
		Format::V4Int16S => vk::Format::R16G16B16A16_SINT,
		Format::V4Norm16U => vk::Format::R16G16B16A16_UNORM,
		Format::V4Norm16S => vk::Format::R16G16B16A16_SNORM,
		Format::V4Float16 => vk::Format::R16G16B16A16_SFLOAT,

		// 32-bit
		Format::Int32U => vk::Format::R32_UINT,
		Format::Int32S => vk::Format::R32_SINT,
		Format::Float32 => vk::Format::R32_SFLOAT,

		Format::V2Int32U => vk::Format::R32G32_UINT,
		Format::V2Int32S => vk::Format::R32G32_SINT,
		Format::V2Float32 => vk::Format::R32G32_SFLOAT,

		Format::V3Int32U => vk::Format::R32G32B32_UINT,
		Format::V3Int32S => vk::Format::R32G32B32_SINT,
		Format::V3Float32 => vk::Format::R32G32B32_SFLOAT,

		Format::V4Int32U => vk::Format::R32G32B32A32_UINT,
		Format::V4Int32S => vk::Format::R32G32B32A32_SINT,
		Format::V4Float32 => vk::Format::R32G32B32A32_SFLOAT,

		// 64-bit
		Format::Int64U => vk::Format::R64_UINT,
		Format::Int64S => vk::Format::R64_SINT,
		Format::Float64 => vk::Format::R64_SFLOAT,

		Format::V2Int64U => vk::Format::R64G64_UINT,
		Format::V2Int64S => vk::Format::R64G64_SINT,
		Format::V2Float64 => vk::Format::R64G64_SFLOAT,

		Format::V3Int64U => vk::Format::R64G64B64_UINT,
		Format::V3Int64S => vk::Format::R64G64B64_SINT,
		Format::V3Float64 => vk::Format::R64G64B64_SFLOAT,

		Format::V4Int64U => vk::Format::R64G64B64A64_UINT,
		Format::V4Int64S => vk::Format::R64G64B64A64_SINT,
		Format::V4Float64 => vk::Format::R64G64B64A64_SFLOAT,

		// Image/Texture
		Format::RGBA8Srgb => vk::Format::R8G8B8A8_SRGB,
		Format::BGRA8Unorm => vk::Format::B8G8R8A8_UNORM,
		Format::BGRA8Srgb => vk::Format::B8G8R8A8_SRGB,

		// Depth/Stencil
		Format::Depth16 => vk::Format::D16_UNORM,
		Format::Depth32f => vk::Format::D32_SFLOAT,
		Format::Depth24Stencil8 => vk::Format::D24_UNORM_S8_UINT,
		Format::Depth32fStencil8 => vk::Format::D32_SFLOAT_S8_UINT,
	}
}

#[inline]
pub fn from_vk_format(f: vk::Format) -> Format {
	match f {
		vk::Format::UNDEFINED => Format::Undefined,

		// 8-bit
		vk::Format::R8_UINT => Format::Int8U,
		vk::Format::R8_SINT => Format::Int8S,
		vk::Format::R8_UNORM => Format::Norm8U,
		vk::Format::R8_SNORM => Format::Norm8S,

		vk::Format::R8G8_UINT => Format::V2Int8U,
		vk::Format::R8G8_SINT => Format::V2Int8S,
		vk::Format::R8G8_UNORM => Format::V2Norm8U,
		vk::Format::R8G8_SNORM => Format::V2Norm8S,

		vk::Format::R8G8B8_UINT => Format::V3Int8U,
		vk::Format::R8G8B8_SINT => Format::V3Int8S,
		vk::Format::R8G8B8_UNORM => Format::V3Norm8U,
		vk::Format::R8G8B8_SNORM => Format::V3Norm8S,

		vk::Format::R8G8B8A8_UINT => Format::V4Int8U,
		vk::Format::R8G8B8A8_SINT => Format::V4Int8S,
		vk::Format::R8G8B8A8_UNORM => Format::V4Norm8U,
		vk::Format::R8G8B8A8_SNORM => Format::V4Norm8S,

		// 16-bit
		vk::Format::R16_UINT => Format::Int16U,
		vk::Format::R16_SINT => Format::Int16S,
		vk::Format::R16_UNORM => Format::Norm16U,
		vk::Format::R16_SNORM => Format::Norm16S,
		vk::Format::R16_SFLOAT => Format::Float16,

		vk::Format::R16G16_UINT => Format::V2Int16U,
		vk::Format::R16G16_SINT => Format::V2Int16S,
		vk::Format::R16G16_UNORM => Format::V2Norm16U,
		vk::Format::R16G16_SNORM => Format::V2Norm16S,
		vk::Format::R16G16_SFLOAT => Format::V2Float16,

		vk::Format::R16G16B16_UINT => Format::V3Int16U,
		vk::Format::R16G16B16_SINT => Format::V3Int16S,
		vk::Format::R16G16B16_UNORM => Format::V3Norm16U,
		vk::Format::R16G16B16_SNORM => Format::V3Norm16S,
		vk::Format::R16G16B16_SFLOAT => Format::V3Float16,

		vk::Format::R16G16B16A16_UINT => Format::V4Int16U,
		vk::Format::R16G16B16A16_SINT => Format::V4Int16S,
		vk::Format::R16G16B16A16_UNORM => Format::V4Norm16U,
		vk::Format::R16G16B16A16_SNORM => Format::V4Norm16S,
		vk::Format::R16G16B16A16_SFLOAT => Format::V4Float16,

		// 32-bit
		vk::Format::R32_UINT => Format::Int32U,
		vk::Format::R32_SINT => Format::Int32S,
		vk::Format::R32_SFLOAT => Format::Float32,

		vk::Format::R32G32_UINT => Format::V2Int32U,
		vk::Format::R32G32_SINT => Format::V2Int32S,
		vk::Format::R32G32_SFLOAT => Format::V2Float32,

		vk::Format::R32G32B32_UINT => Format::V3Int32U,
		vk::Format::R32G32B32_SINT => Format::V3Int32S,
		vk::Format::R32G32B32_SFLOAT => Format::V3Float32,

		vk::Format::R32G32B32A32_UINT => Format::V4Int32U,
		vk::Format::R32G32B32A32_SINT => Format::V4Int32S,
		vk::Format::R32G32B32A32_SFLOAT => Format::V4Float32,

		// 64-bit
		vk::Format::R64_UINT => Format::Int64U,
		vk::Format::R64_SINT => Format::Int64S,
		vk::Format::R64_SFLOAT => Format::Float64,

		vk::Format::R64G64_UINT => Format::V2Int64U,
		vk::Format::R64G64_SINT => Format::V2Int64S,
		vk::Format::R64G64_SFLOAT => Format::V2Float64,

		vk::Format::R64G64B64_UINT => Format::V3Int64U,
		vk::Format::R64G64B64_SINT => Format::V3Int64S,
		vk::Format::R64G64B64_SFLOAT => Format::V3Float64,

		vk::Format::R64G64B64A64_UINT => Format::V4Int64U,
		vk::Format::R64G64B64A64_SINT => Format::V4Int64S,
		vk::Format::R64G64B64A64_SFLOAT => Format::V4Float64,

		// Image/Texture
		vk::Format::R8G8B8A8_SRGB => Format::RGBA8Srgb,
		vk::Format::B8G8R8A8_UNORM => Format::BGRA8Unorm,
		vk::Format::B8G8R8A8_SRGB => Format::BGRA8Srgb,

		// Depth/Stencil
		vk::Format::D16_UNORM => Format::Depth16,
		vk::Format::D32_SFLOAT => Format::Depth32f,
		vk::Format::D24_UNORM_S8_UINT => Format::Depth24Stencil8,
		vk::Format::D32_SFLOAT_S8_UINT => Format::Depth32fStencil8,

		_ => Format::Undefined,
	}
}

#[inline]
pub fn to_vk_buffer_usage(u: BufferUsage) -> vk::BufferUsageFlags {
	let mut out = vk::BufferUsageFlags::empty();
	if u.contains(BufferUsage::TransferSrc) {
		out |= vk::BufferUsageFlags::TRANSFER_SRC;
	}
	if u.contains(BufferUsage::TransferDst) {
		out |= vk::BufferUsageFlags::TRANSFER_DST;
	}
	if u.contains(BufferUsage::UniformBuffer) {
		out |= vk::BufferUsageFlags::UNIFORM_BUFFER;
	}
	if u.contains(BufferUsage::StorageBuffer) {
		out |= vk::BufferUsageFlags::STORAGE_BUFFER;
	}
	if u.contains(BufferUsage::IndexBuffer) {
		out |= vk::BufferUsageFlags::INDEX_BUFFER;
	}
	if u.contains(BufferUsage::VertexBuffer) {
		out |= vk::BufferUsageFlags::VERTEX_BUFFER;
	}
	if u.contains(BufferUsage::IndirectBuffer) {
		out |= vk::BufferUsageFlags::INDIRECT_BUFFER;
	}
	if u.contains(BufferUsage::DeviceAddress) {
		out |= vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS;
	}
	if u.contains(BufferUsage::SamplerDescriptorBuffer) {
		out |= vk::BufferUsageFlags::SAMPLER_DESCRIPTOR_BUFFER_EXT;
	}
	if u.contains(BufferUsage::ResourceDescriptorBuffer) {
		out |= vk::BufferUsageFlags::RESOURCE_DESCRIPTOR_BUFFER_EXT;
	}
	if u.contains(BufferUsage::DescriptorHeap) {
		out |= vk::BufferUsageFlags::RESOURCE_DESCRIPTOR_BUFFER_EXT | vk::BufferUsageFlags::SAMPLER_DESCRIPTOR_BUFFER_EXT;
	}
	out
}

#[inline]
pub fn to_vk_image_usage(u: ImageUsage) -> vk::ImageUsageFlags {
	let mut out = vk::ImageUsageFlags::empty();
	if u.contains(ImageUsage::TransferSrc) {
		out |= vk::ImageUsageFlags::TRANSFER_SRC;
	}
	if u.contains(ImageUsage::TransferDst) {
		out |= vk::ImageUsageFlags::TRANSFER_DST;
	}
	if u.contains(ImageUsage::Sampled) {
		out |= vk::ImageUsageFlags::SAMPLED;
	}
	if u.contains(ImageUsage::Storage) {
		out |= vk::ImageUsageFlags::STORAGE;
	}
	if u.contains(ImageUsage::ColorAttachment) {
		out |= vk::ImageUsageFlags::COLOR_ATTACHMENT;
	}
	if u.contains(ImageUsage::DepthStencilAttachment) {
		out |= vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT;
	}
	if u.contains(ImageUsage::TransientAttachment) {
		out |= vk::ImageUsageFlags::TRANSIENT_ATTACHMENT;
	}
	if u.contains(ImageUsage::InputAttachment) {
		out |= vk::ImageUsageFlags::INPUT_ATTACHMENT;
	}
	if u.contains(ImageUsage::HostTransfer) {
		out |= vk::ImageUsageFlags::HOST_TRANSFER_EXT;
	}
	if u.contains(ImageUsage::VideoDecodeDst) {
		out |= vk::ImageUsageFlags::VIDEO_DECODE_DST_KHR;
	}
	if u.contains(ImageUsage::VideoDecodeSrc) {
		out |= vk::ImageUsageFlags::VIDEO_DECODE_SRC_KHR;
	}
	if u.contains(ImageUsage::VideoDecodeDpb) {
		out |= vk::ImageUsageFlags::VIDEO_DECODE_DPB_KHR;
	}
	if u.contains(ImageUsage::FragmentDensityMap) {
		out |= vk::ImageUsageFlags::FRAGMENT_DENSITY_MAP_EXT;
	}
	if u.contains(ImageUsage::FragmentShadingRateAttachment) {
		out |= vk::ImageUsageFlags::FRAGMENT_SHADING_RATE_ATTACHMENT_KHR;
	}
	if u.contains(ImageUsage::VideoEncodeDst) {
		out |= vk::ImageUsageFlags::VIDEO_ENCODE_DST_KHR;
	}
	if u.contains(ImageUsage::VideoEncodeSrc) {
		out |= vk::ImageUsageFlags::VIDEO_ENCODE_SRC_KHR;
	}
	if u.contains(ImageUsage::VideoEncodeDpb) {
		out |= vk::ImageUsageFlags::VIDEO_ENCODE_DPB_KHR;
	}
	if u.contains(ImageUsage::AttachmentFeedbackLoop) {
		out |= vk::ImageUsageFlags::ATTACHMENT_FEEDBACK_LOOP_EXT;
	}
	out
}

#[inline]
pub fn to_vk_image_tiling(t: ImageTiling) -> vk::ImageTiling {
	match t {
		ImageTiling::Optimal => vk::ImageTiling::OPTIMAL,
		ImageTiling::Linear => vk::ImageTiling::LINEAR,
	}
}

#[inline]
pub fn to_vk_address_mode(m: SamplerAddressMode) -> vk::SamplerAddressMode {
	match m {
		SamplerAddressMode::Repeat => vk::SamplerAddressMode::REPEAT,
		SamplerAddressMode::MirroredRepeat => vk::SamplerAddressMode::MIRRORED_REPEAT,
		SamplerAddressMode::ClampToEdge => vk::SamplerAddressMode::CLAMP_TO_EDGE,
		SamplerAddressMode::ClampToBorder => vk::SamplerAddressMode::CLAMP_TO_BORDER,
		SamplerAddressMode::MirrorClampToEdge => vk::SamplerAddressMode::MIRROR_CLAMP_TO_EDGE,
	}
}

#[inline]
pub fn to_vk_filter(f: SamplerFilter) -> vk::Filter {
	match f {
		SamplerFilter::Nearest => vk::Filter::NEAREST,
		SamplerFilter::Linear => vk::Filter::LINEAR,
		SamplerFilter::Cubic => vk::Filter::CUBIC_IMG,
	}
}

#[inline]
pub fn to_vk_shader_stage(s: ShaderStage) -> vk::ShaderStageFlags {
	let mut out = vk::ShaderStageFlags::empty();
	if s.contains(ShaderStage::Vertex) {
		out |= vk::ShaderStageFlags::VERTEX;
	}
	if s.contains(ShaderStage::Pixel) {
		out |= vk::ShaderStageFlags::FRAGMENT;
	}
	if s.contains(ShaderStage::Compute) {
		out |= vk::ShaderStageFlags::COMPUTE;
	}
	if s.contains(ShaderStage::Task) {
		out |= vk::ShaderStageFlags::TASK_EXT;
	}
	if s.contains(ShaderStage::Mesh) {
		out |= vk::ShaderStageFlags::MESH_EXT;
	}
	if s.contains(ShaderStage::RayGen) {
		out |= vk::ShaderStageFlags::RAYGEN_KHR;
	}
	if s.contains(ShaderStage::AnyHit) {
		out |= vk::ShaderStageFlags::ANY_HIT_KHR;
	}
	if s.contains(ShaderStage::ClosestHit) {
		out |= vk::ShaderStageFlags::CLOSEST_HIT_KHR;
	}
	if s.contains(ShaderStage::Miss) {
		out |= vk::ShaderStageFlags::MISS_KHR;
	}
	if s.contains(ShaderStage::Intersection) {
		out |= vk::ShaderStageFlags::INTERSECTION_KHR;
	}
	if s.contains(ShaderStage::Callable) {
		out |= vk::ShaderStageFlags::CALLABLE_KHR;
	}
	out
}

#[inline]
pub fn to_vk_polygon_mode(m: PolygonMode) -> vk::PolygonMode {
	match m {
		PolygonMode::Fill => vk::PolygonMode::FILL,
		PolygonMode::Line => vk::PolygonMode::LINE,
		PolygonMode::Point => vk::PolygonMode::POINT,
	}
}

#[inline]
pub fn to_vk_primitive_topology(t: PrimitiveTopology) -> vk::PrimitiveTopology {
	match t {
		PrimitiveTopology::PointList => vk::PrimitiveTopology::POINT_LIST,
		PrimitiveTopology::LineList => vk::PrimitiveTopology::LINE_LIST,
		PrimitiveTopology::LineStrip => vk::PrimitiveTopology::LINE_STRIP,
		PrimitiveTopology::TriangleList => vk::PrimitiveTopology::TRIANGLE_LIST,
		PrimitiveTopology::TriangleStrip => vk::PrimitiveTopology::TRIANGLE_STRIP,
		PrimitiveTopology::TriangleFan => vk::PrimitiveTopology::TRIANGLE_FAN,
		PrimitiveTopology::PatchList => vk::PrimitiveTopology::PATCH_LIST,
	}
}

#[inline]
pub fn to_vk_cull_mode(c: CullMode) -> vk::CullModeFlags {
	match c {
		CullMode::None => vk::CullModeFlags::NONE,
		CullMode::Front => vk::CullModeFlags::FRONT,
		CullMode::Back => vk::CullModeFlags::BACK,
	}
}

#[inline]
pub fn to_vk_index_type(it: IndexType) -> vk::IndexType {
	match it {
		IndexType::Uint16 => vk::IndexType::UINT16,
		IndexType::Uint32 => vk::IndexType::UINT32,
	}
}

#[inline]
pub fn to_vk_sample_count(samples: MsaaSamples) -> vk::SampleCountFlags {
	match samples {
		MsaaSamples::X2 => vk::SampleCountFlags::TYPE_2,
		MsaaSamples::X4 => vk::SampleCountFlags::TYPE_4,
		MsaaSamples::X8 => vk::SampleCountFlags::TYPE_8,
		_ => vk::SampleCountFlags::TYPE_1,
	}
}


#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn format_roundtrip() {
		let samples = [
			Format::Undefined,
			Format::V4Norm8U,
			Format::RGBA8Srgb,
			Format::BGRA8Unorm,
			Format::BGRA8Srgb,
			Format::V3Float32,
			Format::V4Float16,
			Format::Depth16,
			Format::Depth32f,
			Format::Depth24Stencil8,
			Format::Depth32fStencil8,
		];
		for fmt in samples {
			assert_eq!(from_vk_format(to_vk_format(fmt)), fmt);
		}
	}
}
