// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use super::*;


// Fields are ordered so `surface` drops BEFORE `engine` (`Engine::drop` also waits idle).
pub(super) struct MochiGpuContext {
	pub(super) surface: Option<ExportableSurface>,
	pub(super) entity_map: Vec<Vec<Entity>>,
	pub(super) engine: Engine,
}

impl Drop for MochiGpuContext {
	fn drop(&mut self) {
		self.engine.device.wait_idle();
	}
}

impl MochiGpuContext {
	pub(super) fn new(project_root: Option<&Path>) -> Result<Self, String> {
		let opts = crate::studio_options();
		let mut config = project_root.and_then(|r| ProjectConfig::load(r).ok()).unwrap_or_default();
		config.rendering.validation = opts.validation;
		if let Some(rhi) = opts.backend_rhi {
			config.rhi = Some(rhi);
		}
		if let Some(phi) = opts.backend_phi {
			config.phi = Some(phi);
		}
		if let Some(ahi) = opts.backend_ahi {
			config.ahi = Some(ahi);
		}

		let mut engine = Engine::try_new(
			config,
			EngineOptions {
				app_name: "Mochi Studio Viewport".to_string(),
				enable_audio: false,
			},
		)?;
		engine.init_pipeline(MochiFormat::V4Norm8U, MochiFormat::Depth32f, MsaaSamples::Off);

		Ok(Self {
			surface: None,
			entity_map: Vec::new(),
			engine,
		})
	}

	#[cfg(any(unix, windows))]
	pub(super) fn recreate_export_target(&mut self, width: u32, height: u32) -> Result<(MochiExternalMemoryHandle, u64), String> {
		self.engine.device.wait_idle();
		self.surface = None;

		let (surface, handle, alloc_size) = ExportableSurface::new(
			self.engine.device.as_ref(),
			self.engine.alloca.as_ref(),
			width,
			height,
			MochiFormat::V4Norm8U,
			MochiFormat::Depth32f,
		)?;
		self.surface = Some(surface);

		Ok((handle, alloc_size))
	}
}
