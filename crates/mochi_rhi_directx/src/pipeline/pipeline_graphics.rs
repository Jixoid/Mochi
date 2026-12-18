// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use mochi_rhi::PipelineGraphics;
use windows::Win32::Graphics::{
	Direct3D::D3D_PRIMITIVE_TOPOLOGY,
	Direct3D12::{ID3D12PipelineState, ID3D12RootSignature},
};


pub(crate) struct DxPipelineGraphics {
	pub pso: ID3D12PipelineState,
	pub root_signature: ID3D12RootSignature,
	pub topology: D3D_PRIMITIVE_TOPOLOGY,
}

impl PipelineGraphics for DxPipelineGraphics {}
