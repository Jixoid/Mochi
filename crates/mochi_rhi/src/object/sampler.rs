/*
	This file is part of QAOS

	This file is licensed under the GNU General Public License version 3 (GPL3).

	You should have received a copy of the GNU General Public License
	along with QAOS. If not, see <https://www.gnu.org/licenses/>.

	Copyright (c) 2025-2026 by Kadir Aydın.
*/


use crate::{Allocator, AsAny, SamplerAddressMode, SamplerFilter};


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
}

impl Sampler2Builder {
	pub fn new(address_mode: [SamplerAddressMode; 3], mag_filter: SamplerFilter, min_filter: SamplerFilter) -> Self {
		Self {
			address_mode,
			mag_filter,
			min_filter,
		}
	}

	pub fn build(self, alloca: &dyn Allocator) -> Box<dyn Sampler2> {
		alloca.alloc_sampler2(self)
	}
}
