// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Format {
	Undefined,

	/// 8-bit
	Int8U,
	Int8S,
	Norm8U,
	Norm8S,

	V2Int8U,
	V2Int8S,
	V2Norm8U,
	V2Norm8S,

	V3Int8U,
	V3Int8S,
	V3Norm8U,
	V3Norm8S,

	V4Int8U,
	V4Int8S,
	V4Norm8U,
	V4Norm8S,

	/// 16-bit
	Int16U,
	Int16S,
	Norm16U,
	Norm16S,
	Float16,

	V2Int16U,
	V2Int16S,
	V2Norm16U,
	V2Norm16S,
	V2Float16,

	V3Int16U,
	V3Int16S,
	V3Norm16U,
	V3Norm16S,
	V3Float16,

	V4Int16U,
	V4Int16S,
	V4Norm16U,
	V4Norm16S,
	V4Float16,

	/// 32-bit
	Int32U,
	Int32S,
	Float32,

	V2Int32U,
	V2Int32S,
	V2Float32,

	V3Int32U,
	V3Int32S,
	V3Float32,

	V4Int32U,
	V4Int32S,
	V4Float32,

	/// 64-bit
	Int64U,
	Int64S,
	Float64,

	V2Int64U,
	V2Int64S,
	V2Float64,

	V3Int64U,
	V3Int64S,
	V3Float64,

	V4Int64U,
	V4Int64S,
	V4Float64,

	/// Image/Texture
	RGBA8Srgb,
	BGRA8Unorm,
	BGRA8Srgb,

	/// Block-Compressed Textures (BC / ASTC)
	Bc5Unorm,
	Bc7Unorm,
	Bc7Srgb,
	Astc4x4Unorm,
	Astc4x4Srgb,

	/// Depth/Stencil
	Depth16,
	Depth32f,
	Depth24Stencil8,
	Depth32fStencil8,
}

impl Format {
	pub const RGBA8_UNORM: Format = Format::V4Norm8U;
	pub const RGBA8_SRGB: Format = Format::RGBA8Srgb;
}


#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct VT {
	size: u64,
	align: u64,
	format: Format,
	count: u8,
}

impl VT {
	pub fn new(size: u64, align: u64, format: Format, count: u8) -> Self {
		Self {
			size,
			align,
			format,
			count,
		}
	}

	pub fn size(&self) -> u64 {
		self.size
	}

	pub fn align(&self) -> u64 {
		self.align
	}

	pub fn format(&self) -> Format {
		self.format
	}

	pub fn count(&self) -> u8 {
		self.count
	}
}
