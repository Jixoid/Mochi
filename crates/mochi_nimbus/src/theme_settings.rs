// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::path::Path;
use std::sync::OnceLock;

use nimbus::math::Color;
use nimbus::theme::{ElevationTokens, Monet, MonetRole, RadiusTokens, StrokeTokens, Theme};
use serde::{Deserialize, Serialize};


const FILE: &str = "theme.ron";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ThemeMode {
	#[default]
	System,
	Dark,
	Light,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Accent {
	/// The color of the desktop, or Mochi's own without one.
	#[default]
	System,
	Mochi,
	Color([f32; 3]),
}

/// The look of Studio and the Hub, kept in the user's settings folder.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ThemeSettings {
	pub mode: ThemeMode,
	pub accent: Accent,
	pub rounded: bool,
}

/// The palette of the desktop at the start of the program.
fn system() -> Option<&'static Monet> {
	static SYSTEM: OnceLock<Option<Monet>> = OnceLock::new();
	SYSTEM.get_or_init(Monet::from_system).as_ref()
}

fn is_dark(monet: &Monet) -> bool {
	monet[MonetRole::Surface].to_oklch().0 < 0.5
}

impl ThemeSettings {
	pub fn load(folder: &Path) -> Self {
		std::fs::read_to_string(folder.join(FILE)).ok().and_then(|text| ron::from_str(&text).ok()).unwrap_or_default()
	}

	pub fn save(&self, folder: &Path) -> Result<(), String> {
		let text = ron::ser::to_string_pretty(self, ron::ser::PrettyConfig::default()).map_err(|e| e.to_string())?;
		std::fs::create_dir_all(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
		let path = folder.join(FILE);
		std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))
	}

	fn monet(&self, system: Option<&Monet>) -> Monet {
		let dark = match self.mode {
			ThemeMode::System => system.is_none_or(is_dark),
			ThemeMode::Dark => true,
			ThemeMode::Light => false,
		};
		match (self.accent, system) {
			(Accent::Color([r, g, b]), _) => Monet::from_seed(Color::rgb(r, g, b), dark),
			(Accent::System, Some(system)) if is_dark(system) == dark => *system,
			(Accent::System, Some(system)) => Monet::from_seed(system[MonetRole::Primary], dark),
			_ => Monet::new(
				Color::from_oklch(0.675, 0.138, 65.0),
				Color::from_oklch(0.563, 0.038, 65.0),
				Color::from_oklch(0.517, 0.052, 300.0),
				dark,
			),
		}
	}

	pub fn theme(&self) -> Theme {
		let compact = RadiusTokens { none: 0.0, xsmall: 2.0, small: 4.0, medium: 6.0, large: 8.0, xlarge: 12.0, full: f32::MAX };
		Theme {
			elevation: ElevationTokens::default(),
			radius: if self.rounded { RadiusTokens::default() } else { compact },
			stroke: StrokeTokens::default(),
			monet: self.monet(system()),
		}
	}
}


#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn the_choice_wins_over_the_desktop_and_is_kept() {
		let light = Monet::from_seed(Color::rgb(0.1, 0.4, 0.9), false);
		assert!(is_dark(&ThemeSettings::default().monet(None)));
		assert!(!is_dark(&ThemeSettings::default().monet(Some(&light))));
		let mut settings = ThemeSettings { mode: ThemeMode::Dark, ..Default::default() };
		assert!(is_dark(&settings.monet(Some(&light))));
		settings.accent = Accent::Color([0.8, 0.1, 0.1]);

		let folder = std::env::temp_dir().join(format!("mochi_theme_test_{}", std::process::id()));
		settings.save(&folder).unwrap();
		assert_eq!(ThemeSettings::load(&folder), settings);
		let _ = std::fs::remove_dir_all(&folder);
		assert_eq!(ThemeSettings::load(&folder), ThemeSettings::default());
	}
}
