// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use std::sync::Arc;

use mochi_rhi::{
	BlendState, FrontFace, MsaaSamples, PipelineCompute, PipelineComputeBuilder, PipelineGraphics, PipelineGraphicsBuilder,
	PipelineLayout, PipelineLayoutBuilder, PipelineManager, PolygonMode, PrimitiveTopology, RhiError, RhiResult, Shader,
	ShaderBuilder, ShaderFormat, ShaderStage,
};
use windows::Win32::Graphics::{
	Direct3D12::{
		D3D12_BLEND_DESC, D3D12_COMPARISON_FUNC_ALWAYS, D3D12_COMPUTE_PIPELINE_STATE_DESC,
		D3D12_CONSERVATIVE_RASTERIZATION_MODE_OFF, D3D12_DEFAULT_DEPTH_BIAS, D3D12_DEFAULT_DEPTH_BIAS_CLAMP,
		D3D12_DEFAULT_SLOPE_SCALED_DEPTH_BIAS, D3D12_DEPTH_STENCIL_DESC, D3D12_DEPTH_STENCILOP_DESC,
		D3D12_DEPTH_WRITE_MASK_ALL, D3D12_DEPTH_WRITE_MASK_ZERO, D3D12_FILL_MODE_SOLID, D3D12_FILL_MODE_WIREFRAME,
		D3D12_GRAPHICS_PIPELINE_STATE_DESC, D3D12_INPUT_LAYOUT_DESC, D3D12_RASTERIZER_DESC,
		D3D12_RENDER_TARGET_BLEND_DESC, D3D12_ROOT_CONSTANTS, D3D12_ROOT_PARAMETER, D3D12_ROOT_PARAMETER_0,
		D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS, D3D12_ROOT_SIGNATURE_DESC,
		D3D12_ROOT_SIGNATURE_FLAG_CBV_SRV_UAV_HEAP_DIRECTLY_INDEXED, D3D12_ROOT_SIGNATURE_FLAG_SAMPLER_HEAP_DIRECTLY_INDEXED,
		D3D12_SHADER_BYTECODE, D3D12_SHADER_VISIBILITY_ALL, D3D12_STENCIL_OP_KEEP, D3D12_STREAM_OUTPUT_DESC,
		D3D12_VERSIONED_ROOT_SIGNATURE_DESC, D3D12_VERSIONED_ROOT_SIGNATURE_DESC_0, D3D_ROOT_SIGNATURE_VERSION_1_0,
		D3D12SerializeVersionedRootSignature, ID3D12Device, ID3D12PipelineState, ID3D12RootSignature,
	},
	Dxgi::Common::{DXGI_FORMAT_UNKNOWN, DXGI_SAMPLE_DESC},
};

use crate::{
	DxPipelineCompute, DxPipelineGraphics, DxPipelineLayout, DxShader, msaa_count, to_d3d12_blend, to_d3d12_blend_op,
	to_d3d12_compare_func, to_d3d12_cull_mode, to_d3d12_primitive_topology, to_d3d12_stencil_op, to_d3d12_topology_type,
	to_d3d12_write_mask, to_dxgi_format,
};


pub struct DxPipelineManager {
	device: ID3D12Device,
}

impl DxPipelineManager {
	pub fn new(device: ID3D12Device) -> Self {
		Self { device }
	}
}

impl PipelineManager for DxPipelineManager {
	fn shader_format(&self) -> ShaderFormat {
		ShaderFormat::Dxil
	}

	fn create_shader(&self, desc: ShaderBuilder) -> RhiResult<Box<dyn Shader>> {
		Ok(Box::new(DxShader {
			stage: desc.stage,
			code: desc.code.to_vec(),
			entry: desc.entry.to_string(),
		}))
	}

	fn create_pipeline_layout(&self, desc: PipelineLayoutBuilder) -> RhiResult<Arc<dyn PipelineLayout>> {
		let mut max_bytes: u64 = 0;
		for slot in &desc.push {
			let slot_bytes: u64 = slot.types.iter().map(|t| t.size() * (t.count() as u64)).sum();
			max_bytes = max_bytes.max(slot_bytes);
		}
		// Ensure at least 4 u32s if push constants are declared (cbuffer _qw_pc uses uint4 chunks), or 0 if none (D3D12 allows up to 64 DWORDS)
		let num_32bit_values = (max_bytes.div_ceil(16) * 4).min(64) as u32;

		let params = [D3D12_ROOT_PARAMETER {
			ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
			Anonymous: D3D12_ROOT_PARAMETER_0 {
				Constants: D3D12_ROOT_CONSTANTS {
					ShaderRegister: 0,
					RegisterSpace: 0,
					Num32BitValues: num_32bit_values.max(1),
				},
			},
			ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
		}];

		let flags = D3D12_ROOT_SIGNATURE_FLAG_CBV_SRV_UAV_HEAP_DIRECTLY_INDEXED
			| D3D12_ROOT_SIGNATURE_FLAG_SAMPLER_HEAP_DIRECTLY_INDEXED;

		let root_desc = D3D12_VERSIONED_ROOT_SIGNATURE_DESC {
			Version: D3D_ROOT_SIGNATURE_VERSION_1_0,
			Anonymous: D3D12_VERSIONED_ROOT_SIGNATURE_DESC_0 {
				Desc_1_0: D3D12_ROOT_SIGNATURE_DESC {
					NumParameters: if num_32bit_values > 0 { 1 } else { 0 },
					pParameters: if num_32bit_values > 0 { params.as_ptr() } else { std::ptr::null() },
					NumStaticSamplers: 0,
					pStaticSamplers: std::ptr::null(),
					Flags: flags,
				},
			},
		};

		let mut blob = None;
		let mut err_blob = None;
		unsafe {
			if let Err(e) = D3D12SerializeVersionedRootSignature(&root_desc, &mut blob, Some(&mut err_blob)) {
				let msg = err_blob
					.as_ref()
					.map(|b| {
						let ptr = b.GetBufferPointer() as *const u8;
						let len = b.GetBufferSize();
						String::from_utf8_lossy(std::slice::from_raw_parts(ptr, len)).into_owned()
					})
					.unwrap_or_default();
				return Err(RhiError::PipelineCreation(format!(
					"D3D12SerializeVersionedRootSignature failed: {e} {msg}"
				)));
			}
		}
		let blob = blob.ok_or_else(|| RhiError::PipelineCreation("Root signature blob was null".to_string()))?;
		let sig: ID3D12RootSignature = unsafe {
			let slice = std::slice::from_raw_parts(blob.GetBufferPointer() as *const u8, blob.GetBufferSize());
			self.device
				.CreateRootSignature(0, slice)
				.map_err(|e| RhiError::PipelineCreation(format!("D3D12 CreateRootSignature failed: {e}")))?
		};

		Ok(Arc::new(DxPipelineLayout {
			root_signature: sig,
			push_size_bytes: max_bytes as u32,
		}))
	}

	fn create_pipeline_graphics(&self, desc: PipelineGraphicsBuilder) -> RhiResult<Arc<dyn PipelineGraphics>> {
		let layout = desc
			.layout
			.as_any()
			.downcast_ref::<DxPipelineLayout>()
			.ok_or_else(|| RhiError::PipelineCreation("Invalid PipelineLayout for DirectX 12".to_string()))?;

		let mut vs_code: Option<&[u8]> = None;
		let mut ps_code: Option<&[u8]> = None;
		for s in &desc.shaders {
			let ds = s
				.as_any()
				.downcast_ref::<DxShader>()
				.ok_or_else(|| RhiError::PipelineCreation("Invalid Shader for DirectX 12".to_string()))?;
			if ds.stage.contains(ShaderStage::Vertex) {
				vs_code = Some(&ds.code);
			}
			if ds.stage.contains(ShaderStage::Pixel) {
				ps_code = Some(&ds.code);
			}
		}

		let vs = vs_code
			.map(|b| D3D12_SHADER_BYTECODE {
				pShaderBytecode: b.as_ptr() as *const _,
				BytecodeLength: b.len(),
			})
			.unwrap_or_default();
		let ps = ps_code
			.map(|b| D3D12_SHADER_BYTECODE {
				pShaderBytecode: b.as_ptr() as *const _,
				BytecodeLength: b.len(),
			})
			.unwrap_or_default();

		let mut blend_desc = D3D12_BLEND_DESC {
			AlphaToCoverageEnable: desc.alpha_to_coverage.into(),
			IndependentBlendEnable: true.into(),
			RenderTarget: [to_d3d12_rt_blend(BlendState::DISABLED); 8],
		};
		for (i, ct) in desc.color_targets.iter().take(8).enumerate() {
			blend_desc.RenderTarget[i] = to_d3d12_rt_blend(ct.blend);
		}

		let cull_mode = to_d3d12_cull_mode(desc.cull_mode.unwrap_or_default());
		let front_ccw = desc.front_face.unwrap_or(FrontFace::CounterClockwise) == FrontFace::CounterClockwise;
		let fill_mode = match desc.polymode.unwrap_or(PolygonMode::Fill) {
			PolygonMode::Line => D3D12_FILL_MODE_WIREFRAME,
			PolygonMode::Fill | PolygonMode::Point => D3D12_FILL_MODE_SOLID,
		};

		let (depth_bias, slope_bias, bias_clamp, depth_clip) = if let Some(d) = &desc.depth {
			let (db, sb, bc) = if let Some(b) = d.bias {
				(b.constant_factor as i32, b.slope_factor, b.clamp)
			} else {
				(D3D12_DEFAULT_DEPTH_BIAS, D3D12_DEFAULT_SLOPE_SCALED_DEPTH_BIAS, D3D12_DEFAULT_DEPTH_BIAS_CLAMP)
			};
			(db, sb, bc, !d.depth_clamp)
		} else {
			(
				D3D12_DEFAULT_DEPTH_BIAS,
				D3D12_DEFAULT_SLOPE_SCALED_DEPTH_BIAS,
				D3D12_DEFAULT_DEPTH_BIAS_CLAMP,
				true,
			)
		};

		let rasterizer = D3D12_RASTERIZER_DESC {
			FillMode: fill_mode,
			CullMode: cull_mode,
			FrontCounterClockwise: front_ccw.into(),
			DepthBias: depth_bias,
			DepthBiasClamp: bias_clamp,
			SlopeScaledDepthBias: slope_bias,
			DepthClipEnable: depth_clip.into(),
			MultisampleEnable: (desc.samples.unwrap_or(MsaaSamples::Off) != MsaaSamples::Off).into(),
			AntialiasedLineEnable: false.into(),
			ForcedSampleCount: 0,
			ConservativeRaster: D3D12_CONSERVATIVE_RASTERIZATION_MODE_OFF,
		};

		let default_stencil_op = D3D12_DEPTH_STENCILOP_DESC {
			StencilFailOp: D3D12_STENCIL_OP_KEEP,
			StencilDepthFailOp: D3D12_STENCIL_OP_KEEP,
			StencilPassOp: D3D12_STENCIL_OP_KEEP,
			StencilFunc: D3D12_COMPARISON_FUNC_ALWAYS,
		};
		let mut ds_desc = D3D12_DEPTH_STENCIL_DESC {
			DepthEnable: false.into(),
			DepthWriteMask: D3D12_DEPTH_WRITE_MASK_ZERO,
			DepthFunc: D3D12_COMPARISON_FUNC_ALWAYS,
			StencilEnable: false.into(),
			StencilReadMask: 0xff,
			StencilWriteMask: 0xff,
			FrontFace: default_stencil_op,
			BackFace: default_stencil_op,
		};
		let dsv_format = if let Some(d) = &desc.depth {
			ds_desc.DepthEnable = d.test_enable.into();
			ds_desc.DepthWriteMask = if d.write_enable {
				D3D12_DEPTH_WRITE_MASK_ALL
			} else {
				D3D12_DEPTH_WRITE_MASK_ZERO
			};
			ds_desc.DepthFunc = to_d3d12_compare_func(d.compare_op);
			to_dxgi_format(d.format)
		} else {
			DXGI_FORMAT_UNKNOWN
		};
		if let Some(st) = &desc.stencil {
			ds_desc.StencilEnable = true.into();
			ds_desc.StencilReadMask = st.front.compare_mask as u8;
			ds_desc.StencilWriteMask = st.front.write_mask as u8;
			ds_desc.FrontFace = D3D12_DEPTH_STENCILOP_DESC {
				StencilFailOp: to_d3d12_stencil_op(st.front.fail_op),
				StencilDepthFailOp: to_d3d12_stencil_op(st.front.depth_fail_op),
				StencilPassOp: to_d3d12_stencil_op(st.front.pass_op),
				StencilFunc: to_d3d12_compare_func(st.front.compare_op),
			};
			ds_desc.BackFace = D3D12_DEPTH_STENCILOP_DESC {
				StencilFailOp: to_d3d12_stencil_op(st.back.fail_op),
				StencilDepthFailOp: to_d3d12_stencil_op(st.back.depth_fail_op),
				StencilPassOp: to_d3d12_stencil_op(st.back.pass_op),
				StencilFunc: to_d3d12_compare_func(st.back.compare_op),
			};
		}

		let mut rtv_formats = [DXGI_FORMAT_UNKNOWN; 8];
		for (i, ct) in desc.color_targets.iter().take(8).enumerate() {
			rtv_formats[i] = to_dxgi_format(ct.format);
		}

		let topology_enum = desc.topology.unwrap_or(PrimitiveTopology::TriangleList);
		let pso_desc = D3D12_GRAPHICS_PIPELINE_STATE_DESC {
			pRootSignature: std::mem::ManuallyDrop::new(Some(layout.root_signature.clone())),
			VS: vs,
			PS: ps,
			BlendState: blend_desc,
			SampleMask: u32::MAX,
			RasterizerState: rasterizer,
			DepthStencilState: ds_desc,
			InputLayout: D3D12_INPUT_LAYOUT_DESC::default(),
			PrimitiveTopologyType: to_d3d12_topology_type(topology_enum),
			NumRenderTargets: desc.color_targets.len().min(8) as u32,
			RTVFormats: rtv_formats,
			DSVFormat: dsv_format,
			SampleDesc: DXGI_SAMPLE_DESC {
				Count: msaa_count(desc.samples.unwrap_or(MsaaSamples::Off)),
				Quality: 0,
			},
			StreamOutput: D3D12_STREAM_OUTPUT_DESC::default(),
			..Default::default()
		};

		let pso: ID3D12PipelineState = unsafe {
			self.device
				.CreateGraphicsPipelineState(&pso_desc)
				.map_err(|e| RhiError::PipelineCreation(format!("D3D12 CreateGraphicsPipelineState failed: {e}")))?
		};

		Ok(Arc::new(DxPipelineGraphics {
			pso,
			root_signature: layout.root_signature.clone(),
			topology: to_d3d12_primitive_topology(topology_enum),
		}))
	}

	fn create_pipeline_compute(&self, desc: PipelineComputeBuilder) -> RhiResult<Arc<dyn PipelineCompute>> {
		let layout = desc
			.layout
			.as_any()
			.downcast_ref::<DxPipelineLayout>()
			.ok_or_else(|| RhiError::PipelineCreation("Invalid PipelineLayout for DirectX 12".to_string()))?;
		let shader = desc
			.shader
			.as_any()
			.downcast_ref::<DxShader>()
			.ok_or_else(|| RhiError::PipelineCreation("Invalid Shader for DirectX 12".to_string()))?;

		let pso_desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
			pRootSignature: std::mem::ManuallyDrop::new(Some(layout.root_signature.clone())),
			CS: D3D12_SHADER_BYTECODE {
				pShaderBytecode: shader.code.as_ptr() as *const _,
				BytecodeLength: shader.code.len(),
			},
			..Default::default()
		};

		let pso: ID3D12PipelineState = unsafe {
			self.device
				.CreateComputePipelineState(&pso_desc)
				.map_err(|e| RhiError::PipelineCreation(format!("D3D12 CreateComputePipelineState failed: {e}")))?
		};

		Ok(Arc::new(DxPipelineCompute {
			pso,
			root_signature: layout.root_signature.clone(),
		}))
	}
}

fn to_d3d12_rt_blend(b: BlendState) -> D3D12_RENDER_TARGET_BLEND_DESC {
	D3D12_RENDER_TARGET_BLEND_DESC {
		BlendEnable: b.enable.into(),
		LogicOpEnable: false.into(),
		SrcBlend: to_d3d12_blend(b.src_color),
		DestBlend: to_d3d12_blend(b.dst_color),
		BlendOp: to_d3d12_blend_op(b.color_op),
		SrcBlendAlpha: to_d3d12_blend(b.src_alpha),
		DestBlendAlpha: to_d3d12_blend(b.dst_alpha),
		BlendOpAlpha: to_d3d12_blend_op(b.alpha_op),
		RenderTargetWriteMask: to_d3d12_write_mask(b.write_mask),
		..Default::default()
	}
}
