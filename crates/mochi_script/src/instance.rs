// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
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
	pub(crate) fn new(module: Arc<ScriptModule>, entity: u64) -> Option<Self> {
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

	pub(crate) fn module(&self) -> &Arc<ScriptModule> {
		&self.module
	}

	pub(crate) fn ensure_started(&mut self) {
		if !self.started {
			self.started = true;
			unsafe { self.module.call_start(self.data.as_ptr(), self.entity) };
		}
	}

	pub(crate) fn update(&mut self, dt: f32) {
		self.ensure_started();
		unsafe { self.module.call_update(self.data.as_ptr(), self.entity, dt) };
	}

	pub(crate) fn fixed_update(&mut self, dt: f32) {
		self.ensure_started();
		unsafe { self.module.call_fixed_update(self.data.as_ptr(), self.entity, dt) };
	}

	pub(crate) fn contact(&mut self, other: u64, kind: ContactKind) {
		unsafe { self.module.call_contact(self.data.as_ptr(), self.entity, other, kind) };
	}

	pub(crate) fn destroy(&mut self) {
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
