// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use mochi_rhi::Sampler2;
use windows::Win32::Graphics::Direct3D12::D3D12_SAMPLER_DESC;


pub(crate) struct DxSampler2 {
	pub desc: D3D12_SAMPLER_DESC,
}

impl Sampler2 for DxSampler2 {}
