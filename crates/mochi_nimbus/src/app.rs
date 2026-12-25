// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::sync::OnceLock;

use nimbus::core::{WidgetRegistry, Window, WindowBuilder, WindowIcon};
use nimbus::math::Color;
use nimbus::platform::dialog::{MessageDialog, MessageLevel};
use nimbus::theme::{ElevationTokens, Monet, RadiusTokens, StrokeTokens, Theme};


const ICON_PNG: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/mochi_icon_256.png"));


pub fn window_icon() -> Option<WindowIcon> {
	static ICON: OnceLock<Option<WindowIcon>> = OnceLock::new();
	ICON
		.get_or_init(|| {
			let img = image::load_from_memory_with_format(ICON_PNG, image::ImageFormat::Png).ok()?;
			let rgba = img.to_rgba8();
			let (w, h) = rgba.dimensions();
			WindowIcon::from_rgba(rgba.into_raw(), w, h).ok()
		})
		.clone()
}

/// A window with the Mochi icon; `app_id` ties it to its desktop entry (`org.qaos.mochi.studio`, `org.qaos.mochi.hub`).
pub fn window_builder(app_id: &str, title: impl Into<String>, width: u32, height: u32) -> WindowBuilder {
	let mut builder = Window::builder(title, width, height).app_id(app_id);
	if let Some(icon) = window_icon() {
		builder = builder.icon(icon);
	}
	builder
}

/// Shows an error in a message box of the system and waits until it is closed.
pub fn show_error(title: &str, text: &str) {
	MessageDialog::new().level(MessageLevel::Error).title(title).description(text).show();
}

pub fn register_widgets() {
	let mut reg = WidgetRegistry::global().write().unwrap();
	nimbus::ui::register_widgets(&mut reg);
	nimbus::ext::dock::register_widgets(&mut reg);
	nimbus::ext::gizmo::register_widgets(&mut reg);
	nimbus::ext::inspector::register_widgets(&mut reg);
}

/// The system palette when there is one, else Mochi's own.
pub fn default_theme() -> Theme {
	let monet = Monet::from_system().unwrap_or_else(|| {
		Monet::new(
			Color::from_oklch(0.675, 0.138, 65.0),
			Color::from_oklch(0.563, 0.038, 65.0),
			Color::from_oklch(0.517, 0.052, 300.0),
			true,
		)
	});

	Theme {
		elevation: ElevationTokens::default(),
		radius: RadiusTokens {
			none: 0.0,
			xsmall: 2.0,
			small: 4.0,
			medium: 6.0,
			large: 8.0,
			xlarge: 12.0,
			full: f32::MAX,
		},
		stroke: StrokeTokens::default(),
		monet,
	}
}
