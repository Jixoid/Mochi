// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use crate::AsAny;
use crate::Command;
use crate::Format;
use crate::RenderTarget;
use crate::MsaaSamples;


pub trait Surface: AsAny + Send + Sync {
	fn handle(&self) -> u64;
}


pub trait Swapchain: Send + Sync {
	fn resize(&mut self, width: u32, height: u32);

	fn set_msaa(&mut self, samples: MsaaSamples);
	fn msaa_samples(&self) -> MsaaSamples;

	fn try_acquire_next_image(&mut self) -> crate::RhiResult<u32>;

	#[track_caller]
	fn acquire_next_image(&mut self) -> u32 {
		self.try_acquire_next_image().expect("RHI: failed to acquire next image")
	}


	fn extent(&self) -> (u32, u32);

	fn try_present(&mut self, cmd: &dyn Command, image_index: u32) -> crate::RhiResult<()>;

	#[track_caller]
	fn present(&mut self, cmd: &dyn Command, image_index: u32) {
		self.try_present(cmd, image_index).expect("RHI: failed to present image")
	}

	fn image_count(&self) -> u32;

	fn render_target(&self, index: u32) -> Option<&dyn RenderTarget>;

	fn vsync(&self) -> bool;

	fn color_format(&self) -> Format;
}
