// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


pub mod asset_path;
mod container;
pub mod document;
#[cfg(feature = "raw")]
pub mod import;
pub mod manimgraph;
pub mod mmaterial;
pub mod mmesh;
pub mod mnav;
pub mod mpak;
pub mod mpost;
pub mod mshader;
pub mod msprite;
pub mod mtexture;
pub mod mtilemap;
pub mod mtimeline;
pub mod params;
pub mod prefab;
pub mod primitive;
pub mod qw;
pub mod sdf;
pub mod shader_graph;

pub use container::{AssetFileError, BlobSlice, HEADER_PROBE_SIZE, cooked_codec};


const MAGIC: [u8; 10] = *b"\x1b<<QAOS!>>";

const MSCENE_MAGIC:  [u8; 22] = *b"mochi-engine-scenepack";
const MPREFAB_MAGIC: [u8; 22] = *b"mochi-engine-prefabpak";
const MRTPAK_MAGIC:  [u8; 22] = *b"mochi-engine-rtpackage";
const MANIMGRAPH_MAGIC: [u8; 22] = *b"mochi-engine-animgraph";
const MNAV_MAGIC:       [u8; 22] = *b"mochi-engine-navmeshpk";
const MSPRITE_MAGIC:    [u8; 22] = *b"mochi-engine-spritepak";
const MTILEMAP_MAGIC:   [u8; 22] = *b"mochi-engine-tilemappk";
const MTIMELINE_MAGIC:  [u8; 22] = *b"mochi-engine-timelines";
const MTEXTURE_MAGIC:   [u8; 22] = *b"mochi-engine-texturepk";
const MMESH_MAGIC:      [u8; 22] = *b"mochi-engine-meshasset";
const MMATERIAL_MAGIC:  [u8; 22] = *b"mochi-engine-materials";
const MSHADER_MAGIC:    [u8; 22] = *b"mochi-engine-shaderpak";
const MPOST_MAGIC:      [u8; 22] = *b"mochi-engine-posteffct";
