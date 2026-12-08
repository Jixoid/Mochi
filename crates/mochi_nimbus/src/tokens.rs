// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use nimbus::math::Color;


#[derive(Clone, Copy, Debug)]
pub struct StudioTokens {
	pub axis_x: Color,
	pub axis_y: Color,
	pub axis_z: Color,
	pub active_panel_border: Color,
	pub drop_valid_border: Color,
	pub drop_invalid_border: Color,
	pub warning_badge: Color,
	pub spacing_xs: f32,
	pub spacing_sm: f32,
	pub spacing_md: f32,
	pub spacing_lg: f32,
	pub radius_sm: f32,
	pub radius_md: f32,
	pub font_sm: f32,
	pub font_md: f32,
	pub font_lg: f32,
}

impl Default for StudioTokens {
	fn default() -> Self {
		Self {
			axis_x: Color::rgb(232.0 / 255.0, 86.0 / 255.0, 86.0 / 255.0),
			axis_y: Color::rgb(96.0 / 255.0, 198.0 / 255.0, 108.0 / 255.0),
			axis_z: Color::rgb(82.0 / 255.0, 152.0 / 255.0, 240.0 / 255.0),
			active_panel_border: Color::rgb(116.0 / 255.0, 170.0 / 255.0, 1.0),
			drop_valid_border: Color::rgb(86.0 / 255.0, 208.0 / 255.0, 132.0 / 255.0),
			drop_invalid_border: Color::rgb(236.0 / 255.0, 92.0 / 255.0, 92.0 / 255.0),
			warning_badge: Color::rgb(245.0 / 255.0, 184.0 / 255.0, 65.0 / 255.0),
			spacing_xs: 4.0,
			spacing_sm: 6.0,
			spacing_md: 10.0,
			spacing_lg: 16.0,
			radius_sm: 4.0,
			radius_md: 8.0,
			font_sm: 11.0,
			font_md: 13.0,
			font_lg: 16.0,
		}
	}
}
