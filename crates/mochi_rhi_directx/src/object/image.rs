// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use std::sync::Arc;

use mochi_rhi::{Format, Image2, MsaaSamples};
use windows::Win32::Graphics::Direct3D12::ID3D12Resource;

use crate::ImageStates;


pub struct DxImage2 {
	pub resource: ID3D12Resource,
	pub width: u32,
	pub height: u32,
	pub format: Format,
	pub mip_levels: u32,
	pub array_layers: u32,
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

	fn array_layers(&self) -> u32 {
		self.array_layers
	}

	fn samples(&self) -> MsaaSamples {
		self.samples
	}
}
