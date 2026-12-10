// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use std::collections::VecDeque;
use std::time::{Duration, Instant};

use mochi::rendering::{GPU_PASS_COUNT, GpuPass};
use nimbus::core::{Anchor, ObjectID, UiTree};
use nimbus::math::Color;
use nimbus::theme::{DColor, MonetRole};
use nimbus::ui::{MultiProgressBar, ProgressBar, ProgressSegment, Text};

use super::state::clear_children;
use crate::viewport_renderer::ViewportFrameStats;


const MAX_SAMPLES: usize = 60;
const REFRESH_INTERVAL: Duration = Duration::from_millis(250);

const PASS_COLORS: [Color; GPU_PASS_COUNT] = [
	Color::new(0.55, 0.45, 0.85, 1.0),
	Color::new(0.35, 0.65, 0.95, 1.0),
	Color::new(0.60, 0.60, 0.65, 1.0),
	Color::new(0.30, 0.80, 0.75, 1.0),
	Color::new(0.45, 0.82, 0.40, 1.0),
	Color::new(0.85, 0.90, 0.35, 1.0),
	Color::new(0.95, 0.78, 0.30, 1.0),
	Color::new(0.95, 0.55, 0.30, 1.0),
	Color::new(0.90, 0.40, 0.55, 1.0),
];

fn pass_label(pass: GpuPass) -> &'static str {
	match pass {
		GpuPass::Shadows => "Gölgeler",
		GpuPass::LightingSetup => "Cluster & Gök/IBL",
		GpuPass::DepthPrepass => "Derinlik Ön Geçişi",
		GpuPass::Ssao => "SSAO",
		GpuPass::Forward => "İleri Çizim & Gök",
		GpuPass::Particles => "Parçacıklar",
		GpuPass::AaUpscale => "AA / Upscale",
		GpuPass::Bloom => "Pozlama & Bloom",
		GpuPass::PostUi => "Tonemap, Post & HUD",
	}
}

struct PanelWidgets {
	panel: ObjectID,
	summary: ObjectID,
	stack: ObjectID,
	bars: [ObjectID; GPU_PASS_COUNT],
	draws: ObjectID,
	vram: ObjectID,
}

#[derive(Default)]
pub struct FrameProfiler {
	samples: VecDeque<ViewportFrameStats>,
	widgets: Option<PanelWidgets>,
	last_refresh: Option<Instant>,
}

impl FrameProfiler {
	pub fn push(&mut self, sample: ViewportFrameStats) {
		if self.samples.len() >= MAX_SAMPLES {
			self.samples.pop_front();
		}
		self.samples.push_back(sample);
	}

	fn average(&self) -> Option<ViewportFrameStats> {
		let latest = *self.samples.back()?;
		let n = self.samples.len() as f32;
		let mut avg = latest;
		avg.cpu_ms = self.samples.iter().map(|s| s.cpu_ms).sum::<f32>() / n;
		avg.gpu.total_ms = self.samples.iter().map(|s| s.gpu.total_ms).sum::<f32>() / n;
		for i in 0..GPU_PASS_COUNT {
			avg.gpu.pass_ms[i] = self.samples.iter().map(|s| s.gpu.pass_ms[i]).sum::<f32>() / n;
		}
		Some(avg)
	}

	/// Throttled; returns true when the panel changed.
	pub fn refresh(&mut self, tree: &mut UiTree, panel_id: ObjectID) -> bool {
		if self.last_refresh.is_some_and(|t| t.elapsed() < REFRESH_INTERVAL) {
			return false;
		}
		let Some(avg) = self.average() else {
			return false;
		};
		self.last_refresh = Some(Instant::now());

		if self
			.widgets
			.as_ref()
			.is_none_or(|w| w.panel != panel_id || !tree.nodes.contains_key(w.summary))
		{
			self.widgets = Some(build_widgets(tree, panel_id));
		}
		let Some(w) = &self.widgets else {
			return false;
		};

		let total = avg.gpu.total_ms.max(0.001);
		set_text(
			tree,
			w.summary,
			format!(
				"GPU: {:.2} ms  ·  CPU kayıt: {:.2} ms  ·  GPU sınırı ≈ {:.0} FPS",
				avg.gpu.total_ms,
				avg.cpu_ms,
				1000.0 / total
			),
		);
		if let Some(stack) = tree.get_widget_mut::<MultiProgressBar>(w.stack) {
			stack.segments = GpuPass::ALL
				.iter()
				.map(|p| ProgressSegment::new(avg.gpu.get(*p), Some(PASS_COLORS[*p as usize])))
				.collect();
			stack.max = Some(total);
		}
		for pass in GpuPass::ALL {
			if let Some(bar) = tree.get_widget_mut::<ProgressBar>(w.bars[pass as usize]) {
				let ms = avg.gpu.get(pass);
				bar.value = ms / total;
				bar.text = Some(format!("{}  {:.2} ms", pass_label(pass), ms));
			}
		}
		set_text(
			tree,
			w.draws,
			format!(
				"Draw call: ileri {} ({} nesne)  ·  gölge haritaları {} ({} nesne)",
				avg.forward.draw_calls, avg.forward.instances, avg.shadow.draw_calls, avg.shadow.instances
			),
		);
		set_text(
			tree,
			w.vram,
			format!(
				"VRAM: {:.1} MB kullanımda / {:.1} MB ayrılmış  (Buffer {:.1} MB · Image {:.1} MB)",
				avg.vram_used_mb, avg.vram_reserved_mb, avg.vram_buffers_mb, avg.vram_images_mb
			),
		);
		tree.needs_layout = true;
		tree.needs_redraw = true;
		true
	}
}

fn set_text(tree: &mut UiTree, id: ObjectID, text: String) {
	if let Some(t) = tree.get_widget_mut::<Text>(id) {
		t.text = text;
	}
}

fn build_widgets(tree: &mut UiTree, panel: ObjectID) -> PanelWidgets {
	clear_children(tree, panel);
	let text = |tree: &mut UiTree| {
		let id = tree.insert_child(
			panel,
			Text::builder()
				.text("")
				.font_size(12.0)
				.color(DColor::from(MonetRole::OnSurface))
				.build(),
		);
		tree.set_anchor(id, Some(Anchor::TopFill));
		id
	};

	let summary = text(tree);
	let stack = tree.insert_child(panel, MultiProgressBar::builder().height(10.0).build());
	tree.set_anchor(stack, Some(Anchor::TopFill));
	let bars = GpuPass::ALL.map(|pass| {
		let id = tree.insert_child(
			panel,
			ProgressBar::builder()
				.height(16.0)
				.max(1.0)
				.font_size(11.0)
				.color(DColor::from(PASS_COLORS[pass as usize]))
				.build(),
		);
		tree.set_anchor(id, Some(Anchor::TopFill));
		id
	});
	let draws = text(tree);
	let vram = text(tree);

	PanelWidgets {
		panel,
		summary,
		stack,
		bars,
		draws,
		vram,
	}
}
