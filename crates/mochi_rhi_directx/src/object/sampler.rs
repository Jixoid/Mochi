// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use mochi_rhi::Sampler2;
use windows::Win32::Graphics::Direct3D12::D3D12_SAMPLER_DESC;


pub struct DxSampler2 {
	pub desc: D3D12_SAMPLER_DESC,
}

impl Sampler2 for DxSampler2 {}
