// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use std::debug_assert_matches;

use crate::{Buffer, Image2, TransferTime};


pub trait Uploader: Send + Sync {
	fn upload_buffer(&self, desc: UploadBufferBuilder);
	fn upload_image2(&self, desc: UploadImage2Builder);
}


/// Upload Buffer Builder
pub struct UploadBufferBuilder<'a> {
	pub dest: &'a mut dyn Buffer,
	pub time: Option<TransferTime>,
	pub src: &'a [u8],
}

impl<'a> UploadBufferBuilder<'a> {
	pub fn new(dest: &'a mut dyn Buffer, src: &'a [u8]) -> Self {
		Self { dest, time: None, src }
	}

	pub fn upload(self, uploader: &dyn Uploader) {
		uploader.upload_buffer(self);
	}


	pub fn time(mut self, time: TransferTime) -> Self {
		debug_assert_matches!(self.time, None);
		self.time = Some(time);
		self
	}
}


/// Upload Image2 Builder
pub struct UploadImage2Builder<'a> {
	pub dest: &'a mut dyn Image2,
	pub time: Option<TransferTime>,
	pub src: &'a [u8],
	pub mip_level: Option<u32>,
	pub array_layer: Option<u32>,
}

impl<'a> UploadImage2Builder<'a> {
	pub fn new(dest: &'a mut dyn Image2, src: &'a [u8]) -> Self {
		Self {
			dest,
			time: None,
			src,
			mip_level: None,
			array_layer: None,
		}
	}

	pub fn upload(self, uploader: &dyn Uploader) {
		uploader.upload_image2(self);
	}


	pub fn time(mut self, time: TransferTime) -> Self {
		debug_assert_matches!(self.time, None);
		self.time = Some(time);
		self
	}

	pub fn mip_level(mut self, mip_level: u32) -> Self {
		debug_assert_matches!(self.mip_level, None);
		self.mip_level = Some(mip_level);
		self
	}

	pub fn array_layer(mut self, array_layer: u32) -> Self {
		debug_assert_matches!(self.array_layer, None);
		self.array_layer = Some(array_layer);
		self
	}
}
