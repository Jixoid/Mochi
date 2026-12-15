// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use mochi_rhi::PipelineLayout;
use windows::Win32::Graphics::Direct3D12::ID3D12RootSignature;


pub struct DxPipelineLayout {
	pub root_signature: ID3D12RootSignature,
	#[allow(dead_code)]
	pub push_size_bytes: u32,
}

impl PipelineLayout for DxPipelineLayout {}
