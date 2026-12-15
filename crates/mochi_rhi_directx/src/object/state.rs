// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use std::sync::Mutex;

use mochi_rhi::ImageSubresourceRange;
use windows::Win32::Graphics::Direct3D12::{
	D3D12_RESOURCE_BARRIER, D3D12_RESOURCE_STATE_ALL_SHADER_RESOURCE, D3D12_RESOURCE_STATE_DEPTH_READ, D3D12_RESOURCE_STATES, ID3D12Resource,
};

use crate::transition_barrier_sub;


#[derive(Copy, Clone, Debug)]
pub struct SubRange {
	pub base_mip: u32,
	pub mip_count: u32,
	pub base_layer: u32,
	pub layer_count: u32,
}

impl SubRange {
	pub fn single(mip: u32, layer: u32) -> Self {
		Self {
			base_mip: mip,
			mip_count: 1,
			base_layer: layer,
			layer_count: 1,
		}
	}
}


/// Updated at record time; valid because command lists execute in recording order on the single direct queue.
pub struct ImageStates {
	mip_levels: u32,
	array_layers: u32,
	/// Between passes textures rest readable, since bindless reads cannot request a barrier.
	rest: D3D12_RESOURCE_STATES,
	states: Mutex<Vec<D3D12_RESOURCE_STATES>>,
}

impl ImageStates {
	pub fn new(mip_levels: u32, array_layers: u32, is_depth: bool, initial: D3D12_RESOURCE_STATES) -> Self {
		let rest = if is_depth {
			D3D12_RESOURCE_STATE_DEPTH_READ | D3D12_RESOURCE_STATE_ALL_SHADER_RESOURCE
		} else {
			D3D12_RESOURCE_STATE_ALL_SHADER_RESOURCE
		};
		Self::with_rest(mip_levels, array_layers, rest, initial)
	}

	pub fn with_rest(mip_levels: u32, array_layers: u32, rest: D3D12_RESOURCE_STATES, initial: D3D12_RESOURCE_STATES) -> Self {
		let mip_levels = mip_levels.max(1);
		let array_layers = array_layers.max(1);
		Self {
			mip_levels,
			array_layers,
			rest,
			states: Mutex::new(vec![initial; (mip_levels * array_layers) as usize]),
		}
	}

	pub fn rest(&self) -> D3D12_RESOURCE_STATES {
		self.rest
	}

	pub fn mip_levels(&self) -> u32 {
		self.mip_levels
	}

	pub fn range(&self, r: &ImageSubresourceRange) -> SubRange {
		let base_mip = r.base_mip_level.min(self.mip_levels - 1);
		let base_layer = r.base_array_layer.min(self.array_layers - 1);
		SubRange {
			base_mip,
			mip_count: r
				.level_count
				.unwrap_or(self.mip_levels - base_mip)
				.clamp(1, self.mip_levels - base_mip),
			base_layer,
			layer_count: r
				.layer_count
				.unwrap_or(self.array_layers - base_layer)
				.clamp(1, self.array_layers - base_layer),
		}
	}

	pub fn transition(&self, resource: &ID3D12Resource, sub: SubRange, after: D3D12_RESOURCE_STATES, out: &mut Vec<D3D12_RESOURCE_BARRIER>) {
		let mut states = self.states.lock().unwrap();
		for layer in sub.base_layer..sub.base_layer + sub.layer_count {
			for mip in sub.base_mip..sub.base_mip + sub.mip_count {
				let idx = mip + layer * self.mip_levels;
				let before = states[idx as usize];
				if before != after {
					out.push(transition_barrier_sub(resource, idx, before, after));
					states[idx as usize] = after;
				}
			}
		}
	}
}
