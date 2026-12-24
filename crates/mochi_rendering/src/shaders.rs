// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın

use std::collections::HashMap;
use std::sync::OnceLock;

use mochi_except::mochi_panic;
use mochi_rhi::ShaderFormat;


pub use crate::shader_cache::{ShaderCache, ShaderProgress};


/// `(name, SPIR-V, DXIL)` compiled at build time.
type EmbeddedShader = (&'static str, &'static [u8], &'static [u8]);

include!(concat!(env!("OUT_DIR"), "/engine_shaders.rs"));


/// One engine shader. Its bytecode comes from the [`ShaderLibrary`] installed with [`install`] at startup.
#[derive(Copy, Clone, Debug)]
pub struct BuiltinShader {
	name: &'static str,
}

impl BuiltinShader {
	pub const fn named(name: &'static str) -> Self {
		Self { name }
	}

	pub fn name(&self) -> &'static str {
		self.name
	}

	/// The shader's bytecode. Using a shader before [`install`] is a startup bug and panics.
	pub fn for_format(&self, format: ShaderFormat) -> &'static [u8] {
		let library = library().unwrap_or_else(|| mochi_panic!("Engine shader `{}` was used before the engine shaders were installed", self.name));
		library
			.get(self.name, format)
			.unwrap_or_else(|| mochi_panic!("Engine shader `{}` has no {format:?} code", self.name))
	}
}

/// Compiled engine shaders, by name and format.
#[derive(Clone, Debug, Default)]
pub struct ShaderLibrary {
	code: HashMap<(String, ShaderFormat), Vec<u8>>,
}

impl ShaderLibrary {
	pub fn new() -> Self {
		Self::default()
	}

	pub fn insert(&mut self, name: &str, format: ShaderFormat, code: Vec<u8>) {
		self.code.insert((name.to_string(), format), code);
	}

	pub fn get(&self, name: &str, format: ShaderFormat) -> Option<&[u8]> {
		self.code.get(&(name.to_string(), format)).map(Vec::as_slice).filter(|c| !c.is_empty())
	}

	/// The engine shaders this library has no `format` code for.
	pub fn missing(&self, format: ShaderFormat) -> Vec<&'static str> {
		PROGRAMS.iter().copied().filter(|name| self.get(name, format).is_none()).collect()
	}
}

static LIBRARY: OnceLock<ShaderLibrary> = OnceLock::new();

/// Makes `library` the engine shaders of this process. Only the first call takes effect; it returns false for later ones.
pub fn install(library: ShaderLibrary) -> bool {
	LIBRARY.set(library).is_ok()
}

/// Whether engine shaders are available: installed, or embedded at build time.
pub fn is_installed() -> bool {
	library().is_some()
}

fn library() -> Option<&'static ShaderLibrary> {
	if let Some(embedded) = EMBEDDED {
		return Some(LIBRARY.get_or_init(|| {
			let mut library = ShaderLibrary::new();
			for (name, spirv, dxil) in embedded {
				library.insert(name, ShaderFormat::Spirv, spirv.to_vec());
				library.insert(name, ShaderFormat::Dxil, dxil.to_vec());
			}
			library
		}));
	}
	LIBRARY.get()
}

/// The code of engine shader `name` for `format`, when installed.
pub fn code(name: &str, format: ShaderFormat) -> Option<&'static [u8]> {
	library()?.get(name, format)
}

/// Prefix of the engine's post effects and shaders in asset paths.
pub const ENGINE_POST: &str = "engine://post/";
pub const ENGINE_SHADERS: &str = "engine://shaders/";

/// The source of an engine post effect: `engine://post/bloom.mpost.ron` (or its cooked path, without `.ron`).
pub fn engine_effect(path: &str) -> Option<&'static str> {
	let file = path.strip_prefix(ENGINE_POST)?;
	let file = file.strip_suffix(".ron").unwrap_or(file);
	POST_EFFECTS.iter().find(|(name, _)| name.strip_suffix(".ron") == Some(file)).map(|(_, text)| *text)
}

/// Every engine post effect as `(file name, source)`.
pub fn engine_effects() -> &'static [(&'static str, &'static str)] {
	POST_EFFECTS
}

/// The engine shader an `engine://shaders/` path names: `engine://shaders/tonemap.frag.qw` -> `tonemap.frag`.
pub fn engine_shader_name(path: &str) -> Option<&str> {
	let file = path.strip_prefix(ENGINE_SHADERS)?;
	let name = file.strip_suffix(".qw").or_else(|| file.strip_suffix(".qw.mshader")).unwrap_or(file);
	PROGRAMS.contains(&name).then_some(name)
}

/// The names of the engine shaders (`pbr.frag`, `tonemap.frag`, ...).
pub fn programs() -> &'static [&'static str] {
	PROGRAMS
}

/// Every engine shader source file as `(path relative to res/shaders, text)`, shared modules in `lib/` included.
pub fn sources() -> &'static [(&'static str, &'static str)] {
	SOURCES
}

/// Where a packed game keeps the `format` code of engine shader `name`.
pub fn pak_path(name: &str, format: ShaderFormat) -> String {
	let ext = match format {
		ShaderFormat::Spirv => "spv",
		ShaderFormat::Dxil => "dxil",
	};
	format!("engine://shaders/{name}.{ext}")
}

macro_rules! builtin_shader {
	($name:literal) => {
		BuiltinShader::named($name)
	};
}


pub const FULLSCREEN_VERT: BuiltinShader = builtin_shader!("fullscreen.vert");
pub const FULLSCREEN_BLIT_FRAG: BuiltinShader = builtin_shader!("fullscreen_blit.frag");

pub const HUD_VERT: BuiltinShader = builtin_shader!("hud.vert");
pub const HUD_FRAG: BuiltinShader = builtin_shader!("hud.frag");

pub const DEBUG_LINE_VERT: BuiltinShader = builtin_shader!("debug_line.vert");
pub const DEBUG_LINE_FRAG: BuiltinShader = builtin_shader!("debug_line.frag");
pub const DEBUG_BILLBOARD_VERT: BuiltinShader = builtin_shader!("debug_billboard.vert");
pub const DEBUG_BILLBOARD_FRAG: BuiltinShader = builtin_shader!("debug_billboard.frag");
pub const DEBUG_GRID_VERT: BuiltinShader = builtin_shader!("debug_grid.vert");
pub const DEBUG_GRID_FRAG: BuiltinShader = builtin_shader!("debug_grid.frag");

pub const DEPTH_DOWNSAMPLE_FRAG: BuiltinShader = builtin_shader!("depth_downsample.frag");
pub const VELOCITY_FRAG: BuiltinShader = builtin_shader!("velocity.frag");

pub const SKYBOX_VERT: BuiltinShader = builtin_shader!("skybox.vert");
pub const SKYBOX_FRAG: BuiltinShader = builtin_shader!("skybox.frag");
pub const SKY_PROCEDURAL_FRAG: BuiltinShader = builtin_shader!("sky_procedural.frag");
pub const EQUIRECT_TO_CUBE_FRAG: BuiltinShader = builtin_shader!("equirect_to_cube.frag");
pub const BRDF_LUT_FRAG: BuiltinShader = builtin_shader!("brdf_lut.frag");
pub const IBL_IRRADIANCE_FRAG: BuiltinShader = builtin_shader!("ibl_irradiance.frag");
pub const IBL_PREFILTER_FRAG: BuiltinShader = builtin_shader!("ibl_prefilter.frag");

pub const PARTICLE_VERT: BuiltinShader = builtin_shader!("particle.vert");
pub const PARTICLE_FRAG: BuiltinShader = builtin_shader!("particle.frag");

pub const LUMINANCE_HISTOGRAM_COMP: BuiltinShader = builtin_shader!("luminance_histogram.comp");
pub const LUMINANCE_AVG_COMP: BuiltinShader = builtin_shader!("luminance_avg.comp");
pub const CLUSTER_BUILD_COMP: BuiltinShader = builtin_shader!("cluster_build.comp");
pub const CLUSTER_CULL_COMP: BuiltinShader = builtin_shader!("cluster_cull.comp");

pub const SHADOW_VERT: BuiltinShader = builtin_shader!("shadow.vert");
pub const PBR_VERT: BuiltinShader = builtin_shader!("pbr.vert");
pub const PBR_FRAG: BuiltinShader = builtin_shader!("pbr.frag");

pub const GI_FRAG: BuiltinShader = builtin_shader!("gi.frag");
pub const GI_BLUR_FRAG: BuiltinShader = builtin_shader!("gi_blur.frag");
pub const SSAO_FRAG: BuiltinShader = builtin_shader!("ssao.frag");
pub const SSAO_BLUR_FRAG: BuiltinShader = builtin_shader!("ssao_blur.frag");

pub const FXAA_FRAG: BuiltinShader = builtin_shader!("fxaa.frag");
pub const TAA_FRAG: BuiltinShader = builtin_shader!("taa.frag");
pub const TAA_SHARPEN_FRAG: BuiltinShader = builtin_shader!("taa_sharpen.frag");
pub const FSR3_UPSCALE_FRAG: BuiltinShader = builtin_shader!("fsr3_upscale.frag");
pub const FSR3_FRAME_GEN_FRAG: BuiltinShader = builtin_shader!("fsr3_frame_gen.frag");

pub const SMAA_EDGE_VERT: BuiltinShader = builtin_shader!("smaa_edge.vert");
pub const SMAA_EDGE_FRAG: BuiltinShader = builtin_shader!("smaa_edge.frag");
pub const SMAA_BLEND_VERT: BuiltinShader = builtin_shader!("smaa_blend.vert");
pub const SMAA_BLEND_FRAG: BuiltinShader = builtin_shader!("smaa_blend.frag");
pub const SMAA_NEIGHBOR_VERT: BuiltinShader = builtin_shader!("smaa_neighbor.vert");
pub const SMAA_NEIGHBOR_FRAG: BuiltinShader = builtin_shader!("smaa_neighbor.frag");
pub const SMAA_NEIGHBOR_REPROJECT_FRAG: BuiltinShader = builtin_shader!("smaa_neighbor_reproject.frag");
pub const SMAA_RESOLVE_VERT: BuiltinShader = builtin_shader!("smaa_resolve.vert");
pub const SMAA_RESOLVE_FRAG: BuiltinShader = builtin_shader!("smaa_resolve.frag");
