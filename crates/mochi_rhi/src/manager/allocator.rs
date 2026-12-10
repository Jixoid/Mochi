// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use crate::{Buffer, BufferBuilder, Image2, Image2Builder, RhiResult, Sampler2, Sampler2Builder, View2, View2Builder};


/// GPU Allocator
pub trait Allocator: Send + Sync {
	fn try_alloc_buffer(&self, desc: BufferBuilder) -> RhiResult<Box<dyn Buffer>>;
	fn try_alloc_image2(&self, desc: Image2Builder) -> RhiResult<Box<dyn Image2>>;
	fn try_alloc_sampler2(&self, desc: Sampler2Builder) -> RhiResult<Box<dyn Sampler2>>;
	fn try_alloc_view2(&self, desc: View2Builder) -> RhiResult<Box<dyn View2>>;

	#[track_caller]
	fn alloc_buffer(&self, desc: BufferBuilder) -> Box<dyn Buffer> {
		self.try_alloc_buffer(desc).expect("RHI: failed to allocate buffer")
	}

	#[track_caller]
	fn alloc_image2(&self, desc: Image2Builder) -> Box<dyn Image2> {
		self.try_alloc_image2(desc).expect("RHI: failed to allocate image2")
	}

	#[track_caller]
	fn alloc_sampler2(&self, desc: Sampler2Builder) -> Box<dyn Sampler2> {
		self.try_alloc_sampler2(desc).expect("RHI: failed to allocate sampler2")
	}

	#[track_caller]
	fn alloc_view2(&self, desc: View2Builder) -> Box<dyn View2> {
		self.try_alloc_view2(desc).expect("RHI: failed to allocate view2")
	}


	// Statics
	fn get_statistics(&self) -> Option<AllocatorStatisticsHelper>;
}


#[derive(Copy, Clone, Debug, Default)]
pub struct AllocatorStatisticsHelper {
	pub total_vram: u64,
	pub used_vram: u64,
	pub live_buffer_size: u64,
	pub live_image2_size: u64,
}
