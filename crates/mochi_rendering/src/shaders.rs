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
use mochi_files::asset_path::split_label;
use mochi_files::mshader::{EntryPoint, ShaderCode, ShaderFile};
use mochi_rhi::{self as rhi, ShaderFormat, ShaderStage};


pub use crate::shader_cache::{ShaderCache, ShaderProgress};


/// `(name, SPIR-V, DXIL by entry point)` compiled at build time.
type EmbeddedShader = (&'static str, &'static [u8], &'static [(&'static str, &'static [u8])]);

include!(concat!(env!("OUT_DIR"), "/engine_shaders.rs"));


/// An entry point of an engine shader file. Its bytecode comes from the [`ShaderLibrary`] installed with [`install`] at
/// startup.
#[derive(Copy, Clone, Debug)]
pub struct BuiltinShader {
	file: &'static str,
	entry: &'static str,
	stage: ShaderStage,
}

impl BuiltinShader {
	pub const fn new(file: &'static str, entry: &'static str, stage: ShaderStage) -> Self {
		Self { file, entry, stage }
	}

	/// The entry point's bytecode. Using a shader before [`install`] is a startup bug and panics.
	pub fn entry_point(&self, format: ShaderFormat) -> &'static EntryPoint {
		let Self { file, entry, .. } = self;
		let library = library().unwrap_or_else(|| mochi_panic!("Engine shader `{file}#{entry}` was used before the engine shaders were installed"));
		library
			.get(file, format)
			.and_then(|code| code.get(entry))
			.unwrap_or_else(|| mochi_panic!("Engine shader `{file}#{entry}` has no {format:?} code"))
	}

	pub fn build(&self, pipemng: &dyn rhi::PipelineManager) -> Result<Box<dyn rhi::Shader>, rhi::RhiError> {
		let entry = self.entry_point(pipemng.shader_format());
		rhi::ShaderBuilder::new(self.stage, &entry.code, &entry.name).build(pipemng)
	}
}

/// Compiled engine shader files, by name and format.
#[derive(Clone, Debug, Default)]
pub struct ShaderLibrary {
	code: HashMap<(String, ShaderFormat), ShaderCode>,
}

impl ShaderLibrary {
	pub fn new() -> Self {
		Self::default()
	}

	pub fn insert(&mut self, name: &str, format: ShaderFormat, code: ShaderCode) {
		self.code.insert((name.to_string(), format), code);
	}

	pub fn get(&self, name: &str, format: ShaderFormat) -> Option<&ShaderCode> {
		self.code.get(&(name.to_string(), format)).filter(|c| !c.is_empty())
	}

	/// The engine shaders this library has no `format` code for.
	pub fn missing(&self, format: ShaderFormat) -> Vec<&'static str> {
		PROGRAMS.iter().copied().filter(|name| self.get(name, format).is_none()).collect()
	}
}

/// `code` as a file that holds one format, for the shader cache and packed games.
pub fn to_file(code: &ShaderCode, format: ShaderFormat) -> Vec<u8> {
	let mut file = ShaderFile::default();
	match format {
		ShaderFormat::Spirv => file.spirv = code.clone(),
		ShaderFormat::Dxil => file.dxil = code.clone(),
	}
	file.to_bytes()
}

/// The `format` code in the bytes of a shader file.
pub fn from_file(bytes: &[u8], format: ShaderFormat) -> Result<ShaderCode, String> {
	let file = ShaderFile::load(bytes).map_err(|e| e.to_string())?;
	Ok(match format {
		ShaderFormat::Spirv => file.spirv,
		ShaderFormat::Dxil => file.dxil,
	})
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
				let dxil = dxil.iter().map(|(entry, code)| (entry.to_string(), code.to_vec())).collect();
				for (format, code) in [(ShaderFormat::Spirv, ShaderCode::from_spirv(spirv.to_vec())), (ShaderFormat::Dxil, ShaderCode::from_dxil(dxil))] {
					library.insert(name, format, code.unwrap_or_else(|e| mochi_panic!("Embedded engine shader `{name}`: {e}")));
				}
			}
			library
		}));
	}
	LIBRARY.get()
}

/// The code of engine shader file `name` for `format`, when installed.
pub fn code(name: &str, format: ShaderFormat) -> Option<&'static ShaderCode> {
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

/// The engine shader file an `engine://shaders/` path names: `engine://shaders/bloom.qw#upsample` -> `bloom`.
pub fn engine_shader_name(path: &str) -> Option<&str> {
	let file = split_label(path.strip_prefix(ENGINE_SHADERS)?).0;
	let name = file.strip_suffix(".qw").or_else(|| file.strip_suffix(".qw.mshader")).unwrap_or(file);
	PROGRAMS.contains(&name).then_some(name)
}

/// The names of the engine shader files (`pbr`, `tonemap`, ...).
pub fn programs() -> &'static [&'static str] {
	PROGRAMS
}

/// Every engine shader source file as `(path relative to res/shaders, text)`, shared modules in `lib/` included.
pub fn sources() -> &'static [(&'static str, &'static str)] {
	SOURCES
}

/// Where a packed game keeps the `format` code of engine shader `name`.
pub fn pak_path(name: &str, format: ShaderFormat) -> String {
	let format = match format {
		ShaderFormat::Spirv => "spirv",
		ShaderFormat::Dxil => "dxil",
	};
	format!("engine://shaders/{name}.{format}.mshader")
}


pub const FULLSCREEN_VERT: BuiltinShader = BuiltinShader::new("fullscreen", "cover", ShaderStage::Vertex);
pub const FULLSCREEN_BLIT_FRAG: BuiltinShader = BuiltinShader::new("fullscreen", "blit", ShaderStage::Pixel);

pub const HUD_VERT: BuiltinShader = BuiltinShader::new("hud", "place", ShaderStage::Vertex);
pub const HUD_FRAG: BuiltinShader = BuiltinShader::new("hud", "paint", ShaderStage::Pixel);

pub const DEBUG_LINE_VERT: BuiltinShader = BuiltinShader::new("debug_line", "place", ShaderStage::Vertex);
pub const DEBUG_LINE_FRAG: BuiltinShader = BuiltinShader::new("debug_line", "paint", ShaderStage::Pixel);
pub const DEBUG_BILLBOARD_VERT: BuiltinShader = BuiltinShader::new("debug_billboard", "place", ShaderStage::Vertex);
pub const DEBUG_BILLBOARD_FRAG: BuiltinShader = BuiltinShader::new("debug_billboard", "paint", ShaderStage::Pixel);
pub const DEBUG_GRID_VERT: BuiltinShader = BuiltinShader::new("debug_grid", "place", ShaderStage::Vertex);
pub const DEBUG_GRID_FRAG: BuiltinShader = BuiltinShader::new("debug_grid", "paint", ShaderStage::Pixel);

pub const DEPTH_DOWNSAMPLE_FRAG: BuiltinShader = BuiltinShader::new("depth_downsample", "downsample", ShaderStage::Pixel);
pub const VELOCITY_FRAG: BuiltinShader = BuiltinShader::new("velocity", "velocity", ShaderStage::Pixel);
pub const OBJECT_VELOCITY_VERT: BuiltinShader = BuiltinShader::new("velocity", "object", ShaderStage::Vertex);
pub const OBJECT_VELOCITY_FRAG: BuiltinShader = BuiltinShader::new("velocity", "object_velocity", ShaderStage::Pixel);

pub const SKYBOX_VERT: BuiltinShader = BuiltinShader::new("skybox", "place", ShaderStage::Vertex);
pub const SKYBOX_FRAG: BuiltinShader = BuiltinShader::new("skybox", "paint", ShaderStage::Pixel);
pub const SKY_PROCEDURAL_FRAG: BuiltinShader = BuiltinShader::new("sky_procedural", "sky", ShaderStage::Pixel);
pub const EQUIRECT_TO_CUBE_FRAG: BuiltinShader = BuiltinShader::new("ibl", "equirect_to_cube", ShaderStage::Pixel);
pub const BRDF_LUT_FRAG: BuiltinShader = BuiltinShader::new("ibl", "brdf_lut", ShaderStage::Pixel);
pub const IBL_IRRADIANCE_FRAG: BuiltinShader = BuiltinShader::new("ibl", "irradiance", ShaderStage::Pixel);
pub const IBL_PREFILTER_FRAG: BuiltinShader = BuiltinShader::new("ibl", "prefilter", ShaderStage::Pixel);

pub const PARTICLE_VERT: BuiltinShader = BuiltinShader::new("particle", "place", ShaderStage::Vertex);
pub const PARTICLE_FRAG: BuiltinShader = BuiltinShader::new("particle", "paint", ShaderStage::Pixel);
pub const PARTICLE_BEGIN_COMP: BuiltinShader = BuiltinShader::new("particle_sim", "begin", ShaderStage::Compute);
pub const PARTICLE_OPEN_COMP: BuiltinShader = BuiltinShader::new("particle_sim", "open", ShaderStage::Compute);
pub const PARTICLE_SIMULATE_COMP: BuiltinShader = BuiltinShader::new("particle_sim", "simulate", ShaderStage::Compute);
pub const PARTICLE_SPAWN_COMP: BuiltinShader = BuiltinShader::new("particle_sim", "spawn", ShaderStage::Compute);
pub const PARTICLE_CLOSE_COMP: BuiltinShader = BuiltinShader::new("particle_sim", "close", ShaderStage::Compute);
pub const PARTICLE_LIST_COMP: BuiltinShader = BuiltinShader::new("particle_sim", "list", ShaderStage::Compute);
pub const PARTICLE_SORT_FAR_COMP: BuiltinShader = BuiltinShader::new("particle_sim", "sort_far", ShaderStage::Compute);
pub const PARTICLE_SORT_NEAR_COMP: BuiltinShader = BuiltinShader::new("particle_sim", "sort_near", ShaderStage::Compute);

pub const SPRITE_VERT: BuiltinShader = BuiltinShader::new("sprite", "place", ShaderStage::Vertex);
pub const SPRITE_FRAG: BuiltinShader = BuiltinShader::new("sprite", "paint", ShaderStage::Pixel);
pub const SPRITE_SHADOW_VERT: BuiltinShader = BuiltinShader::new("sprite", "place_caster", ShaderStage::Vertex);
pub const SPRITE_SHADOW_FRAG: BuiltinShader = BuiltinShader::new("sprite", "cast", ShaderStage::Pixel);

pub const LUMINANCE_HISTOGRAM_COMP: BuiltinShader = BuiltinShader::new("luminance", "histogram", ShaderStage::Compute);
pub const LUMINANCE_AVG_COMP: BuiltinShader = BuiltinShader::new("luminance", "average", ShaderStage::Compute);
pub const CLUSTER_BUILD_COMP: BuiltinShader = BuiltinShader::new("cluster", "build", ShaderStage::Compute);
pub const CLUSTER_CULL_COMP: BuiltinShader = BuiltinShader::new("cluster", "cull", ShaderStage::Compute);

pub const FOG_SCATTER_COMP: BuiltinShader = BuiltinShader::new("volumetric_fog", "scatter", ShaderStage::Compute);
pub const FOG_INTEGRATE_COMP: BuiltinShader = BuiltinShader::new("volumetric_fog", "integrate", ShaderStage::Compute);

pub const SHADOW_VERT: BuiltinShader = BuiltinShader::new("mesh", "depth", ShaderStage::Vertex);
pub const PBR_VERT: BuiltinShader = BuiltinShader::new("mesh", "surface", ShaderStage::Vertex);
pub const PBR_FRAG: BuiltinShader = BuiltinShader::new("pbr", "pbr", ShaderStage::Pixel);

pub const GI_FRAG: BuiltinShader = BuiltinShader::new("gi", "gather", ShaderStage::Pixel);
pub const WORLD_GI_VOXELIZE_COMP: BuiltinShader = BuiltinShader::new("world_gi", "voxelize", ShaderStage::Compute);
pub const WORLD_GI_LIGHT_COMP: BuiltinShader = BuiltinShader::new("world_gi", "light", ShaderStage::Compute);
pub const WORLD_GI_PROBES_COMP: BuiltinShader = BuiltinShader::new("world_gi", "probes", ShaderStage::Compute);
pub const WORLD_GI_DOWNSAMPLE_COMP: BuiltinShader = BuiltinShader::new("world_gi", "downsample", ShaderStage::Compute);
pub const WORLD_GI_DEBUG_FRAG: BuiltinShader = BuiltinShader::new("world_gi", "debug_view", ShaderStage::Pixel);
pub const GI_BLUR_FRAG: BuiltinShader = BuiltinShader::new("gi", "blur", ShaderStage::Pixel);
pub const SSAO_FRAG: BuiltinShader = BuiltinShader::new("ssao", "occlusion", ShaderStage::Pixel);
pub const SSAO_BLUR_FRAG: BuiltinShader = BuiltinShader::new("ssao", "blur", ShaderStage::Pixel);

pub const FXAA_FRAG: BuiltinShader = BuiltinShader::new("fxaa", "fxaa", ShaderStage::Pixel);
pub const TAA_FRAG: BuiltinShader = BuiltinShader::new("taa", "resolve", ShaderStage::Pixel);
pub const TAA_SHARPEN_FRAG: BuiltinShader = BuiltinShader::new("taa", "sharpen", ShaderStage::Pixel);
pub const FSR3_UPSCALE_FRAG: BuiltinShader = BuiltinShader::new("fsr3", "upscale", ShaderStage::Pixel);
pub const FSR3_FRAME_GEN_FRAG: BuiltinShader = BuiltinShader::new("fsr3", "generate_frame", ShaderStage::Pixel);

pub const SMAA_EDGE_VERT: BuiltinShader = BuiltinShader::new("smaa", "edge_place", ShaderStage::Vertex);
pub const SMAA_EDGE_FRAG: BuiltinShader = BuiltinShader::new("smaa", "edge", ShaderStage::Pixel);
pub const SMAA_BLEND_VERT: BuiltinShader = BuiltinShader::new("smaa", "blend_place", ShaderStage::Vertex);
pub const SMAA_BLEND_FRAG: BuiltinShader = BuiltinShader::new("smaa", "blend", ShaderStage::Pixel);
pub const SMAA_NEIGHBOR_VERT: BuiltinShader = BuiltinShader::new("smaa", "neighbor_place", ShaderStage::Vertex);
pub const SMAA_NEIGHBOR_FRAG: BuiltinShader = BuiltinShader::new("smaa", "neighbor", ShaderStage::Pixel);
pub const SMAA_NEIGHBOR_REPROJECT_FRAG: BuiltinShader = BuiltinShader::new("smaa", "neighbor_reproject", ShaderStage::Pixel);
pub const SMAA_RESOLVE_VERT: BuiltinShader = BuiltinShader::new("smaa", "resolve_place", ShaderStage::Vertex);
pub const SMAA_RESOLVE_FRAG: BuiltinShader = BuiltinShader::new("smaa", "resolve", ShaderStage::Pixel);
