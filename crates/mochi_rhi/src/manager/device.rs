/*
	This file is part of QAOS

	This file is licensed under the GNU General Public License version 3 (GPL3).

	You should have received a copy of the GNU General Public License
	along with QAOS. If not, see <https://www.gnu.org/licenses/>.

	Copyright (c) 2025-2026 by Kadir Aydın.
*/


use raw_window_handle::{DisplayHandle, WindowHandle};

use crate::{
	Allocator, AsAny, ExportableTarget, ExternalMemoryHandle, Format, ImportedTexture, QueryPool, RenderTarget, RenderTargetBuilder, RhiResult,
	Sampler2, Surface, Swapchain, View2,
};
use crate::Buffer;


#[derive(Clone, Debug)]
pub struct Queue {
	family: u32,
}

impl Queue {
	pub fn new(family: u32) -> Self {
		Self { family }
	}

	pub fn family(&self) -> u32 {
		self.family
	}
}

#[derive(Clone, Debug, Default)]
pub struct QueueGroup {
	primary: Vec<Queue>,
	secondary: Vec<Queue>,
}

impl QueueGroup {
	pub fn new() -> Self {
		Self {
			primary: Vec::new(),
			secondary: Vec::new(),
		}
	}

	pub fn add_primary(&mut self, q: Queue) {
		self.primary.push(q);
	}

	pub fn add_secondary(&mut self, q: Queue) {
		self.secondary.push(q);
	}

	pub fn available(&self) -> bool {
		!self.primary.is_empty() || !self.secondary.is_empty()
	}

	pub fn best(&self) -> &Queue {
		if !self.primary.is_empty() {
			self.primary.first().unwrap()
		} else {
			self.secondary.first().unwrap()
		}
	}

	pub fn bests(&self) -> &[Queue] {
		if !self.primary.is_empty() { &self.primary } else { &self.secondary }
	}
}


/// Device
pub trait Device: AsAny + Send + Sync {
	fn wait_idle(&self);

	fn main_q(&self) -> &Queue;
	fn graphic_q(&self) -> &QueueGroup;
	fn compute_q(&self) -> &QueueGroup;
	fn transfer_q(&self) -> &QueueGroup;

	fn descriptor_heap(&self) -> Option<&dyn Buffer>;
	fn init_descriptor_heap(&mut self, alloc: &dyn Allocator);
	fn fini_descriptor_heap(&mut self);

	fn create_render_target(&self, desc: RenderTargetBuilder) -> Box<dyn RenderTarget>;
	fn create_timestamp_query_pool(&self, count: u32) -> RhiResult<Box<dyn QueryPool>>;

	fn create_surface(&self, window: WindowHandle<'_>, display: DisplayHandle<'_>) -> RhiResult<Box<dyn Surface>>;
	fn create_swapchain(&self, surface: &dyn Surface, width: u32, height: u32, vsync: bool) -> RhiResult<Box<dyn Swapchain>>;

	fn write_texture_descriptor(&self, view: &dyn View2, sampler: &dyn Sampler2) -> u32;
	fn update_texture_descriptor(&self, id: u32, view: &dyn View2, sampler: &dyn Sampler2);

	fn create_exportable_target(&self, width: u32, height: u32, format: Format) -> RhiResult<Box<dyn ExportableTarget>>;

	fn import_external_texture(
		&self,
		handle: ExternalMemoryHandle,
		allocation_size: u64,
		width: u32,
		height: u32,
		format: Format,
		existing_texture_id: Option<u32>,
	) -> RhiResult<Box<dyn ImportedTexture>>;
}
