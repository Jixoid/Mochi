// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use mochi_rhi::PipelineLayout;
use windows::Win32::Graphics::Direct3D12::ID3D12RootSignature;


pub(crate) struct DxPipelineLayout {
	pub root_signature: ID3D12RootSignature,
	#[allow(dead_code)]
	pub push_size_bytes: u32,
}

impl PipelineLayout for DxPipelineLayout {}
