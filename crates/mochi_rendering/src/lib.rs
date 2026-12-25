// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


pub mod aa;
pub mod auto_exposure;
pub mod cluster;
pub mod debug_draw;
mod compute;
pub mod depth_prepass;
pub mod environment;
pub mod frame;
pub mod graph;
pub mod frame_gen;
pub mod gpu_profiler;
pub mod fsr;
pub mod hud;
mod hud_font;
mod particles;
pub mod post_process;
pub mod queue;
mod scene;
pub mod shaders;
mod shader_cache;
pub mod shadow;
pub mod smaa;
mod sprites;
pub mod gi;
pub mod ssao;
pub mod system;
pub mod taa;
pub mod velocity;
pub mod volumetric_fog;
pub mod world_gi;


pub use aa::*;
pub use cluster::*;
pub use debug_draw::*;
pub use environment::*;
pub use frame::*;
pub use frame_gen::*;
pub use gpu_profiler::*;
pub use fsr::*;
pub use hud::*;
pub use hud_font::{HudFonts, TextStyle};
pub(crate) use particles::ParticleRenderer;
pub use post_process::*;
pub use queue::*;
pub use scene::*;
pub use shadow::*;
pub use smaa::*;
pub(crate) use sprites::SpriteRenderer;
pub use gi::*;
pub use ssao::*;
pub use depth_prepass::DepthPrepass;
pub use system::*;
pub use taa::*;
pub use velocity::*;
pub use volumetric_fog::*;
pub use world_gi::*;

pub(crate) type HistoryTargetPair = ([Box<dyn mochi_rhi::Image2>; 2], [Box<dyn mochi_rhi::View2>; 2], [u32; 2]);
