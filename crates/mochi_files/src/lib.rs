// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


pub mod manimgraph;
pub mod masset;
pub mod mnav;
#[cfg(feature = "raw")]
pub mod masset_raw;
pub mod mpak;
pub mod mprefab;
#[cfg(feature = "raw")]
pub mod mprefab_raw;
pub mod mscene;
#[cfg(feature = "raw")]
pub mod mscene_raw;
pub mod shader_graph;


const MAGIC: [u8; 10] = *b"\x1b<<QAOS!>>";

const MASSET_MAGIC:  [u8; 22] = *b"mochi-engine-assetpack";
const MSCENE_MAGIC:  [u8; 22] = *b"mochi-engine-scenepack";
const MPREFAB_MAGIC: [u8; 22] = *b"mochi-engine-prefabpak";
const MRTPAK_MAGIC:  [u8; 22] = *b"mochi-engine-rtpackage";
const MANIMGRAPH_MAGIC: [u8; 22] = *b"mochi-engine-animgraph";
const MNAV_MAGIC:       [u8; 22] = *b"mochi-engine-navmeshpk";
