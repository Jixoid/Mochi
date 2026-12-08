// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use std::collections::VecDeque;

use nimbus::core::{Anchor, ObjectID, UiTree};
use nimbus::theme::{DColor, MonetRole};
use nimbus::ui::Text;

use super::state::clear_children;


const MAX_SAMPLES: usize = 120;

#[derive(Clone, Copy, Debug, Default)]
pub struct FrameTimingSample {
	pub cpu_ms: f32,
	pub gpu_shadow_ms: f32,
	pub gpu_cluster_ms: f32,
	pub gpu_pbr_ms: f32,
	pub gpu_post_ms: f32,
	pub vram_buffers_mb: f32,
	pub vram_images_mb: f32,
}

impl FrameTimingSample {
	pub fn total_gpu_ms(&self) -> f32 {
		self.gpu_shadow_ms + self.gpu_cluster_ms + self.gpu_pbr_ms + self.gpu_post_ms
	}

	pub fn total_vram_mb(&self) -> f32 {
		self.vram_buffers_mb + self.vram_images_mb
	}
}

#[derive(Default, Debug)]
pub struct FrameProfiler {
	samples: VecDeque<FrameTimingSample>,
}

impl FrameProfiler {
	pub fn push(&mut self, sample: FrameTimingSample) {
		if self.samples.len() >= MAX_SAMPLES {
			self.samples.pop_front();
		}
		self.samples.push_back(sample);
	}

	pub fn latest(&self) -> Option<&FrameTimingSample> {
		self.samples.back()
	}

	pub fn avg_cpu_ms(&self) -> f32 {
		if self.samples.is_empty() {
			return 0.0;
		}
		self.samples.iter().map(|s| s.cpu_ms).sum::<f32>() / self.samples.len() as f32
	}

	pub fn avg_gpu_ms(&self) -> f32 {
		if self.samples.is_empty() {
			return 0.0;
		}
		self.samples.iter().map(FrameTimingSample::total_gpu_ms).sum::<f32>() / self.samples.len() as f32
	}

	pub fn render_into_panel(&self, tree: &mut UiTree, panel_id: ObjectID) {
		clear_children(tree, panel_id);
		let Some(s) = self.latest() else {
			tree.insert_child(
				panel_id,
				Text::builder()
					.text("Profiler verisi bekleniyor...")
					.font_size(12.0)
					.color(DColor::from(MonetRole::OnSurfaceVariant))
					.build(),
			);
			return;
		};

		let lines = [
			format!("CPU Kare Süresi: {:.2} ms (Ort: {:.2} ms)", s.cpu_ms, self.avg_cpu_ms()),
			format!(
				"GPU Toplam: {:.2} ms (Ort: {:.2} ms)  |  Shadow: {:.2}  Cluster: {:.2}  PBR: {:.2}  Post: {:.2}",
				s.total_gpu_ms(),
				self.avg_gpu_ms(),
				s.gpu_shadow_ms,
				s.gpu_cluster_ms,
				s.gpu_pbr_ms,
				s.gpu_post_ms
			),
			format!(
				"VRAM Kullanımı: {:.1} MB  (Buffer: {:.1} MB  |  Image: {:.1} MB)",
				s.total_vram_mb(),
				s.vram_buffers_mb,
				s.vram_images_mb
			),
		];
		for line in lines {
			let id = tree.insert_child(panel_id, Text::builder().text(line).font_size(12.0).build());
			tree.set_anchor(id, Some(Anchor::TopFill));
		}
		tree.needs_layout = true;
		tree.needs_redraw = true;
	}
}
