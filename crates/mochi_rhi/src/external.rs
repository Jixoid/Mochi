// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


#[cfg(unix)]
use std::os::unix::io::RawFd;

use crate::{AsAny, CommandManager, Format, Image2, RenderTarget, RhiResult, View2};


#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ExternalMemoryHandle {
	#[cfg(unix)]
	OpaqueFd(RawFd),
	#[cfg(windows)]
	OpaqueWin32(isize),
	#[cfg(windows)]
	D3D12Resource(isize),
}


pub trait ImportedTexture: AsAny + Send + Sync {
	fn texture_id(&self) -> u32;
	fn width(&self) -> u32;
	fn height(&self) -> u32;
	fn format(&self) -> Format;
	fn transition_to_shader_read(&self, cmd_manager: &dyn CommandManager) -> RhiResult<()>;
}


pub trait ExportableTarget: AsAny + Send + Sync {
	fn export_handle(&self) -> RhiResult<ExternalMemoryHandle>;
	fn allocation_size(&self) -> u64;
	fn width(&self) -> u32;
	fn height(&self) -> u32;
	fn format(&self) -> Format;
	fn as_render_target(&self, depth_image: &dyn Image2, depth_view: &dyn View2, depth_format: Format) -> RhiResult<Box<dyn RenderTarget>>;
}
