// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::collections::VecDeque;
use std::time::{Duration, Instant};

use mochi::rendering::{GpuPassTime, GpuPassTimings};
use nimbus::core::{Anchor, ObjectID, UiTree};
use nimbus::math::Color;
use nimbus::theme::{DColor, MonetRole};
use nimbus::ui::{MultiProgressBar, ProgressBar, ProgressSegment, Text};

use super::state::clear_children;
use crate::viewport_renderer::ViewportFrameStats;


const MAX_SAMPLES: usize = 60;
const REFRESH_INTERVAL: Duration = Duration::from_millis(250);

const PASS_COLORS: [Color; 9] = [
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

fn pass_color(index: usize) -> Color {
	PASS_COLORS[index % PASS_COLORS.len()]
}

struct PanelWidgets {
	panel: ObjectID,
	summary: ObjectID,
	stack: ObjectID,
	/// One bar per render graph pass of the latest frame, in order.
	passes: Vec<String>,
	bars: Vec<ObjectID>,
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
		let mut avg = self.samples.back()?.clone();
		let n = self.samples.len() as f32;
		avg.cpu_ms = self.samples.iter().map(|s| s.cpu_ms).sum::<f32>() / n;
		// Passes come and go with settings: average each of the latest frame's passes over the samples that ran it.
		let passes = avg
			.gpu
			.passes
			.iter()
			.map(|pass| {
				let times: Vec<f32> = self.samples.iter().filter_map(|s| s.gpu.get(&pass.name)).collect();
				GpuPassTime { name: pass.name.clone(), ms: times.iter().sum::<f32>() / times.len().max(1) as f32 }
			})
			.collect();
		avg.gpu = GpuPassTimings { passes, total_ms: self.samples.iter().map(|s| s.gpu.total_ms).sum::<f32>() / n };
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

		let passes: Vec<String> = avg.gpu.passes.iter().map(|p| p.name.clone()).collect();
		if self
			.widgets
			.as_ref()
			.is_none_or(|w| w.panel != panel_id || !tree.nodes.contains_key(w.summary) || w.passes != passes)
		{
			self.widgets = Some(build_widgets(tree, panel_id, passes));
		}
		let Some(w) = &self.widgets else {
			return false;
		};

		let total = avg.gpu.total_ms.max(0.001);
		set_text(
			tree,
			w.summary,
			format!(
				"GPU: {:.2} ms  ·  CPU record: {:.2} ms  ·  GPU bound ≈ {:.0} FPS",
				avg.gpu.total_ms,
				avg.cpu_ms,
				1000.0 / total
			),
		);
		if let Some(stack) = tree.get_widget_mut::<MultiProgressBar>(w.stack) {
			stack.segments = avg.gpu.passes.iter().enumerate().map(|(i, p)| ProgressSegment::new(p.ms, Some(pass_color(i)))).collect();
			stack.max = Some(total);
		}
		for (pass, &bar_id) in avg.gpu.passes.iter().zip(&w.bars) {
			if let Some(bar) = tree.get_widget_mut::<ProgressBar>(bar_id) {
				bar.value = pass.ms / total;
				bar.text = Some(format!("{}  {:.2} ms", pass.name, pass.ms));
			}
		}
		set_text(
			tree,
			w.draws,
			format!(
				"Draw calls: forward {} ({} instances)  ·  shadow maps {} ({} instances)",
				avg.forward.draw_calls, avg.forward.instances, avg.shadow.draw_calls, avg.shadow.instances
			),
		);
		set_text(
			tree,
			w.vram,
			format!(
				"VRAM: {:.1} MB used / {:.1} MB reserved  (Buffer {:.1} MB · Image {:.1} MB)",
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

fn build_widgets(tree: &mut UiTree, panel: ObjectID, passes: Vec<String>) -> PanelWidgets {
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
	let bars = (0..passes.len())
		.map(|i| {
			let id = tree.insert_child(
				panel,
				ProgressBar::builder().height(16.0).max(1.0).font_size(11.0).color(DColor::from(pass_color(i))).build(),
			);
			tree.set_anchor(id, Some(Anchor::TopFill));
			id
		})
		.collect();
	let draws = text(tree);
	let vram = text(tree);

	PanelWidgets {
		panel,
		summary,
		stack,
		passes,
		bars,
		draws,
		vram,
	}
}
