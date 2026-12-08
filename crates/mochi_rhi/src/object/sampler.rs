// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use std::debug_assert_matches;

use crate::{Allocator, AsAny, BorderColor, CompareOp, SamplerAddressMode, SamplerFilter, SamplerMipmapMode};


/// Image2 Sampler Object
pub trait Sampler2: AsAny + Send + Sync {
	fn builder(address_mode: [SamplerAddressMode; 3], mag_filter: SamplerFilter, min_filter: SamplerFilter) -> Sampler2Builder
	where
		Self: Sized,
	{
		Sampler2Builder::new(address_mode, mag_filter, min_filter)
	}
}


/// Image2 Sampler Builder
pub struct Sampler2Builder {
	pub address_mode: [SamplerAddressMode; 3],
	pub mag_filter: SamplerFilter,
	pub min_filter: SamplerFilter,
	pub mipmap_mode: Option<SamplerMipmapMode>,
	pub anisotropy: Option<f32>,
	pub compare_op: Option<CompareOp>,
	pub border_color: Option<BorderColor>,
	pub min_lod: Option<f32>,
	pub max_lod: Option<f32>,
	pub mip_lod_bias: Option<f32>,
}

impl Sampler2Builder {
	pub fn new(address_mode: [SamplerAddressMode; 3], mag_filter: SamplerFilter, min_filter: SamplerFilter) -> Self {
		Self {
			address_mode,
			mag_filter,
			min_filter,
			mipmap_mode: None,
			anisotropy: None,
			compare_op: None,
			border_color: None,
			min_lod: None,
			max_lod: None,
			mip_lod_bias: None,
		}
	}

	pub fn build(self, alloca: &dyn Allocator) -> Box<dyn Sampler2> {
		alloca.alloc_sampler2(self)
	}


	pub fn mipmap_mode(mut self, mode: SamplerMipmapMode) -> Self {
		debug_assert_matches!(self.mipmap_mode, None);
		self.mipmap_mode = Some(mode);
		self
	}

	pub fn anisotropy(mut self, max_anisotropy: f32) -> Self {
		debug_assert_matches!(self.anisotropy, None);
		self.anisotropy = Some(max_anisotropy);
		self
	}

	pub fn compare_op(mut self, op: CompareOp) -> Self {
		debug_assert_matches!(self.compare_op, None);
		self.compare_op = Some(op);
		self
	}

	pub fn border_color(mut self, color: BorderColor) -> Self {
		debug_assert_matches!(self.border_color, None);
		self.border_color = Some(color);
		self
	}

	pub fn lod_range(mut self, min_lod: f32, max_lod: f32) -> Self {
		debug_assert_matches!(self.min_lod, None);
		debug_assert_matches!(self.max_lod, None);
		self.min_lod = Some(min_lod);
		self.max_lod = Some(max_lod);
		self
	}

	pub fn mip_lod_bias(mut self, bias: f32) -> Self {
		debug_assert_matches!(self.mip_lod_bias, None);
		self.mip_lod_bias = Some(bias);
		self
	}
}
