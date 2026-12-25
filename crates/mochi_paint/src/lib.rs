// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın
//! Drawing on pixel images and tilemaps, without a user interface: Mochi Studio and the MCP tools of `mochi_server`
//! share it. Both are a [`Grid`], so every tool works on both.


mod grid;
mod image;
mod tiles;

pub use crate::image::{Color, Pixels, load, normal_map, outline, palette, parse_color, save_bytes};
pub use grid::{Area, Grid, Turn};
pub use tiles::{compose, flip_cell, flip_cells, load_map, map_text, turn_cell, turn_cells};
