// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use std::{debug_assert_matches, ops::Deref};
use std::ops::{DerefMut, Range};

use crate::{AllocationCreate, AllocationLocation, Allocator, AsAny, BufferUsage, RhiResult};


/// Buffer Object
pub trait Buffer: AsAny + Send + Sync {
	fn builder(size: u64) -> BufferBuilder
	where
		Self: Sized,
	{
		BufferBuilder::new(size)
	}


	fn size(&self) -> u64;
	fn address(&self) -> u64;

	fn flush(&mut self, rng: Range<u64>);

	fn map(&mut self) -> RhiResult<*mut u8>;
	fn unmap(&mut self);

	fn write_bytes(&mut self, offset: usize, data: &[u8]) -> RhiResult<()> {
		let ptr = self.map()?;
		unsafe {
			let dst = ptr.add(offset);
			std::ptr::copy_nonoverlapping(data.as_ptr(), dst, data.len());
		}
		self.unmap();
		Ok(())
	}
}

impl dyn Buffer + '_ {
	pub fn mapped(&mut self) -> RhiResult<MappedBufferGuard<'_>> {
		MappedBufferGuard::new(self)
	}
}


/// Buffer Builder
pub struct BufferBuilder {
	pub size: u64,
	pub usage: Option<BufferUsage>,
	pub create: Option<AllocationCreate>,
	pub location: Option<AllocationLocation>,
}

impl BufferBuilder {
	pub fn new(size: u64) -> Self {
		Self {
			size,
			usage: None,
			create: None,
			location: None,
		}
	}

	pub fn build(self, alloca: &dyn Allocator) -> Box<dyn Buffer> {
		alloca.alloc_buffer(self)
	}


	pub fn usage(mut self, usage: BufferUsage) -> Self {
		debug_assert_matches!(self.usage, None);
		self.usage = Some(usage);
		self
	}

	pub fn create(mut self, create: AllocationCreate) -> Self {
		debug_assert_matches!(self.create, None);
		self.create = Some(create);
		self
	}

	pub fn location(mut self, location: AllocationLocation) -> Self {
		debug_assert_matches!(self.location, None);
		self.location = Some(location);
		self
	}
}


/// RAII Scope Guard for Mapped GPU Buffers
pub struct MappedBufferGuard<'a> {
	buffer: &'a mut dyn Buffer,
	slice: &'a mut [u8],
}

impl<'a> MappedBufferGuard<'a> {
	pub fn new(buffer: &'a mut dyn Buffer) -> RhiResult<Self> {
		let size = buffer.size() as usize;
		let ptr = buffer.map()?;
		let slice = unsafe { std::slice::from_raw_parts_mut(ptr, size) };
		Ok(Self { buffer, slice })
	}

	pub fn flush(&mut self, rng: Range<u64>) {
		self.buffer.flush(rng);
	}
}

impl<'a> Deref for MappedBufferGuard<'a> {
	type Target = [u8];

	fn deref(&self) -> &Self::Target {
		self.slice
	}
}

impl<'a> DerefMut for MappedBufferGuard<'a> {
	fn deref_mut(&mut self) -> &mut Self::Target {
		self.slice
	}
}

impl<'a> Drop for MappedBufferGuard<'a> {
	fn drop(&mut self) {
		self.buffer.unmap();
	}
}
