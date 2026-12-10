// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use std::collections::HashMap;

use mochi_rhi::{
	self as rhi, Format, Image2Builder, Sampler2Builder, SamplerAddressMode, SamplerFilter, TransferTime, UploadImage2Builder, View2Builder,
};
use mochi_except::*;


pub struct Texture {
	pub image: Box<dyn rhi::Image2>,
	pub view: Box<dyn rhi::View2>,
	pub sampler: Box<dyn rhi::Sampler2>,
	pub descriptor_id: u32,
	pub width: u32,
	pub height: u32,
	pub format: Format,
}


const FALLBACK_COUNT: u32 = 4;

pub struct TextureManager {
	textures: HashMap<u32, Texture>,
	free_ids: Vec<u32>,
}

impl TextureManager {
	pub fn new(device: &dyn rhi::Device, alloc: &dyn rhi::Allocator, uploader: &dyn rhi::Uploader) -> Self {
		let mut manager = Self {
			textures: HashMap::new(),
			free_ids: Vec::new(),
		};

		// Slot 0: Fallback White (Albedo / AO)
		let white_id = manager.load_raw_rgba8(device, alloc, uploader, 1, 1, Format::RGBA8_SRGB, &[255, 255, 255, 255]);

		// Slot 1: Fallback Normal (+Z flat normal map)
		let normal_id = manager.load_raw_rgba8(device, alloc, uploader, 1, 1, Format::RGBA8_UNORM, &[128, 128, 255, 255]);

		// Slot 2: Fallback Neutral ORM (Occlusion=1.0, Roughness=1.0, Metallic=0.0)
		let orm_id = manager.load_raw_rgba8(device, alloc, uploader, 1, 1, Format::RGBA8_UNORM, &[255, 255, 0, 255]);

		// Slot 3: Fallback Black (Emissive=0.0)
		let emissive_id = manager.load_raw_rgba8(device, alloc, uploader, 1, 1, Format::RGBA8_SRGB, &[0, 0, 0, 255]);

		mochi_verb!(
			"TextureManager initialized with fallback slots: White={white_id}, Normal={normal_id}, ORM={orm_id}, Emissive={emissive_id}"
		);

		manager
	}

	#[allow(clippy::too_many_arguments)]
	pub fn load_raw_rgba8(
		&mut self,
		device: &dyn rhi::Device,
		alloc: &dyn rhi::Allocator,
		uploader: &dyn rhi::Uploader,
		width: u32,
		height: u32,
		format: Format,
		data: &[u8],
	) -> u32 {
		self.load_texture_mips(device, alloc, uploader, width, height, format, &[data])
	}

	#[allow(clippy::too_many_arguments)]
	pub fn load_texture_mips(
		&mut self,
		device: &dyn rhi::Device,
		alloc: &dyn rhi::Allocator,
		uploader: &dyn rhi::Uploader,
		width: u32,
		height: u32,
		format: Format,
		mips: &[&[u8]],
	) -> u32 {
		let mip_levels = (mips.len() as u32).max(1);
		let mut image = Image2Builder::new(width, height, format)
			.mip_levels(mip_levels)
			.usage(rhi::ImageUsage::Sampled | rhi::ImageUsage::TransferDst)
			.build(alloc);

		for (level, mip_bytes) in mips.iter().enumerate() {
			if mip_bytes.is_empty() {
				continue;
			}
			UploadImage2Builder::new(image.as_mut(), mip_bytes)
				.mip_level(level as u32)
				.time(TransferTime::Now)
				.upload(uploader);
		}

		let view = View2Builder::new(image.as_ref(), format).build(alloc);

		let sampler = Sampler2Builder::new([SamplerAddressMode::Repeat; 3], SamplerFilter::Linear, SamplerFilter::Linear).build(alloc);

		let descriptor_id = match self.free_ids.pop() {
			Some(id) => {
				device.update_texture_descriptor(id, view.as_ref(), sampler.as_ref());
				id
			}
			None => device.write_texture_descriptor(view.as_ref(), sampler.as_ref()),
		};

		self.textures.insert(
			descriptor_id,
			Texture {
				image,
				view,
				sampler,
				descriptor_id,
				width,
				height,
				format,
			},
		);

		descriptor_id
	}

	/// Frees the GPU texture and recycles its bindless slot. The caller must ensure the GPU no longer samples it
	pub fn release(&mut self, device: &dyn rhi::Device, id: u32) {
		if id < FALLBACK_COUNT {
			return;
		}
		let Some(texture) = self.textures.remove(&id) else { return };
		if let Some(white) = self.textures.get(&self.default_albedo_id()) {
			device.update_texture_descriptor(id, white.view.as_ref(), white.sampler.as_ref());
		}
		drop(texture);
		self.free_ids.push(id);
	}

	pub fn default_albedo_id(&self) -> u32 {
		0
	}

	pub fn default_normal_id(&self) -> u32 {
		1
	}

	pub fn default_orm_id(&self) -> u32 {
		2
	}

	pub fn default_emissive_id(&self) -> u32 {
		3
	}

	pub fn texture_count(&self) -> usize {
		self.textures.len()
	}
}
