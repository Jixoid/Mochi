// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::sync::Arc;

use mochi_rhi::{Format, Image2, MsaaSamples};
use windows::Win32::Graphics::Direct3D12::ID3D12Resource;

use crate::ImageStates;


pub(crate) struct DxImage2 {
	pub resource: ID3D12Resource,
	pub width: u32,
	pub height: u32,
	pub format: Format,
	pub mip_levels: u32,
	pub array_layers: u32,
	pub depth: u32,
	pub samples: MsaaSamples,
	pub states: Arc<ImageStates>,
}

impl Image2 for DxImage2 {
	fn extent(&self) -> (u32, u32) {
		(self.width, self.height)
	}

	fn format(&self) -> Format {
		self.format
	}

	fn mip_levels(&self) -> u32 {
		self.mip_levels
	}

	fn depth(&self) -> u32 {
		self.depth
	}

	fn array_layers(&self) -> u32 {
		self.array_layers
	}

	fn samples(&self) -> MsaaSamples {
		self.samples
	}
}
