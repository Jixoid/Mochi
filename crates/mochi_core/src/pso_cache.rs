// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın



use std::fs;
use std::path::PathBuf;

use mochi_except::{mochi_log, mochi_warn};
use mochi_project::UserDirs;
use mochi_rhi::Device;


/// A blob larger than this is not written: something is wrong and the next run would pay to read it.
const MAX_SIZE: usize = 64 << 20;

/// The pipeline (PSO) cache file of one GPU and driver: `<user cache>/pso/<key>.bin`. Only valid on this machine, so it
/// never goes into a project or a pak; deleting it costs only pipeline compile time.
pub(crate) struct PsoCache {
	path: PathBuf,
	saved_len: usize,
}

impl PsoCache {
	/// Loads the saved blob of `app` into the device. Call before any pipeline is created.
	pub(crate) fn open(device: &dyn Device, app: &str) -> Option<Self> {
		let key = device.pipeline_cache_key()?;
		let path = UserDirs::for_app(app)?.cache().join("pso").join(format!("{key}.bin"));
		let mut saved_len = 0;
		if let Ok(data) = fs::read(&path) {
			if device.load_pipeline_cache(&data) {
				mochi_log!("Loaded pipeline cache '{}' ({} KiB)", path.display(), data.len() / 1024);
				saved_len = data.len();
			} else {
				mochi_warn!("Ignoring pipeline cache '{}': it does not fit this GPU or driver", path.display());
			}
		}
		Some(Self { path, saved_len })
	}

	/// Writes the device's blob when it changed size (new pipelines were added).
	pub(crate) fn save(&mut self, device: &dyn Device) {
		let Some(data) = device.pipeline_cache_data() else { return };
		if data.len() == self.saved_len || data.is_empty() || data.len() > MAX_SIZE {
			return;
		}
		match write_atomic(&self.path, &data) {
			Ok(()) => self.saved_len = data.len(),
			Err(e) => {
				mochi_warn!("Could not save the pipeline cache '{}': {e}", self.path.display());
				self.saved_len = data.len();
			}
		}
	}
}

fn write_atomic(path: &std::path::Path, data: &[u8]) -> std::io::Result<()> {
	if let Some(parent) = path.parent() {
		fs::create_dir_all(parent)?;
	}
	let tmp = path.with_extension(format!("tmp{}", std::process::id()));
	fs::write(&tmp, data)?;
	fs::rename(&tmp, path)
}
