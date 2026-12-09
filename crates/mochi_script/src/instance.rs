// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use std::alloc::{alloc_zeroed, dealloc};
use std::ptr::NonNull;
use std::sync::Arc;
use mochi_except::*;

use crate::qw::{ContactKind, ScriptModule};


pub(crate) struct ScriptInstance {
	module: Arc<ScriptModule>,
	data: NonNull<u8>,
	entity: u64,
	started: bool,
}

unsafe impl Send for ScriptInstance {}

impl ScriptInstance {
	pub fn new(module: Arc<ScriptModule>, entity: u64) -> Option<Self> {
		let layout = module.layout;
		let data = if layout.size() == 0 {
			NonNull::new(layout.align() as *mut u8)?
		} else {
			match NonNull::new(unsafe { alloc_zeroed(layout) }) {
				Some(p) => p,
				None => {
					mochi_error!(
						"Script '{}': failed to allocate {} bytes of instance state",
						module.source_path.display(),
						layout.size()
					);
					return None;
				}
			}
		};

		unsafe { module.call_init(data.as_ptr(), entity) };

		Some(Self {
			module,
			data,
			entity,
			started: false,
		})
	}

	pub fn module(&self) -> &Arc<ScriptModule> {
		&self.module
	}

	pub fn ensure_started(&mut self) {
		if !self.started {
			self.started = true;
			unsafe { self.module.call_start(self.data.as_ptr(), self.entity) };
		}
	}

	pub fn update(&mut self, dt: f32) {
		self.ensure_started();
		unsafe { self.module.call_update(self.data.as_ptr(), self.entity, dt) };
	}

	pub fn fixed_update(&mut self, dt: f32) {
		self.ensure_started();
		unsafe { self.module.call_fixed_update(self.data.as_ptr(), self.entity, dt) };
	}

	pub fn contact(&mut self, other: u64, kind: ContactKind) {
		unsafe { self.module.call_contact(self.data.as_ptr(), self.entity, other, kind) };
	}

	pub fn destroy(&mut self) {
		unsafe { self.module.call_destroy(self.data.as_ptr(), self.entity) };
	}
}

impl Drop for ScriptInstance {
	fn drop(&mut self) {
		unsafe {
			self.module.call_fini(self.data.as_ptr(), self.entity);
			if self.module.layout.size() != 0 {
				dealloc(self.data.as_ptr(), self.module.layout);
			}
		}
	}
}
