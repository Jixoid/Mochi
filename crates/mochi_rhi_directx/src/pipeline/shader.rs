// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use mochi_rhi::{Shader, ShaderStage};


pub(crate) struct DxShader {
	pub stage: ShaderStage,
	pub code: Vec<u8>,
	#[allow(dead_code)]
	pub entry: String,
}

impl Shader for DxShader {}
